//! Two-part delimited streaming parser for `rpg-llm`.
//!
//! Splits a live token stream into:
//! 1. Immediate narrative prose chunks (forwarded directly to `tauri::ipc::Channel`)
//! 2. A trailing structured JSON block following `---STATE_JSON---`
//!
//! Safely handles:
//! - Delimiters split across arbitrary network/token chunk boundaries
//! - Legitimate dashes (`---`) appearing inside story prose
//! - Optional Markdown code fences (```json ... ```) emitted by smaller models
//! - Missing delimiters at EOF (graceful narrative-only fallback)

pub const STATE_DELIMITER: &str = "---STATE_JSON---";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParserPhase {
    Narrative,
    StateJson,
}

/// Output produced when the stream finishes cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedStream {
    /// Any remaining narrative bytes held back at EOF (e.g., trailing `--` without a delimiter).
    pub trailing_narrative: String,
    /// Full narrative accumulated across the turn (handy for SQLite turn logging).
    pub full_narrative: String,
    /// Cleaned JSON text after `---STATE_JSON---`, or `None` if the model omitted the delimiter.
    pub raw_state_json: Option<String>,
}

/// Stateful, zero-allocation-friendly parser for delimited LLM token streams.
#[derive(Debug, Clone)]
pub struct DelimitedStreamParser {
    phase: ParserPhase,
    pending_narrative: String,
    full_narrative: String,
    json_buffer: String,
}

impl Default for DelimitedStreamParser {
    fn default() -> Self {
        Self::new()
    }
}

impl DelimitedStreamParser {
    pub fn new() -> Self {
        Self {
            phase: ParserPhase::Narrative,
            pending_narrative: String::new(),
            full_narrative: String::new(),
            json_buffer: String::new(),
        }
    }

    /// Returns true once `---STATE_JSON---` has been encountered.
    pub fn in_json_phase(&self) -> bool {
        self.phase == ParserPhase::StateJson
    }

    /// Feed the next streamed token/chunk.
    ///
    /// Returns `Some(narrative_delta)` whenever new confirmed narrative prose is ready
    /// to emit to the frontend channel. Returns `None` once inside the JSON phase or while
    /// buffering a potential partial delimiter at the tail of a chunk.
    pub fn push_chunk(&mut self, chunk: &str) -> Option<String> {
        if chunk.is_empty() {
            return None;
        }

        match self.phase {
            ParserPhase::StateJson => {
                self.json_buffer.push_str(chunk);
                None
            }
            ParserPhase::Narrative => {
                self.pending_narrative.push_str(chunk);

                if let Some(delim_idx) = self.pending_narrative.find(STATE_DELIMITER) {
                    let emitted = self.pending_narrative[..delim_idx].to_string();
                    let after_delim = &self.pending_narrative[delim_idx + STATE_DELIMITER.len()..];
                    self.json_buffer.push_str(after_delim);
                    self.pending_narrative.clear();
                    self.phase = ParserPhase::StateJson;

                    if !emitted.is_empty() {
                        self.full_narrative.push_str(&emitted);
                        return Some(emitted);
                    }
                    return None;
                }

                // Keep only the longest suffix that matches a prefix of STATE_DELIMITER.
                // Because STATE_DELIMITER is pure ASCII, any matching suffix begins on a
                // guaranteed valid UTF-8 character boundary.
                let keep_len = longest_delimiter_prefix_suffix(&self.pending_narrative);
                let emit_len = self.pending_narrative.len() - keep_len;

                if emit_len == 0 {
                    return None;
                }

                let emitted = self.pending_narrative[..emit_len].to_string();
                self.pending_narrative.drain(..emit_len);
                self.full_narrative.push_str(&emitted);
                Some(emitted)
            }
        }
    }

    /// Finalize the stream at EOF, flushing any buffered narrative and cleaning the JSON block.
    pub fn finish(mut self) -> FinishedStream {
        match self.phase {
            ParserPhase::Narrative => {
                let trailing = std::mem::take(&mut self.pending_narrative);
                self.full_narrative.push_str(&trailing);
                FinishedStream {
                    trailing_narrative: trailing,
                    full_narrative: self.full_narrative.trim_end().to_string(),
                    raw_state_json: None,
                }
            }
            ParserPhase::StateJson => {
                let cleaned = strip_markdown_json_fences(&self.json_buffer);
                let raw_state_json = if cleaned.is_empty() {
                    None
                } else {
                    Some(cleaned)
                };
                FinishedStream {
                    trailing_narrative: String::new(),
                    full_narrative: self.full_narrative.trim_end().to_string(),
                    raw_state_json,
                }
            }
        }
    }
}

/// Finds the byte length of the longest suffix of `haystack` that is a proper prefix
/// of `STATE_DELIMITER`.
fn longest_delimiter_prefix_suffix(haystack: &str) -> usize {
    let h = haystack.as_bytes();
    let d = STATE_DELIMITER.as_bytes();
    let max_k = h.len().min(d.len().saturating_sub(1));

    for k in (1..=max_k).rev() {
        if h.ends_with(&d[..k]) {
            return k;
        }
    }
    0
}

/// Strips optional ```json ... ``` or ``` ... ``` wrappers and extracts the JSON object.
fn strip_markdown_json_fences(raw: &str) -> String {
    let trimmed = raw.trim();

    let unfenced = if let Some(rest) = trimmed.strip_prefix("```") {
        // Drop optional language tag on the opening fence line (e.g., "json")
        let body = match rest.find('\n') {
            Some(nl) => &rest[nl + 1..],
            None => rest,
        };
        body.trim().strip_suffix("```").unwrap_or(body).trim()
    } else {
        trimmed
    };

    // Guard against small models appending a stray quip after the closing `}`
    if let (Some(start), Some(end)) = (unfenced.find('{'), unfenced.rfind('}')) {
        if start <= end {
            return unfenced[start..=end].to_string();
        }
    }

    unfenced.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_split_delimiter_across_packets() {
        let mut parser = DelimitedStreamParser::new();
        let chunks = [
            "The torch ",
            "flickers.\n---ST",
            "ATE_",
            "JSON---\n",
            "{\"scene\":{\"biome\":\"stone_dungeon\"}}",
        ];

        let mut streamed = String::new();
        for c in chunks {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        assert!(parser.in_json_phase());
        let done = parser.finish();
        assert_eq!(streamed, "The torch flickers.\n");
        assert_eq!(done.trailing_narrative, "");
        assert_eq!(done.full_narrative, "The torch flickers.");
        assert_eq!(
            done.raw_state_json.as_deref(),
            Some("{\"scene\":{\"biome\":\"stone_dungeon\"}}")
        );
    }

    #[test]
    fn preserves_false_positive_dashes_and_utf8_in_prose() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        for c in [
            "â€œHaltâ€”â€ the guard snaps---",
            " then lowers his spear.\n---STATE_JSON---\n",
            "```json\n{\"quick_actions\":[\"Parley\"]}\n```\nEnjoy!",
        ] {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        let done = parser.finish();
        assert_eq!(
            streamed,
            "â€œHaltâ€”â€ the guard snaps--- then lowers his spear.\n"
        );
        assert_eq!(
            done.raw_state_json.as_deref(),
            Some("{\"quick_actions\":[\"Parley\"]}")
        );
    }

    #[test]
    fn graceful_fallback_when_delimiter_missing() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        for c in ["Rain lashes the tavern roof", "--"] {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        let done = parser.finish();
        streamed.push_str(&done.trailing_narrative);
        assert_eq!(streamed, "Rain lashes the tavern roof--");
        assert_eq!(done.raw_state_json, None);
    }
}