//! Two-part delimited streaming parser for `rpg-llm`.
//!
//! Splits a live token stream into:
//! 1. Immediate narrative prose chunks (forwarded directly to `tauri::ipc::Channel`)
//! 2. A trailing structured JSON block following `---STATE_JSON---`
//!
//! Safely handles:
//! - Reasoning/thinking blocks (`<think>...</think>`, `<|channel>thought...<channel|>`,
//!   `<thought>...</thought>`, `<thinking>...</thinking>`, `<reasoning>...</reasoning>`,
//!   `<|thought|>...<|/thought|>`) split across arbitrary token boundaries
//! - Delimiters split across arbitrary network/token chunk boundaries
//! - Inline mentions of `---STATE_JSON---` (e.g. `* DELIMITER: ---STATE_JSON---`) without
//!   falsely terminating narrative prose
//! - Legitimate dashes (`---`) appearing inside story prose
//! - Optional Markdown code fences (```json ... ```) emitted by smaller models
//! - Missing delimiters at EOF (graceful narrative-only fallback)

pub const STATE_DELIMITER: &str = "---STATE_JSON---";

/// Recognized `(open_tag, close_tag)` pairs emitted by reasoning/thinking models
/// (Qwen 3/3.5, Gemma 4, DeepSeek-R1, etc.).
const THOUGHT_TAG_PAIRS: &[(&str, &str)] = &[
    ("<|channel>thought", "<channel|>"),
    ("<|thought|>", "<|/thought|>"),
    ("<think>", "</think>"),
    ("<thought>", "</thought>"),
    ("<thinking>", "</thinking>"),
    ("<reasoning>", "</reasoning>"),
];

/// Orphan closing tags that may appear if an upstream server prefilled the opening tag
/// in the prompt template before streaming completion tokens.
const ORPHAN_CLOSE_TAGS: &[&str] = &[
    "<channel|>",
    "<|/thought|>",
    "</think>",
    "</thought>",
    "</thinking>",
    "</reasoning>",
];

/// Stray chat-template control tokens that should never leak into visible narrative.
const STRAY_CONTROL_TOKENS: &[&str] = &[
    "<|turn>",
    "<turn|>",
    "<|im_end|>",
    "<|im_start|>",
    "<|eot_id|>",
    "<end_of_turn>",
    "<|think|>",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParserPhase {
    Narrative,
    StateJson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThoughtState {
    Normal,
    InThought { close_tag: &'static str },
}

/// Strips reasoning/thought blocks and stray chat-template control tokens from a complete
/// (non-streaming) model response.
///
/// Handles:
/// - Matched `<think>...</think>`, `<|channel>thought...<channel|>`, `<thought>...</thought>`,
///   `<thinking>...</thinking>`, `<reasoning>...</reasoning>`, `<|thought|>...<|/thought|>`
/// - Unclosed trailing thought blocks (dropped rather than leaked)
/// - Orphan closing tags when an upstream server prefilled the opening tag (drops everything
///   preceding and including the closing tag)
pub fn strip_thinking_blocks(raw: &str) -> String {
    let mut text = raw.to_string();

    // 1. Remove all matched (and unclosed) thought blocks iteratively.
    loop {
        let lower = text.to_ascii_lowercase();
        let next_open = THOUGHT_TAG_PAIRS
            .iter()
            .filter_map(|&(open, close)| lower.find(open).map(|idx| (idx, open.len(), close)))
            .min_by_key(|&(idx, _, _)| idx);

        let Some((open_idx, open_len, close_tag)) = next_open else {
            break;
        };

        let after_open = open_idx + open_len;
        if let Some(rel_close) = lower[after_open..].find(close_tag) {
            let end_idx = after_open + rel_close + close_tag.len();
            text.replace_range(open_idx..end_idx, "");
        } else {
            // Unclosed thought block: drop from opening tag to EOF.
            text.truncate(open_idx);
            break;
        }
    }

    // 2. If an orphan closing tag remains (opening tag was in the prompt prefill),
    //    drop everything up through the last orphan closing tag.
    let lower = text.to_ascii_lowercase();
    if let Some(after_orphan) = ORPHAN_CLOSE_TAGS
        .iter()
        .filter_map(|&close| lower.rfind(close).map(|idx| idx + close.len()))
        .max()
    {
        text = text[after_orphan..].to_string();
    }

    // 3. Remove any stray leaked control tokens.
    for &tok in STRAY_CONTROL_TOKENS {
        if text.contains(tok) {
            text = text.replace(tok, "");
        }
    }

    text.trim().to_string()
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

/// Stateful, streaming-safe parser for delimited LLM token streams that filters out
/// model reasoning/thought blocks before splitting narrative prose from `---STATE_JSON---`.
#[derive(Debug, Clone)]
pub struct DelimitedStreamParser {
    phase: ParserPhase,
    thought_state: ThoughtState,
    thought_buf: String,
    /// True right after a thought block closes while no visible narrative has been emitted yet,
    /// so leading blank lines between `</think>` and the first sentence are trimmed cleanly.
    trim_leading_after_thought: bool,
    pending_narrative: String,
    full_narrative: String,
    json_buffer: String,
    /// Tracks whether the stream is currently at the start of a line (only horizontal whitespace
    /// seen since the last `\n` or start of narrative).
    at_line_start: bool,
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
            thought_state: ThoughtState::Normal,
            thought_buf: String::new(),
            trim_leading_after_thought: false,
            pending_narrative: String::new(),
            full_narrative: String::new(),
            json_buffer: String::new(),
            at_line_start: true,
        }
    }

    /// Returns true once `---STATE_JSON---` has been encountered.
    pub fn in_json_phase(&self) -> bool {
        self.phase == ParserPhase::StateJson
    }

    /// Returns true while actively suppressing tokens inside a reasoning/thought block.
    pub fn in_thought_phase(&self) -> bool {
        matches!(self.thought_state, ThoughtState::InThought { .. })
    }

    /// Feed the next streamed token/chunk.
    ///
    /// Returns `Some(narrative_delta)` whenever new confirmed narrative prose is ready
    /// to emit to the frontend channel. Returns `None` while inside a thought block,
    /// once inside the JSON phase, or while buffering a potential partial tag/delimiter.
    pub fn push_chunk(&mut self, chunk: &str) -> Option<String> {
        if chunk.is_empty() {
            return None;
        }

        let visible = self.filter_thought_chunk(chunk);
        if visible.is_empty() {
            return None;
        }

        self.push_visible_chunk(&visible)
    }

    /// Filters thought blocks across arbitrary chunk boundaries and returns only
    /// confirmed non-thought text ready for delimiter parsing.
    fn filter_thought_chunk(&mut self, chunk: &str) -> String {
        self.thought_buf.push_str(chunk);
        let mut out = String::new();

        loop {
            match self.thought_state {
                ThoughtState::InThought { close_tag } => {
                    let lower = self.thought_buf.to_ascii_lowercase();
                    if let Some(idx) = lower.find(close_tag) {
                        self.thought_buf.drain(..idx + close_tag.len());
                        self.thought_state = ThoughtState::Normal;
                        if self.full_narrative.is_empty() && self.pending_narrative.is_empty() {
                            self.trim_leading_after_thought = true;
                        }
                        continue;
                    }
                    // Retain only the longest tail that could be a prefix of `close_tag`.
                    let keep = longest_ci_prefix_suffix(&self.thought_buf, &[close_tag]);
                    let drop_len = self.thought_buf.len() - keep;
                    if drop_len > 0 {
                        self.thought_buf.drain(..drop_len);
                    }
                    break;
                }
                ThoughtState::Normal => {
                    if self.trim_leading_after_thought {
                        let trimmed_len = self
                            .thought_buf
                            .bytes()
                            .take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                            .count();
                        if trimmed_len > 0 {
                            self.thought_buf.drain(..trimmed_len);
                        }
                        if self.thought_buf.is_empty() {
                            break;
                        }
                        self.trim_leading_after_thought = false;
                    }

                    let lower = self.thought_buf.to_ascii_lowercase();

                    // Check for any complete opening thought tag or stray control token.
                    let next_open = THOUGHT_TAG_PAIRS
                        .iter()
                        .filter_map(|&(open, close)| {
                            lower.find(open).map(|idx| (idx, open.len(), Some(close)))
                        })
                        .chain(STRAY_CONTROL_TOKENS.iter().filter_map(|&tok| {
                            lower.find(tok).map(|idx| (idx, tok.len(), None))
                        }))
                        .min_by_key(|&(idx, _, _)| idx);

                    if let Some((idx, tag_len, close_opt)) = next_open {
                        if idx > 0 {
                            out.push_str(&self.thought_buf[..idx]);
                        }
                        self.thought_buf.drain(..idx + tag_len);
                        if let Some(close_tag) = close_opt {
                            self.thought_state = ThoughtState::InThought { close_tag };
                        }
                        continue;
                    }

                    // Check for an orphan closing tag (e.g. prompt prefilled `<think>`):
                    // drop any buffered text before it.
                    let next_orphan = ORPHAN_CLOSE_TAGS
                        .iter()
                        .filter_map(|&close| lower.find(close).map(|idx| (idx, close.len())))
                        .min_by_key(|&(idx, _)| idx);

                    if let Some((idx, tag_len)) = next_orphan {
                        self.thought_buf.drain(..idx + tag_len);
                        self.pending_narrative.clear();
                        self.full_narrative.clear();
                        self.at_line_start = true;
                        self.trim_leading_after_thought = true;
                        out.clear();
                        continue;
                    }

                    // Hold back only the longest suffix that matches a prefix of any tag.
                    let keep = longest_ci_prefix_suffix(&self.thought_buf, ALL_NORMAL_MODE_TAGS);
                    let emit_len = self.thought_buf.len() - keep;
                    if emit_len > 0 {
                        out.push_str(&self.thought_buf[..emit_len]);
                        self.thought_buf.drain(..emit_len);
                    }
                    break;
                }
            }
        }

        out
    }

    fn push_visible_chunk(&mut self, chunk: &str) -> Option<String> {
        match self.phase {
            ParserPhase::StateJson => {
                self.json_buffer.push_str(chunk);
                None
            }
            ParserPhase::Narrative => {
                self.pending_narrative.push_str(chunk);

                if let Some(delim_idx) =
                    find_line_start_delimiter(&self.pending_narrative, self.at_line_start)
                {
                    let emitted = self.pending_narrative[..delim_idx].to_string();
                    let after_delim = &self.pending_narrative[delim_idx + STATE_DELIMITER.len()..];
                    self.json_buffer.push_str(after_delim);
                    self.pending_narrative.clear();
                    self.phase = ParserPhase::StateJson;

                    if !emitted.is_empty() {
                        self.full_narrative.push_str(&emitted);
                        self.at_line_start = update_line_start(self.at_line_start, &emitted);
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
                self.at_line_start = update_line_start(self.at_line_start, &emitted);
                Some(emitted)
            }
        }
    }

    /// Finalize the stream at EOF, flushing any buffered narrative and cleaning the JSON block.
    pub fn finish(mut self) -> FinishedStream {
        let mut extra_trailing = String::new();

        // Flush any remaining partial tag bytes from `thought_buf` if we are NOT inside an
        // unclosed thought block. (An unclosed thought block is dropped rather than leaked.)
        if matches!(self.thought_state, ThoughtState::Normal) && !self.thought_buf.is_empty() {
            let leftover = std::mem::take(&mut self.thought_buf);
            if !self.trim_leading_after_thought || !leftover.trim().is_empty() {
                let cleaned = if self.trim_leading_after_thought {
                    leftover.trim_start().to_string()
                } else {
                    leftover
                };
                if !cleaned.is_empty() {
                    if let Some(delta) = self.push_visible_chunk(&cleaned) {
                        extra_trailing.push_str(&delta);
                    }
                }
            }
        }

        match self.phase {
            ParserPhase::Narrative => {
                let mut trailing = extra_trailing;
                trailing.push_str(&std::mem::take(&mut self.pending_narrative));
                self.full_narrative.push_str(&trailing);

                // Fallback for small models that wrote `---STATE_JSON---` inline without a
                // preceding newline: only split if there is a `{` JSON object after the last
                // occurrence of `---STATE_JSON---`.
                if let Some(last_delim) = self.full_narrative.rfind(STATE_DELIMITER) {
                    let after = &self.full_narrative[last_delim + STATE_DELIMITER.len()..];
                    if after.contains('{') {
                        let cleaned_json = strip_markdown_json_fences(after);
                        let narrative_only = self.full_narrative[..last_delim].trim_end().to_string();
                        return FinishedStream {
                            trailing_narrative: String::new(),
                            full_narrative: narrative_only,
                            raw_state_json: if cleaned_json.is_empty() {
                                None
                            } else {
                                Some(cleaned_json)
                            },
                        };
                    }
                }

                FinishedStream {
                    trailing_narrative: trailing,
                    full_narrative: self.full_narrative.trim_end().to_string(),
                    raw_state_json: None,
                }
            }
            ParserPhase::StateJson => {
                let cleaned_json_raw = strip_thinking_blocks(&self.json_buffer);
                let cleaned = strip_markdown_json_fences(&cleaned_json_raw);
                let raw_state_json = if cleaned.is_empty() {
                    None
                } else {
                    Some(cleaned)
                };
                FinishedStream {
                    trailing_narrative: extra_trailing,
                    full_narrative: self.full_narrative.trim_end().to_string(),
                    raw_state_json,
                }
            }
        }
    }
}

const ALL_NORMAL_MODE_TAGS: &[&str] = &[
    "<|channel>thought",
    "<|thought|>",
    "<think>",
    "<thought>",
    "<thinking>",
    "<reasoning>",
    "<channel|>",
    "<|/thought|>",
    "</think>",
    "</thought>",
    "</thinking>",
    "</reasoning>",
    "<|turn>",
    "<turn|>",
    "<|im_end|>",
    "<|im_start|>",
    "<|eot_id|>",
    "<end_of_turn>",
    "<|think|>",
];

/// Returns the byte offset of the first `STATE_DELIMITER` in `haystack` that begins at the
/// start of a line (only spaces/tabs since the previous `\n` or start of stream).
/// This prevents inline references like `* DELIMITER: ---STATE_JSON---` from prematurely
/// cutting off narrative prose.
fn find_line_start_delimiter(haystack: &str, initial_at_line_start: bool) -> Option<usize> {
    let mut search_from = 0usize;
    while let Some(rel) = haystack[search_from..].find(STATE_DELIMITER) {
        let idx = search_from + rel;
        let line_ok = match haystack[..idx].rfind('\n') {
            Some(nl) => haystack[nl + 1..idx]
                .bytes()
                .all(|b| b == b' ' || b == b'\t' || b == b'\r'),
            None => {
                initial_at_line_start
                    && haystack[..idx]
                        .bytes()
                        .all(|b| b == b' ' || b == b'\t' || b == b'\r')
            }
        };
        if line_ok {
            return Some(idx);
        }
        search_from = idx + STATE_DELIMITER.len();
    }
    None
}

fn update_line_start(mut at_line_start: bool, emitted: &str) -> bool {
    for b in emitted.bytes() {
        if b == b'\n' {
            at_line_start = true;
        } else if b != b' ' && b != b'\t' && b != b'\r' {
            at_line_start = false;
        }
    }
    at_line_start
}

/// Finds the byte length of the longest suffix of `haystack` that is a case-insensitive
/// proper prefix of any ASCII tag in `tags`.
fn longest_ci_prefix_suffix(haystack: &str, tags: &[&str]) -> usize {
    let h = haystack.as_bytes();
    let max_tag = tags.iter().map(|t| t.len()).max().unwrap_or(0);
    let max_k = h.len().min(max_tag.saturating_sub(1));

    for k in (1..=max_k).rev() {
        let suffix = &h[h.len() - k..];
        for &tag in tags {
            let tb = tag.as_bytes();
            if k < tb.len() && suffix.eq_ignore_ascii_case(&tb[..k]) {
                return k;
            }
        }
    }
    0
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
            "“Halt—” the guard snaps---",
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
            "“Halt—” the guard snaps--- then lowers his spear.\n"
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

    #[test]
    fn strips_qwen_think_block_containing_state_delimiter() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        let chunks = [
            "<thi",
            "nk>\n=== LAYER 1: HARD SYSTEM CONTRACT ===\n",
            "Player intent is \"Walk outside\".\n",
            "* DELIMITER: ---STATE_JSON---\n",
            "---STATE_JSON---\n",
            "</th",
            "ink>\n\n",
            "Cold snow stings your cheeks as you step outside.",
            "\n---STATE_JSON---\n",
            "{\"scene\":{\"biome\":\"village\"}}",
        ];

        for c in chunks {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        assert!(parser.in_json_phase());
        assert!(!parser.in_thought_phase());
        let done = parser.finish();
        assert_eq!(
            streamed,
            "Cold snow stings your cheeks as you step outside.\n"
        );
        assert_eq!(
            done.full_narrative,
            "Cold snow stings your cheeks as you step outside."
        );
        assert_eq!(
            done.raw_state_json.as_deref(),
            Some("{\"scene\":{\"biome\":\"village\"}}")
        );
    }

    #[test]
    fn strips_gemma4_thought_channel_across_chunks() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        let chunks = [
            "<|chan",
            "nel>thought\nCurrent State Analysis:\n* DELIMITER: ---STATE_JSON---\n<chan",
            "nel|>\nThe arcane lantern hums against the snowfall.\n---STATE_JSON---\n",
            "{\"quick_actions\":[\"Look around\"]}",
        ];

        for c in chunks {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        let done = parser.finish();
        assert_eq!(streamed, "The arcane lantern hums against the snowfall.\n");
        assert_eq!(
            done.full_narrative,
            "The arcane lantern hums against the snowfall."
        );
        assert_eq!(
            done.raw_state_json.as_deref(),
            Some("{\"quick_actions\":[\"Look around\"]}")
        );
    }

    #[test]
    fn ignores_inline_delimiter_mention_until_line_start_delimiter() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        let chunks = [
            "The scroll mentions * DELIMITER: ---STATE_JSON--- in fading ink.\n",
            "Beyond the threshold, snow drifts lazily.\n",
            "---STATE_JSON---\n",
            "{\"quick_actions\":[\"Step forward\"]}",
        ];

        for c in chunks {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        let done = parser.finish();
        assert!(done.full_narrative.contains("Beyond the threshold"));
        assert!(streamed.contains("Beyond the threshold"));
        assert_eq!(
            done.raw_state_json.as_deref(),
            Some("{\"quick_actions\":[\"Step forward\"]}")
        );
    }

    #[test]
    fn strip_thinking_blocks_handles_orphan_close_and_unclosed_blocks() {
        let with_orphan = "Internal reasoning here.\n</think>\n\n{\"scene\":{\"biome\":\"crypt\"}}";
        assert_eq!(
            strip_thinking_blocks(with_orphan),
            "{\"scene\":{\"biome\":\"crypt\"}}"
        );

        let with_unclosed = "<think>Endless reasoning without closing";
        assert_eq!(strip_thinking_blocks(with_unclosed), "");

        let with_gemma = "<|channel>thought\nAnalyze state\n<channel|>\nActual reply<turn|>";
        assert_eq!(strip_thinking_blocks(with_gemma), "Actual reply");
    }
}
