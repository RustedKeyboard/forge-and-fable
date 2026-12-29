use std::sync::{Arc, Mutex};

use crate::error::LlmError;
use crate::prompt::{build_json_repair_messages, build_turn_messages, TurnPromptInput};
use crate::provider::{LlmProvider, TokenSink};
use crate::stream_parser::DelimitedStreamParser;
use crate::types::{
    CancellationToken, CompletionRequest, TurnStatePayload, UsageStats,
};

/// Tuning knobs for executing a single narrative + state turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnExecutionConfig {
    pub temperature: f32,
    pub max_tokens: u32,
    pub repair_max_tokens: u32,
    pub enable_json_repair: bool,
}

impl Default for TurnExecutionConfig {
    fn default() -> Self {
        Self {
            temperature: 0.7,
            max_tokens: 1024,
            repair_max_tokens: 512,
            enable_json_repair: true,
        }
    }
}

/// Outcome of parsing the trailing `---STATE_JSON---` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnParseOutcome {
    /// Part 2 JSON parsed cleanly from the initial streamed turn.
    Parsed,
    /// Initial stream omitted or malformed Part 2 JSON; the single repair call succeeded.
    Repaired { initial_error: String },
    /// Both initial parse and retry-once repair failed; narrative prose was preserved
    /// and a safe non-mutating scene fallback was returned.
    RawNarrativeFallback {
        initial_error: String,
        repair_error: String,
    },
}

/// Complete result of executing one DM narration turn.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnResult {
    /// Full narrative prose emitted for this turn (excluding delimiter and JSON).
    pub narrative: String,
    /// Ready-to-use state payload (either parsed, repaired, or safe scene fallback).
    pub state: TurnStatePayload,
    /// `Some` when JSON parsed or repaired cleanly; `None` when raw-narrative fallback was used.
    pub parsed_state: Option<TurnStatePayload>,
    /// Indicates whether the turn parsed directly, succeeded via retry-once repair, or fell back.
    pub outcome: TurnParseOutcome,
    /// Accumulated token & cost usage across the initial stream and optional repair call.
    pub usage: UsageStats,
    /// Whether the retry-once JSON repair pass was invoked.
    pub repair_attempted: bool,
    /// Provider finish reason from the primary stream, if reported.
    pub finish_reason: Option<String>,
}

/// Executes a full two-part turn against any `LlmProvider`:
/// 1. Builds the 5-layer prompt from `prompts/system_turn_template.md`.
/// 2. Streams tokens through `DelimitedStreamParser`, emitting confirmed prose chunks
///    immediately to `on_narrative_delta` without leaking `---STATE_JSON---` or JSON.
/// 3. Parses `TurnStatePayload`; if missing or malformed, executes at most ONE repair
///    completion (`json_mode: true`) and accumulates `UsageStats`.
/// 4. If repair still fails, returns `RawNarrativeFallback` preserving the narrative prose.
pub async fn execute_turn(
    provider: &dyn LlmProvider,
    input: &TurnPromptInput<'_>,
    config: TurnExecutionConfig,
    cancel: CancellationToken,
    on_narrative_delta: Option<TokenSink>,
) -> Result<TurnResult, LlmError> {
    let messages = build_turn_messages(input)?;
    let request = CompletionRequest::new(messages)
        .with_temperature(config.temperature)
        .with_max_tokens(config.max_tokens);

    let parser = Arc::new(Mutex::new(Some(DelimitedStreamParser::new())));
    let emitted_narrative = Arc::new(Mutex::new(String::new()));

    let parser_for_cb = Arc::clone(&parser);
    let emitted_for_cb = Arc::clone(&emitted_narrative);
    let user_sink = on_narrative_delta.clone();

    let token_sink: TokenSink = Arc::new(move |chunk: &str| {
        let delta = {
            let mut guard = parser_for_cb.lock().expect("parser mutex poisoned");
            guard.as_mut().and_then(|p| p.push_chunk(chunk))
        };
        if let Some(text) = delta {
            {
                let mut acc = emitted_for_cb
                    .lock()
                    .expect("emitted_narrative mutex poisoned");
                acc.push_str(&text);
            }
            if let Some(ref sink) = user_sink {
                sink(&text);
            }
        }
    });

    let stream_response = match provider
        .stream_completion(request, cancel.clone(), Some(token_sink))
        .await
    {
        Ok(resp) => resp,
        Err(LlmError::Cancelled { usage, .. }) => {
            let partial = emitted_narrative
                .lock()
                .expect("emitted_narrative mutex poisoned")
                .trim_end()
                .to_string();
            return Err(LlmError::Cancelled {
                partial_narrative: partial,
                usage,
            });
        }
        Err(err) => return Err(err),
    };

    let finished = {
        let mut guard = parser.lock().expect("parser mutex poisoned");
        guard
            .take()
            .expect("parser must still exist at stream end")
            .finish()
    };

    if !finished.trailing_narrative.is_empty() {
        if let Some(ref sink) = on_narrative_delta {
            sink(&finished.trailing_narrative);
        }
    }

    let mut total_usage = stream_response.usage;
    let finish_reason = stream_response.finish_reason;
    let narrative = finished.full_narrative;

    let initial_error = match finished.raw_state_json.as_deref() {
        Some(raw_json) => match parse_state_payload(raw_json) {
            Ok(payload) => {
                return Ok(TurnResult {
                    narrative,
                    state: payload.clone(),
                    parsed_state: Some(payload),
                    outcome: TurnParseOutcome::Parsed,
                    usage: total_usage,
                    repair_attempted: false,
                    finish_reason,
                });
            }
            Err(err) => err,
        },
        None => "missing ---STATE_JSON--- delimiter or empty JSON block".to_string(),
    };

    if !config.enable_json_repair {
        return Ok(TurnResult {
            narrative,
            state: TurnStatePayload::fallback_from_scene(input.campaign.current_scene),
            parsed_state: None,
            outcome: TurnParseOutcome::RawNarrativeFallback {
                initial_error,
                repair_error: "JSON repair disabled by config".to_string(),
            },
            usage: total_usage,
            repair_attempted: false,
            finish_reason,
        });
    }

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: narrative,
            usage: total_usage,
        });
    }

    // Retry-once JSON repair pass (never retries a second time).
    let current_scene_json = serde_json::to_string(&input.campaign.current_scene)
        .map_err(|e| LlmError::PromptError(e.to_string()))?;
    let repair_messages = build_json_repair_messages(
        &narrative,
        finished.raw_state_json.as_deref(),
        &initial_error,
        &current_scene_json,
        input.graphics_modular,
    );
    let repair_request = CompletionRequest::new(repair_messages)
        .with_temperature(0.0)
        .with_max_tokens(config.repair_max_tokens)
        .with_json_mode(true);

    let repair_error = match provider.complete(repair_request, cancel).await {
        Ok(repair_resp) => {
            total_usage.accumulate(&repair_resp.usage);
            let cleaned = extract_json_object(&repair_resp.content);
            match parse_state_payload(&cleaned) {
                Ok(repaired) => {
                    return Ok(TurnResult {
                        narrative,
                        state: repaired.clone(),
                        parsed_state: Some(repaired),
                        outcome: TurnParseOutcome::Repaired { initial_error },
                        usage: total_usage,
                        repair_attempted: true,
                        finish_reason,
                    });
                }
                Err(err) => err,
            }
        }
        Err(LlmError::Cancelled { usage, .. }) => {
            total_usage.accumulate(&usage);
            return Err(LlmError::Cancelled {
                partial_narrative: narrative,
                usage: total_usage,
            });
        }
        Err(err) => err.to_string(),
    };

    Ok(TurnResult {
        narrative,
        state: TurnStatePayload::fallback_from_scene(input.campaign.current_scene),
        parsed_state: None,
        outcome: TurnParseOutcome::RawNarrativeFallback {
            initial_error,
            repair_error,
        },
        usage: total_usage,
        repair_attempted: true,
        finish_reason,
    })
}

fn parse_state_payload(raw_json: &str) -> Result<TurnStatePayload, String> {
    serde_json::from_str::<TurnStatePayload>(raw_json).map_err(|e| e.to_string())
}

/// Strips optional markdown ```json fences and isolates the outer `{ ... }` JSON object
/// from a repair completion.
fn extract_json_object(raw: &str) -> String {
    let trimmed = raw.trim();
    let unfenced = if let Some(rest) = trimmed.strip_prefix("```") {
        let body = match rest.find('\n') {
            Some(nl) => &rest[nl + 1..],
            None => rest,
        };
        body.trim().strip_suffix("```").unwrap_or(body).trim()
    } else {
        trimmed
    };

    if let (Some(start), Some(end)) = (unfenced.find('{'), unfenced.rfind('}')) {
        if start <= end {
            return unfenced[start..=end].to_string();
        }
    }

    unfenced.to_string()
}
