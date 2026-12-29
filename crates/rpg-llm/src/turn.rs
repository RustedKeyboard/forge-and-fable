use std::sync::{Arc, Mutex};

use crate::error::LlmError;
use crate::prompt::{build_json_repair_messages, build_turn_messages, TurnPromptInput};
use crate::provider::{LlmProvider, TokenSink};
use crate::stream_parser::{strip_thinking_blocks, DelimitedStreamParser};
use crate::types::{
    CancellationToken, CompletionRequest, TurnStatePayload, UsageStats,
};

/// Live execution phase notifications emitted during a turn so the UI never appears frozen
/// while the model finishes hidden reasoning, Part 2 state JSON, or retry-once JSON repair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnStreamPhase {
    Thinking,
    StreamingNarrative,
    FinalizingState,
    RepairingState,
}

impl TurnStreamPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Thinking => "thinking",
            Self::StreamingNarrative => "streaming_narrative",
            Self::FinalizingState => "finalizing_state",
            Self::RepairingState => "repairing_state",
        }
    }

    pub const fn default_message(self) -> &'static str {
        match self {
            Self::Thinking => "The Dungeon Master is weighing your action...",
            Self::StreamingNarrative => "Narrating scene...",
            Self::FinalizingState => "Updating scene & game state...",
            Self::RepairingState => "Repairing scene state JSON...",
        }
    }
}

pub type TurnStatusSink = Arc<dyn Fn(TurnStreamPhase) + Send + Sync>;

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
/// 2. Streams tokens through `DelimitedStreamParser`, filtering any model reasoning/thought
///    blocks and emitting confirmed prose chunks immediately to `on_narrative_delta` without
///    leaking `---STATE_JSON---` or JSON.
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
    execute_turn_with_status(provider, input, config, cancel, on_narrative_delta, None).await
}

/// Same as `execute_turn`, additionally reporting live phase transitions (`Thinking`,
/// `StreamingNarrative`, `FinalizingState`, `RepairingState`) via `on_status`.
pub async fn execute_turn_with_status(
    provider: &dyn LlmProvider,
    input: &TurnPromptInput<'_>,
    config: TurnExecutionConfig,
    cancel: CancellationToken,
    on_narrative_delta: Option<TokenSink>,
    on_status: Option<TurnStatusSink>,
) -> Result<TurnResult, LlmError> {
    let messages = build_turn_messages(input)?;
    let request = CompletionRequest::new(messages)
        .with_temperature(config.temperature)
        .with_max_tokens(config.max_tokens);

    let parser = Arc::new(Mutex::new(Some(DelimitedStreamParser::new())));
    let emitted_narrative = Arc::new(Mutex::new(String::new()));
    let last_phase = Arc::new(Mutex::new(None::<TurnStreamPhase>));

    let parser_for_cb = Arc::clone(&parser);
    let emitted_for_cb = Arc::clone(&emitted_narrative);
    let last_phase_for_cb = Arc::clone(&last_phase);
    let user_sink = on_narrative_delta.clone();
    let status_sink_for_cb = on_status.clone();

    let emit_phase = move |phase: TurnStreamPhase| {
        if let Some(ref cb) = status_sink_for_cb {
            let mut guard = last_phase_for_cb.lock().expect("phase mutex poisoned");
            if *guard != Some(phase) {
                *guard = Some(phase);
                cb(phase);
            }
        }
    };

    let token_sink: TokenSink = Arc::new(move |chunk: &str| {
        let (delta, in_thought, in_json) = {
            let mut guard = parser_for_cb.lock().expect("parser mutex poisoned");
            if let Some(p) = guard.as_mut() {
                let d = p.push_chunk(chunk);
                (d, p.in_thought_phase(), p.in_json_phase())
            } else {
                (None, false, false)
            }
        };

        if in_json {
            emit_phase(TurnStreamPhase::FinalizingState);
        } else if in_thought {
            emit_phase(TurnStreamPhase::Thinking);
        }

        if let Some(text) = delta {
            emit_phase(TurnStreamPhase::StreamingNarrative);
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

    if narrative.trim().is_empty() && finished.raw_state_json.is_none() {
        return Err(LlmError::StreamParse(
            "model produced no visible narrative (only hidden reasoning tokens or empty output); try regenerating or increasing Max Tokens"
                .to_string(),
        ));
    }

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

    if !config.enable_json_repair || narrative.trim().is_empty() {
        return Ok(TurnResult {
            narrative,
            state: TurnStatePayload::fallback_from_scene(input.campaign.current_scene),
            parsed_state: None,
            outcome: TurnParseOutcome::RawNarrativeFallback {
                initial_error,
                repair_error: if config.enable_json_repair {
                    "skipped JSON repair because narrative was empty".to_string()
                } else {
                    "JSON repair disabled by config".to_string()
                },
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

    if let Some(ref cb) = on_status {
        cb(TurnStreamPhase::RepairingState);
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

/// Strips thinking blocks, optional markdown ```json fences, and isolates the outer
/// `{ ... }` JSON object from a repair completion.
fn extract_json_object(raw: &str) -> String {
    let without_thoughts = strip_thinking_blocks(raw);
    let trimmed = without_thoughts.trim();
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
