use serde::de::DeserializeOwned;

use crate::error::LlmError;
use crate::provider::LlmProvider;
use crate::stream_parser::strip_thinking_blocks;
use crate::types::{CancellationToken, ChatMessage, CompletionRequest, UsageStats};

/// Strips thinking/reasoning blocks, optional markdown code fences, and surrounding prose
/// around the outermost JSON object.
pub(crate) fn extract_json_object(raw: &str) -> String {
    let cleaned = strip_thinking_blocks(raw);
    let trimmed = cleaned.trim();
    let unfenced = if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = match rest.find('\n') {
            Some(idx) => &rest[idx + 1..],
            None => rest,
        };
        let without_end = match after_lang.rfind("```") {
            Some(idx) => &after_lang[..idx],
            None => after_lang,
        };
        without_end.trim()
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

/// Sanitizes arbitrary user text against XML-style tag breakout in structured prompts.
pub(crate) fn sanitize_tagged_block(raw: &str, tag_name: &str) -> String {
    let base = crate::prompt::sanitize_player_intent(raw);
    let open = format!("<{tag_name}>");
    let close = format!("</{tag_name}>");
    let open_upper = format!("<{}>", tag_name.to_ascii_uppercase());
    let close_upper = format!("</{}>", tag_name.to_ascii_uppercase());
    base.replace(&open, &format!("[{tag_name}]"))
        .replace(&close, &format!("[/{tag_name}]"))
        .replace(&open_upper, &format!("[{}]", tag_name.to_ascii_uppercase()))
        .replace(
            &close_upper,
            &format!("[/{}]", tag_name.to_ascii_uppercase()),
        )
}

#[derive(Debug, Clone)]
pub(crate) struct JsonCompletionOutcome<T> {
    pub value: T,
    pub repair_attempted: bool,
    pub usage: UsageStats,
}

/// Runs a non-streaming JSON completion with up to `max_repair_attempts` automated repair retries.
///
/// Always propagates `LlmError::Cancelled` immediately without swallowing cancellation.
pub(crate) async fn complete_json_with_repair<T, F>(
    provider: &dyn LlmProvider,
    request: CompletionRequest,
    schema_description: &str,
    max_repair_attempts: usize,
    cancel: CancellationToken,
    validate: F,
) -> Result<JsonCompletionOutcome<T>, LlmError>
where
    T: DeserializeOwned,
    F: Fn(&T) -> Result<(), String>,
{
    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let mut total_usage = UsageStats::default();
    let initial = provider
        .complete(request, cancel.clone())
        .await
        .map_err(|err| merge_cancel_usage(err, &total_usage))?;
    total_usage.accumulate(&initial.usage);

    let mut last_raw = initial.content;
    let mut last_err = match parse_and_validate::<T, _>(&last_raw, &validate) {
        Ok(value) => {
            return Ok(JsonCompletionOutcome {
                value,
                repair_attempted: false,
                usage: total_usage,
            });
        }
        Err(err) => err,
    };

    for _ in 0..max_repair_attempts {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: total_usage,
            });
        }

        let repair_request = CompletionRequest::new(vec![
            ChatMessage::system(format!(
                "You are a strict JSON repair utility. Return ONLY a single valid JSON object matching this schema, with no markdown fences and no commentary:\n{schema_description}"
            )),
            ChatMessage::user(format!(
                "The previous output failed validation with error:\n{last_err}\n\nBroken output:\n{last_raw}\n\nReturn ONLY the corrected JSON object."
            )),
        ])
        .with_temperature(0.0)
        .with_max_tokens(1024)
        .with_json_mode(true);

        let repaired = provider
            .complete(repair_request, cancel.clone())
            .await
            .map_err(|err| merge_cancel_usage(err, &total_usage))?;
        total_usage.accumulate(&repaired.usage);

        match parse_and_validate::<T, _>(&repaired.content, &validate) {
            Ok(value) => {
                return Ok(JsonCompletionOutcome {
                    value,
                    repair_attempted: true,
                    usage: total_usage,
                });
            }
            Err(err) => {
                last_raw = repaired.content;
                last_err = err;
            }
        }
    }

    Err(LlmError::InvalidStateJson(last_err))
}

fn parse_and_validate<T, F>(raw: &str, validate: &F) -> Result<T, String>
where
    T: DeserializeOwned,
    F: Fn(&T) -> Result<(), String>,
{
    let candidate = extract_json_object(raw);
    let parsed: T = serde_json::from_str(&candidate)
        .map_err(|err| format!("JSON parse error: {err}"))?;
    validate(&parsed)?;
    Ok(parsed)
}

pub(crate) fn merge_cancel_usage(err: LlmError, prior: &UsageStats) -> LlmError {
    match err {
        LlmError::Cancelled {
            partial_narrative,
            usage,
        } => {
            let mut combined = prior.clone();
            combined.accumulate(&usage);
            LlmError::Cancelled {
                partial_narrative,
                usage: combined,
            }
        }
        other => other,
    }
}
