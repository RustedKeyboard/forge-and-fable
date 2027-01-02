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
pub const SCENE_PROMPT_OPEN_TAG: &str = "<scene_prompt>";
pub const SCENE_PROMPT_CLOSE_TAG: &str = "</scene_prompt>";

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
    InScenePrompt,
}

/// Extracts and strips any `<scene_prompt>...</scene_prompt>` tags (case-insensitive) from
/// non-streaming prose, returning `(cleaned_text, last_non_empty_scene_prompt)`.
pub fn extract_and_strip_scene_prompt(raw: &str) -> (String, Option<String>) {
    let mut text = raw.to_string();
    let mut extracted: Option<String> = None;

    loop {
        let lower = text.to_ascii_lowercase();
        let Some(open_idx) = lower.find(SCENE_PROMPT_OPEN_TAG) else {
            break;
        };
        let after_open = open_idx + SCENE_PROMPT_OPEN_TAG.len();
        if let Some(rel_close) = lower[after_open..].find(SCENE_PROMPT_CLOSE_TAG) {
            let inner = text[after_open..after_open + rel_close]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !inner.is_empty() {
                extracted = Some(inner);
            }
            let end_idx = after_open + rel_close + SCENE_PROMPT_CLOSE_TAG.len();
            text.replace_range(open_idx..end_idx, "");
        } else {
            // Unclosed `<scene_prompt>` tag: drop from visible narrative and keep inner text if non-empty.
            let inner = text[after_open..]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !inner.is_empty() {
                extracted = Some(inner);
            }
            text.truncate(open_idx);
            break;
        }
    }

    // Strip any orphan closing tag left behind.
    let lower = text.to_ascii_lowercase();
    if lower.contains(SCENE_PROMPT_CLOSE_TAG) {
        let mut cleaned = String::with_capacity(text.len());
        let mut cursor = 0usize;
        while let Some(rel) = lower[cursor..].find(SCENE_PROMPT_CLOSE_TAG) {
            let idx = cursor + rel;
            cleaned.push_str(&text[cursor..idx]);
            cursor = idx + SCENE_PROMPT_CLOSE_TAG.len();
        }
        cleaned.push_str(&text[cursor..]);
        text = cleaned;
    }

    (text, extracted)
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

/// Strips echoed prompt-contract headers (`=== LAYER 1: ... ===`, `PART 1:`, `NARRATIVE:`)
/// that small quantized models occasionally repeat at the start of their prose output.
pub fn strip_leaked_prompt_headers(raw: &str) -> String {
    let mut lines: Vec<&str> = raw.lines().collect();
    let mut start = 0usize;
    while start < lines.len() {
        let trimmed = lines[start].trim();
        if trimmed.is_empty() || is_leaked_header_line(trimmed) {
            start += 1;
        } else {
            break;
        }
    }
    if start == 0 {
        return raw.to_string();
    }
    lines.drain(0..start);
    lines.join("\n")
}

fn is_leaked_header_line(trimmed: &str) -> bool {
    let upper = trimmed.to_ascii_uppercase();
    if upper.starts_with("=== LAYER")
        || upper.starts_with("== LAYER")
        || upper == "PART 1:"
        || upper == "PART 1"
        || upper.starts_with("PART 1:")
        || upper.starts_with("PART 1 —")
        || upper.starts_with("PART 1 -")
        || upper == "NARRATIVE:"
        || upper == "(IMMUTABLE) ==="
    {
        return true;
    }
    // Wrapped continuation of `=== LAYER 1: HARD SYSTEM CONTRACT\n(IMMUTABLE) ===`
    if upper.ends_with("===") && (upper.contains("LAYER ") || upper.contains("IMMUTABLE") || upper.contains("SYSTEM CONTRACT")) {
        return true;
    }
    false
}

fn could_be_leaked_header_prefix(s: &str) -> bool {
    let trimmed = s.trim_start_matches([' ', '\t', '\r', '\n']);
    if trimmed.is_empty() {
        return false;
    }
    let upper = trimmed.to_ascii_uppercase();
    const PREFIXES: &[&str] = &[
        "=== LAYER",
        "== LAYER",
        "PART 1",
        "NARRATIVE:",
        "(IMMUTABLE)",
    ];
    PREFIXES
        .iter()
        .any(|p| upper.starts_with(p) || p.starts_with(&upper))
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
    /// Compact environment prompt captured from `<scene_prompt>...</scene_prompt>`, if emitted.
    pub extracted_scene_prompt: Option<String>,
}

/// Known top-level keys of the Part 2 `TurnStatePayload` JSON contract.
/// Used to detect bare JSON objects (without `---STATE_JSON---` or ```` ```json ````)
/// at line start without false positives on story prose.
const STATE_JSON_ROOT_KEYS: &[&str] = &[
    "\"scene\"",
    "\"pending_roll\"",
    "\"quick_actions\"",
    "\"tool_calls\"",
    "\"codex_updates\"",
    "\"audio_cue\"",
    "\"image_prompt\"",
];

/// Stateful, streaming-safe parser for delimited LLM token streams that filters out
/// model reasoning/thought blocks before splitting narrative prose from `---STATE_JSON---`
/// (as well as common small-model fallbacks such as `--\n```json`, ```` ```json ````, or bare
/// Part 2 JSON objects at line start).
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
    /// Backup of narrative accumulated before an orphan closing thought tag (e.g. stray `</think>`
    /// or `<channel|>` emitted at the very end of a turn). Restored at EOF only if nothing
    /// follows the orphan tag so a stray closing tag can never erase an already-generated story.
    pre_orphan_narrative: String,
    json_buffer: String,
    /// Tracks whether the stream is currently at the start of a line (only horizontal whitespace
    /// seen since the last `\n` or start of narrative).
    at_line_start: bool,
    /// Inner text captured from `<scene_prompt>...</scene_prompt>` tags (stripped from visible prose).
    scene_prompt_acc: String,
    /// Tracks whether we are capturing the latest `<scene_prompt>` block (so multiple tags use the latest).
    scene_prompt_latest: Option<String>,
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
            pre_orphan_narrative: String::new(),
            json_buffer: String::new(),
            at_line_start: true,
            scene_prompt_acc: String::new(),
            scene_prompt_latest: None,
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
                ThoughtState::InScenePrompt => {
                    let lower = self.thought_buf.to_ascii_lowercase();
                    if let Some(idx) = lower.find(SCENE_PROMPT_CLOSE_TAG) {
                        if idx > 0 {
                            self.scene_prompt_acc.push_str(&self.thought_buf[..idx]);
                        }
                        let normalized = self
                            .scene_prompt_acc
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        if !normalized.is_empty() {
                            self.scene_prompt_latest = Some(normalized);
                        }
                        self.scene_prompt_acc.clear();
                        self.thought_buf
                            .drain(..idx + SCENE_PROMPT_CLOSE_TAG.len());
                        self.thought_state = ThoughtState::Normal;
                        if self.full_narrative.is_empty() && self.pending_narrative.is_empty() {
                            self.trim_leading_after_thought = true;
                        }
                        continue;
                    }
                    let keep = longest_ci_prefix_suffix(&self.thought_buf, &[SCENE_PROMPT_CLOSE_TAG]);
                    let take_len = self.thought_buf.len() - keep;
                    if take_len > 0 {
                        self.scene_prompt_acc.push_str(&self.thought_buf[..take_len]);
                        self.thought_buf.drain(..take_len);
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

                    // Check for any complete opening thought tag, `<scene_prompt>`, or stray control token.
                    let next_scene_open = lower
                        .find(SCENE_PROMPT_OPEN_TAG)
                        .map(|idx| (idx, SCENE_PROMPT_OPEN_TAG.len(), Some("__scene_prompt__")));
                    let next_open = THOUGHT_TAG_PAIRS
                        .iter()
                        .filter_map(|&(open, close)| {
                            lower.find(open).map(|idx| (idx, open.len(), Some(close)))
                        })
                        .chain(next_scene_open)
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
                            if close_tag == "__scene_prompt__" {
                                self.scene_prompt_acc.clear();
                                self.thought_state = ThoughtState::InScenePrompt;
                            } else {
                                self.thought_state = ThoughtState::InThought { close_tag };
                            }
                        }
                        continue;
                    }

                    // Check for an orphan closing tag (e.g. prompt prefilled `<think>`):
                    // - If we are already in `StateJson`, NEVER wipe `full_narrative` — just
                    //   preserve any JSON bytes before the stray tag and drop the tag itself.
                    // - In `Narrative`, snapshot already-accumulated prose into
                    //   `pre_orphan_narrative` so if a model emitted a stray `</think>` or
                    //   `<channel|>` at the very end with nothing after it, `finish()` can
                    //   recover the story instead of erasing the entire turn.
                    let next_orphan = ORPHAN_CLOSE_TAGS
                        .iter()
                        .filter_map(|&close| lower.find(close).map(|idx| (idx, close.len())))
                        .min_by_key(|&(idx, _)| idx);

                    if let Some((idx, tag_len)) = next_orphan {
                        if self.phase == ParserPhase::StateJson {
                            if idx > 0 {
                                out.push_str(&self.thought_buf[..idx]);
                            }
                            self.thought_buf.drain(..idx + tag_len);
                            continue;
                        }

                        let mut snapshot = String::new();
                        snapshot.push_str(&self.full_narrative);
                        snapshot.push_str(&self.pending_narrative);
                        snapshot.push_str(&out);
                        if idx > 0 {
                            snapshot.push_str(&self.thought_buf[..idx]);
                        }
                        if !snapshot.trim().is_empty() {
                            self.pre_orphan_narrative = snapshot;
                        }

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

                // Suppress echoed prompt headers (e.g. `=== LAYER 1: HARD SYSTEM CONTRACT ===`)
                // at the very start of narration before emitting any visible prose.
                if self.full_narrative.is_empty() {
                    loop {
                        let trimmed_start = self
                            .pending_narrative
                            .trim_start_matches([' ', '\t', '\r', '\n']);
                        if trimmed_start.is_empty() {
                            break;
                        }
                        if let Some(nl) = self.pending_narrative.find('\n') {
                            let first_line = self.pending_narrative[..nl].trim();
                            if first_line.is_empty() || is_leaked_header_line(first_line) {
                                self.pending_narrative.drain(..=nl);
                                self.at_line_start = true;
                                continue;
                            }
                            break;
                        }
                        if could_be_leaked_header_prefix(&self.pending_narrative)
                            && self.pending_narrative.len() < 120
                        {
                            return None;
                        }
                        break;
                    }
                }

                match scan_narrative_for_state_start(&self.pending_narrative, self.at_line_start) {
                    StateScanResult::Matched {
                        narrative_cut,
                        json_start,
                    } => {
                        let emitted = self.pending_narrative[..narrative_cut].to_string();
                        let after_delim = &self.pending_narrative[json_start..];
                        self.json_buffer.push_str(after_delim);
                        self.pending_narrative.clear();
                        self.phase = ParserPhase::StateJson;

                        if !emitted.is_empty() {
                            self.full_narrative.push_str(&emitted);
                            self.at_line_start = update_line_start(self.at_line_start, &emitted);
                            return Some(emitted);
                        }
                        None
                    }
                    StateScanResult::HoldFrom(hold_idx) => {
                        if hold_idx == 0 {
                            return None;
                        }
                        let emitted = self.pending_narrative[..hold_idx].to_string();
                        self.pending_narrative.drain(..hold_idx);
                        self.full_narrative.push_str(&emitted);
                        self.at_line_start = update_line_start(self.at_line_start, &emitted);
                        Some(emitted)
                    }
                    StateScanResult::AllClear => {
                        if self.pending_narrative.is_empty() {
                            return None;
                        }
                        let emitted = std::mem::take(&mut self.pending_narrative);
                        self.full_narrative.push_str(&emitted);
                        self.at_line_start = update_line_start(self.at_line_start, &emitted);
                        Some(emitted)
                    }
                }
            }
        }
    }

    /// Finalize the stream at EOF, flushing any buffered narrative and cleaning the JSON block.
    pub fn finish(mut self) -> FinishedStream {
        let mut extra_trailing = String::new();

        // If EOF arrives inside an unclosed `<scene_prompt>` tag, save captured prompt text without
        // leaking it into narrative prose.
        if matches!(self.thought_state, ThoughtState::InScenePrompt) {
            self.scene_prompt_acc.push_str(&self.thought_buf);
            self.thought_buf.clear();
            let normalized = self
                .scene_prompt_acc
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !normalized.is_empty() {
                self.scene_prompt_latest = Some(normalized);
            }
            self.scene_prompt_acc.clear();
        }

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

        let extracted_scene_prompt = self.scene_prompt_latest.take();

        match self.phase {
            ParserPhase::Narrative => {
                let mut trailing = extra_trailing;
                trailing.push_str(&std::mem::take(&mut self.pending_narrative));
                self.full_narrative.push_str(&trailing);

                // If a stray orphan closing tag (e.g. `</think>` or `<channel|>`) arrived at
                // EOF with nothing after it, restore the narrative captured before the tag so
                // the generated story is never silently wiped.
                if self.full_narrative.trim().is_empty()
                    && !self.pre_orphan_narrative.trim().is_empty()
                {
                    self.full_narrative = std::mem::take(&mut self.pre_orphan_narrative);
                    trailing.clear();
                }

                // Fallback for models that wrote `---STATE_JSON---`, ```json, or a bare Part 2
                // JSON object inline (without a preceding newline) or after a stray orphan tag.
                if let Some((narrative_only, cleaned_json)) =
                    split_inline_or_trailing_state_json(&self.full_narrative)
                {
                    let (stripped_narr, fallback_prompt) =
                        extract_and_strip_scene_prompt(&narrative_only);
                    let cleaned_narrative = strip_leaked_prompt_headers(&stripped_narr)
                        .trim_end()
                        .to_string();
                    return FinishedStream {
                        trailing_narrative: String::new(),
                        full_narrative: cleaned_narrative,
                        raw_state_json: if cleaned_json.is_empty() {
                            None
                        } else {
                            Some(cleaned_json)
                        },
                        extracted_scene_prompt: extracted_scene_prompt.or(fallback_prompt),
                    };
                }

                let (stripped_narr, fallback_prompt) =
                    extract_and_strip_scene_prompt(&self.full_narrative);
                let cleaned_narrative = strip_leaked_prompt_headers(&stripped_narr)
                    .trim_end()
                    .to_string();
                let cleaned_trailing = if cleaned_narrative.is_empty() {
                    String::new()
                } else {
                    trailing
                };
                FinishedStream {
                    trailing_narrative: cleaned_trailing,
                    full_narrative: cleaned_narrative,
                    raw_state_json: None,
                    extracted_scene_prompt: extracted_scene_prompt.or(fallback_prompt),
                }
            }
            ParserPhase::StateJson => {
                let (json_no_scene_tag, json_prompt) =
                    extract_and_strip_scene_prompt(&self.json_buffer);
                let cleaned_json_raw = strip_thinking_blocks(&json_no_scene_tag);
                let cleaned = strip_markdown_json_fences(&cleaned_json_raw);
                let raw_state_json = if cleaned.is_empty() {
                    None
                } else {
                    Some(cleaned)
                };
                let (stripped_narr, narr_prompt) =
                    extract_and_strip_scene_prompt(&self.full_narrative);
                let cleaned_narrative = strip_leaked_prompt_headers(&stripped_narr)
                    .trim_end()
                    .to_string();
                FinishedStream {
                    trailing_narrative: extra_trailing,
                    full_narrative: cleaned_narrative,
                    raw_state_json,
                    extracted_scene_prompt: extracted_scene_prompt.or(json_prompt).or(narr_prompt),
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
    "<scene_prompt>",
    "</scene_prompt>",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateMatch {
    /// Confirmed Part 2 state block start. `json_offset` is relative to the checked slice.
    Matched { json_offset: usize },
    /// The slice could still grow into a Part 2 state start when more tokens arrive.
    Partial,
    /// Definitely normal narrative prose.
    NoMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateScanResult {
    Matched {
        narrative_cut: usize,
        json_start: usize,
    },
    HoldFrom(usize),
    AllClear,
}

/// Shared line-start detector used by both `DelimitedStreamParser` and `LocalLlamaCpp`'s
/// `JsonCompletionTracker`. Returns `(narrative_cut_idx, json_start_idx)` when a confirmed
/// Part 2 state transition (`---STATE_JSON---`, `--\n```json`, ```` ```json ````, or bare
/// `{"scene":...}`) begins at a line start.
#[cfg_attr(not(feature = "local-llama"), allow(dead_code))]
pub(crate) fn find_state_json_start(
    haystack: &str,
    initial_at_line_start: bool,
) -> Option<(usize, usize)> {
    match scan_narrative_for_state_start(haystack, initial_at_line_start) {
        StateScanResult::Matched {
            narrative_cut,
            json_start,
        } => Some((narrative_cut, json_start)),
        _ => None,
    }
}

fn scan_narrative_for_state_start(
    haystack: &str,
    initial_at_line_start: bool,
) -> StateScanResult {
    let mut first_partial: Option<usize> = None;

    let mut check_line = |line_start: usize| -> Option<StateScanResult> {
        let slice = &haystack[line_start..];
        match match_state_start_at(slice) {
            StateMatch::Matched { json_offset } => Some(StateScanResult::Matched {
                narrative_cut: line_start,
                json_start: line_start + json_offset,
            }),
            StateMatch::Partial => {
                if first_partial.is_none() {
                    first_partial = Some(line_start);
                }
                None
            }
            StateMatch::NoMatch => None,
        }
    };

    if initial_at_line_start {
        if let Some(res) = check_line(0) {
            return res;
        }
    }

    for (idx, b) in haystack.bytes().enumerate() {
        if b == b'\n' {
            let next_line = idx + 1;
            if next_line < haystack.len() {
                if let Some(res) = check_line(next_line) {
                    return res;
                }
            }
        }
    }

    match first_partial {
        Some(idx) => StateScanResult::HoldFrom(idx),
        None => StateScanResult::AllClear,
    }
}

fn skip_horizontal_ws(s: &str) -> usize {
    s.bytes()
        .take_while(|&b| b == b' ' || b == b'\t' || b == b'\r')
        .count()
}

fn skip_all_ws(s: &str) -> usize {
    s.bytes()
        .take_while(|&b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .count()
}

fn starts_with_ci(haystack: &str, needle: &str) -> bool {
    haystack.len() >= needle.len() && haystack.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
}

fn is_ci_proper_prefix(candidate: &str, full: &str) -> bool {
    !candidate.is_empty()
        && candidate.len() < full.len()
        && candidate
            .as_bytes()
            .eq_ignore_ascii_case(&full.as_bytes()[..candidate.len()])
}

/// Checks whether a line-starting slice `s` matches (or is a streaming prefix of):
/// 1. `---STATE_JSON---` (or common typos like `--STATE_JSON--`, `---STATE_JSON`, `**---STATE_JSON---**`, `STATE_JSON:`)
/// 2. Markdown JSON code fences (```` ```json ```` or ```` ```\n{ ````)
/// 3. Bare Part 2 JSON objects starting with a known root key (`{\n  "scene": ...`)
/// 4. A standalone dash separator line (`--`, `---`, `----`) followed by any of (1)-(3)
fn match_state_start_at(s: &str) -> StateMatch {
    let i = skip_horizontal_ws(s);
    if i >= s.len() {
        return StateMatch::NoMatch;
    }
    let rest = &s[i..];

    // 1. Explicit delimiter variants.
    match match_explicit_delimiter(rest) {
        StateMatch::Matched { json_offset } => {
            return StateMatch::Matched {
                json_offset: i + json_offset,
            };
        }
        StateMatch::Partial => return StateMatch::Partial,
        StateMatch::NoMatch => {}
    }

    // 2. Markdown code fence (` ```json ` or ` ```\n{ `).
    match match_code_fence(rest) {
        StateMatch::Matched { json_offset } => {
            return StateMatch::Matched {
                json_offset: i + json_offset,
            };
        }
        StateMatch::Partial => return StateMatch::Partial,
        StateMatch::NoMatch => {}
    }

    // 3. Bare state JSON object (`{ "scene": ... }`).
    match match_bare_state_json(rest) {
        StateMatch::Matched { json_offset } => {
            return StateMatch::Matched {
                json_offset: i + json_offset,
            };
        }
        StateMatch::Partial => return StateMatch::Partial,
        StateMatch::NoMatch => {}
    }

    // 4. Standalone dash separator line (`--` / `---` / `----`) followed by newline + (1)-(3).
    match match_dash_separator_then_state(rest) {
        StateMatch::Matched { json_offset } => StateMatch::Matched {
            json_offset: i + json_offset,
        },
        StateMatch::Partial => StateMatch::Partial,
        StateMatch::NoMatch => StateMatch::NoMatch,
    }
}

fn match_explicit_delimiter(rest: &str) -> StateMatch {
    const EXACT_DELIMS: &[&str] = &[
        "---state_json---",
        "**---state_json---**",
        "--state_json--",
    ];
    for &delim in EXACT_DELIMS {
        if starts_with_ci(rest, delim) {
            return StateMatch::Matched {
                json_offset: delim.len(),
            };
        }
    }

    // Handle truncated delimiters like `---STATE_JSON\n` or `STATE_JSON:\n` only once the
    // line break / JSON opener confirms it is not still completing `---STATE_JSON---`.
    const LINE_DELIMS: &[&str] = &["---state_json", "--state_json", "state_json:"];
    for &delim in LINE_DELIMS {
        if starts_with_ci(rest, delim) {
            let after = &rest[delim.len()..];
            if after.is_empty() {
                return StateMatch::Partial;
            }
            // Wait if trailing dashes are still arriving (`---STATE_JSON-` -> `---STATE_JSON---`).
            if after.bytes().all(|b| b == b'-') && after.len() < 3 {
                return StateMatch::Partial;
            }
            let ws = skip_horizontal_ws(after);
            let tail = &after[ws..];
            if tail.is_empty() {
                return StateMatch::Partial;
            }
            if tail.starts_with('\n') || tail.starts_with('{') || tail.starts_with("```") {
                return StateMatch::Matched {
                    json_offset: delim.len(),
                };
            }
        }
    }

    for &delim in &[
        "---state_json---",
        "**---state_json---**",
        "--state_json--",
        "state_json:",
    ] {
        if is_ci_proper_prefix(rest, delim) {
            return StateMatch::Partial;
        }
    }

    StateMatch::NoMatch
}

fn match_code_fence(rest: &str) -> StateMatch {
    if !rest.starts_with('`') {
        return StateMatch::NoMatch;
    }
    if rest == "`" || rest == "``" {
        return StateMatch::Partial;
    }
    if !rest.starts_with("```") {
        return StateMatch::NoMatch;
    }

    let after_ticks = &rest[3..];
    let hws = skip_horizontal_ws(after_ticks);
    let lang = &after_ticks[hws..];

    if lang.is_empty() {
        return if rest.len() <= 16 {
            StateMatch::Partial
        } else {
            StateMatch::NoMatch
        };
    }

    // ` ```json` (followed by newline, space, or `{`).
    if starts_with_ci(lang, "json") {
        let after_lang = &lang[4..];
        if after_lang.is_empty() {
            return StateMatch::Partial;
        }
        let first = after_lang.as_bytes()[0];
        if matches!(first, b'\n' | b'\r' | b' ' | b'\t' | b'{') {
            return StateMatch::Matched { json_offset: 0 };
        }
        return StateMatch::NoMatch;
    }
    if is_ci_proper_prefix(lang, "json") {
        return StateMatch::Partial;
    }

    // Bare ` ```\n{` fence without explicit `json` language tag.
    if lang.starts_with('\n') {
        let body_offset = skip_all_ws(lang);
        let body = &lang[body_offset..];
        if body.is_empty() {
            return if rest.len() <= 32 {
                StateMatch::Partial
            } else {
                StateMatch::NoMatch
            };
        }
        if body.starts_with('{') {
            return StateMatch::Matched { json_offset: 0 };
        }
    }

    StateMatch::NoMatch
}

fn match_bare_state_json(rest: &str) -> StateMatch {
    if !rest.starts_with('{') {
        return StateMatch::NoMatch;
    }
    if rest.len() > 64 {
        // Still check if it's already a complete match before bailing out on long lines.
        let inner = &rest[1..];
        let ws = skip_all_ws(inner);
        let key_slice = &inner[ws..];
        for &key in STATE_JSON_ROOT_KEYS {
            if key_slice.starts_with(key) {
                let after_key = &key_slice[key.len()..];
                let kws = skip_horizontal_ws(after_key);
                if after_key[kws..].starts_with(':') {
                    return StateMatch::Matched { json_offset: 0 };
                }
            }
        }
        return StateMatch::NoMatch;
    }

    let inner = &rest[1..];
    let ws = skip_all_ws(inner);
    let key_slice = &inner[ws..];
    if key_slice.is_empty() {
        return StateMatch::Partial;
    }

    for &key in STATE_JSON_ROOT_KEYS {
        if key_slice.starts_with(key) {
            let after_key = &key_slice[key.len()..];
            let kws = skip_horizontal_ws(after_key);
            let after_ws = &after_key[kws..];
            if after_ws.is_empty() {
                return StateMatch::Partial;
            }
            if after_ws.starts_with(':') {
                return StateMatch::Matched { json_offset: 0 };
            }
            return StateMatch::NoMatch;
        }
        if key.starts_with(key_slice) {
            return StateMatch::Partial;
        }
    }

    StateMatch::NoMatch
}

fn match_dash_separator_then_state(rest: &str) -> StateMatch {
    if !rest.starts_with('-') {
        return StateMatch::NoMatch;
    }

    let dash_count = rest.bytes().take_while(|&b| b == b'-').count();
    if dash_count == 1 {
        return if rest.len() == 1 {
            StateMatch::Partial
        } else {
            StateMatch::NoMatch
        };
    }
    if dash_count > 6 {
        return StateMatch::NoMatch;
    }

    let after_dashes = &rest[dash_count..];
    let hws = skip_horizontal_ws(after_dashes);
    let tail = &after_dashes[hws..];

    if tail.is_empty() {
        return if rest.len() <= 16 {
            StateMatch::Partial
        } else {
            StateMatch::NoMatch
        };
    }

    if !tail.starts_with('\n') {
        return StateMatch::NoMatch;
    }

    let next_ws = skip_all_ws(tail);
    let next_offset = dash_count + hws + next_ws;
    let next_rest = &rest[next_offset..];

    if next_rest.is_empty() {
        return if rest.len() <= 32 {
            StateMatch::Partial
        } else {
            StateMatch::NoMatch
        };
    }

    // Check whether what follows the standalone `--` / `---` separator line is a
    // delimiter, a markdown JSON fence, or a bare Part 2 JSON object.
    for sub in [
        match_explicit_delimiter(next_rest),
        match_code_fence(next_rest),
        match_bare_state_json(next_rest),
    ] {
        match sub {
            StateMatch::Matched { json_offset } => {
                return StateMatch::Matched {
                    json_offset: next_offset + json_offset,
                };
            }
            StateMatch::Partial => return StateMatch::Partial,
            StateMatch::NoMatch => {}
        }
    }

    StateMatch::NoMatch
}

/// Removes a trailing standalone dash separator line (e.g. `\n--` or `\n---`) from narrative
/// prose when a trailing JSON block was stripped in the EOF fallback.
fn trim_trailing_separator_line(narrative: &str) -> String {
    let trimmed = narrative.trim_end();
    if let Some(nl) = trimmed.rfind('\n') {
        let last_line = trimmed[nl + 1..].trim();
        if (2..=6).contains(&last_line.len()) && last_line.bytes().all(|b| b == b'-') {
            return trimmed[..nl].trim_end().to_string();
        }
    } else if (2..=6).contains(&trimmed.len()) && trimmed.bytes().all(|b| b == b'-') {
        return String::new();
    }
    trimmed.to_string()
}

/// EOF fallback that extracts inline or trailing Part 2 JSON even when the model omitted
/// newlines or `---STATE_JSON---` (e.g. `...clad against it. ```json {"scene":...}` or
/// `--\n```json\n{...}`).
fn split_inline_or_trailing_state_json(full: &str) -> Option<(String, String)> {
    let lower = full.to_ascii_lowercase();

    // 1. Inline `---STATE_JSON---` (case-insensitive) followed by `{`.
    if let Some(last_delim) = lower.rfind("---state_json---") {
        let after = &full[last_delim + STATE_DELIMITER.len()..];
        if after.contains('{') {
            let cleaned_json = strip_markdown_json_fences(after);
            let narrative_only = trim_trailing_separator_line(&full[..last_delim]);
            return Some((narrative_only, cleaned_json));
        }
    }

    // 2. Inline or trailing ```json fence containing `{`.
    if let Some(fence_idx) = lower.rfind("```json") {
        let after = &full[fence_idx..];
        if after.contains('{') {
            let cleaned_json = strip_markdown_json_fences(after);
            let narrative_only = trim_trailing_separator_line(&full[..fence_idx]);
            return Some((narrative_only, cleaned_json));
        }
    }

    // 3. Trailing bare JSON object containing `"scene"` (and/or `"quick_actions"`).
    if let Some(scene_key_idx) = full.rfind("\"scene\"") {
        if let Some(brace_idx) = full[..scene_key_idx].rfind('{') {
            let candidate = &full[brace_idx..];
            let between = &full[brace_idx + 1..scene_key_idx];
            if between.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
                let cleaned_json = strip_markdown_json_fences(candidate);
                // Also strip an immediately preceding bare ``` fence if present.
                let before = full[..brace_idx].trim_end();
                let before_unfenced = before.strip_suffix("```").unwrap_or(before);
                let narrative_only = trim_trailing_separator_line(before_unfenced);
                return Some((narrative_only, cleaned_json));
            }
        }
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

    #[test]
    fn hides_dash_separator_and_markdown_json_fence_during_streaming() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        // Exact pattern emitted by small local models when omitting `---STATE_JSON---`.
        let chunks = [
            "You find yourself in front of Gareth Hawthorne's modest dwelling.\n\n",
            "-",
            "-\n",
            "``",
            "`js",
            "on\n",
            "{\n  \"scene\": {\n    \"biome\": \"village\"\n  },\n",
            "  \"quick_actions\": [\"Knock on door\"]\n",
            "}\n```\n",
        ];

        for c in chunks {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        assert!(parser.in_json_phase());
        let done = parser.finish();
        assert_eq!(
            streamed,
            "You find yourself in front of Gareth Hawthorne's modest dwelling.\n\n"
        );
        assert!(!streamed.contains("--"));
        assert!(!streamed.contains("```"));
        assert!(!streamed.contains("\"scene\""));
        assert_eq!(
            done.full_narrative,
            "You find yourself in front of Gareth Hawthorne's modest dwelling."
        );
        let raw_json = done.raw_state_json.expect("JSON should be extracted");
        assert!(raw_json.starts_with('{') && raw_json.ends_with('}'));
        assert!(raw_json.contains("\"village\""));
    }

    #[test]
    fn hides_bare_state_json_object_at_line_start() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        let chunks = [
            "Snowflakes drift past the lantern.\n\n",
            "{\n  \"sc",
            "ene\": {\"biome\": \"village\"},\n",
            "  \"quick_actions\": [\"Open door\"]\n}",
        ];

        for c in chunks {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        assert!(parser.in_json_phase());
        let done = parser.finish();
        assert_eq!(streamed, "Snowflakes drift past the lantern.\n\n");
        assert_eq!(done.full_narrative, "Snowflakes drift past the lantern.");
        assert!(done
            .raw_state_json
            .as_deref()
            .unwrap_or("")
            .contains("\"Open door\""));
    }

    #[test]
    fn preserves_dash_separator_followed_by_normal_prose() {
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();

        for c in ["First paragraph.\n", "--\n", "Second paragraph."] {
            if let Some(delta) = parser.push_chunk(c) {
                streamed.push_str(&delta);
            }
        }

        assert!(!parser.in_json_phase());
        let done = parser.finish();
        streamed.push_str(&done.trailing_narrative);
        assert_eq!(streamed, "First paragraph.\n--\nSecond paragraph.");
        assert_eq!(done.raw_state_json, None);
    }

    #[test]
    fn stray_orphan_close_tag_after_json_or_at_eof_never_erases_story() {
        // Case 1: stray `</think>` after StateJson must preserve narrative & JSON.
        let mut p1 = DelimitedStreamParser::new();
        let mut s1 = String::new();
        for c in [
            "Cold wind howls through the pines.\n---STATE_JSON---\n",
            "{\"scene\":{\"biome\":\"forest\"}}",
            "</think>",
        ] {
            if let Some(d) = p1.push_chunk(c) {
                s1.push_str(&d);
            }
        }
        let d1 = p1.finish();
        assert_eq!(d1.full_narrative, "Cold wind howls through the pines.");
        assert_eq!(
            d1.raw_state_json.as_deref(),
            Some("{\"scene\":{\"biome\":\"forest\"}}")
        );

        // Case 2: stray `<channel|>` at very end of narrative-only output must restore story.
        let mut p2 = DelimitedStreamParser::new();
        for c in ["You knock on Gareth's cabin door.", "<channel|>"] {
            let _ = p2.push_chunk(c);
        }
        let d2 = p2.finish();
        assert_eq!(d2.full_narrative, "You knock on Gareth's cabin door.");
    }

    #[test]
    fn extracts_and_strips_scene_prompt_across_single_byte_chunks() {
        let input = "Cold mist curls across the broken arches.\n<scene_prompt>rain-lashed obsidian bridge over a glowing chasm, wide angle, no people</scene_prompt>\n---STATE_JSON---\n{\"scene\":{\"biome\":\"ruins\"}}";
        let mut parser = DelimitedStreamParser::new();
        let mut streamed = String::new();
        for ch in input.chars() {
            let mut buf = [0u8; 4];
            if let Some(d) = parser.push_chunk(ch.encode_utf8(&mut buf)) {
                streamed.push_str(&d);
            }
        }
        let done = parser.finish();
        streamed.push_str(&done.trailing_narrative);

        assert!(!streamed.contains("scene_prompt"));
        assert!(!streamed.contains("obsidian bridge"));
        assert_eq!(done.full_narrative, "Cold mist curls across the broken arches.");
        assert_eq!(
            done.extracted_scene_prompt.as_deref(),
            Some("rain-lashed obsidian bridge over a glowing chasm, wide angle, no people")
        );
        assert_eq!(
            done.raw_state_json.as_deref(),
            Some("{\"scene\":{\"biome\":\"ruins\"}}")
        );
    }
}
