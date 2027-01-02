import type {
  AudioCue,
  Biome,
  CodexUpdateProposal,
  Lighting,
  LlmToolCall,
  Mood,
  PendingRoll,
  SceneDescriptor,
  TimeOfDay,
  TurnStatePayload,
  Weather,
} from '../../types/ipc';

export const STATE_DELIMITER = '---STATE_JSON---';
export const SCENE_PROMPT_OPEN_TAG = '<scene_prompt>';
export const SCENE_PROMPT_CLOSE_TAG = '</scene_prompt>';

const THOUGHT_TAG_PAIRS: ReadonlyArray<[string, string]> = [
  ['<|channel>thought', '<channel|>'],
  ['<|thought|>', '<|/thought|>'],
  ['<think>', '</think>'],
  ['<thought>', '</thought>'],
  ['<thinking>', '</thinking>'],
  ['<reasoning>', '</reasoning>'],
];

const ORPHAN_CLOSE_TAGS: ReadonlyArray<string> = [
  '<channel|>',
  '<|/thought|>',
  '</think>',
  '</thought>',
  '</thinking>',
  '</reasoning>',
];

const STRAY_CONTROL_TOKENS: ReadonlyArray<string> = [
  '<|turn>',
  '<turn|>',
  '<|im_end|>',
  '<|im_start|>',
  '<|eot_id|>',
  '<end_of_turn>',
  '<|think|>',
];

const ALL_NORMAL_MODE_TAGS: ReadonlyArray<string> = [
  ...THOUGHT_TAG_PAIRS.map(([open]) => open),
  SCENE_PROMPT_OPEN_TAG,
  SCENE_PROMPT_CLOSE_TAG,
  ...ORPHAN_CLOSE_TAGS,
  ...STRAY_CONTROL_TOKENS,
];

const STATE_JSON_ROOT_KEYS: ReadonlyArray<string> = [
  '"scene"',
  '"pending_roll"',
  '"quick_actions"',
  '"tool_calls"',
  '"codex_updates"',
  '"audio_cue"',
  '"image_prompt"',
];

const VALID_BIOMES = new Set<Biome>([
  'tavern',
  'village',
  'forest',
  'dungeon',
  'cavern',
  'ruins',
  'swamp',
  'mountain',
  'plains',
  'castle',
  'crypt',
  'coast',
]);
const VALID_TIMES = new Set<TimeOfDay>(['dawn', 'day', 'sunset', 'night']);
const VALID_WEATHERS = new Set<Weather>(['clear', 'fog', 'rain', 'storm', 'snow', 'embers', 'dust']);
const VALID_LIGHTINGS = new Set<Lighting>([
  'daylight',
  'torchlight_flicker',
  'moonlight',
  'arcane_glow',
  'pitch_dark',
]);
const VALID_MOODS = new Set<Mood>(['calm', 'mysterious', 'tense', 'combat', 'triumphant', 'grim']);
const VALID_AUDIO_CUES = new Set<AudioCue>([
  'none',
  'dice_clatter',
  'sword_clash',
  'spell_cast',
  'door_creak',
  'tavern_cheer',
  'level_up',
  'danger_sting',
]);

export interface FinishedStream {
  trailing_narrative: string;
  full_narrative: string;
  raw_state_json: string | null;
  extracted_scene_prompt: string | null;
}

export function extractAndStripScenePrompt(raw: string): {
  text: string;
  scenePrompt: string | null;
} {
  let text = raw;
  let extracted: string | null = null;

  while (true) {
    const lower = text.toLowerCase();
    const openIdx = lower.indexOf(SCENE_PROMPT_OPEN_TAG);
    if (openIdx === -1) break;
    const afterOpen = openIdx + SCENE_PROMPT_OPEN_TAG.length;
    const relClose = lower.indexOf(SCENE_PROMPT_CLOSE_TAG, afterOpen);
    if (relClose !== -1) {
      const inner = text.slice(afterOpen, relClose).replace(/\s+/g, ' ').trim();
      if (inner) extracted = inner;
      text = text.slice(0, openIdx) + text.slice(relClose + SCENE_PROMPT_CLOSE_TAG.length);
    } else {
      const inner = text.slice(afterOpen).replace(/\s+/g, ' ').trim();
      if (inner) extracted = inner;
      text = text.slice(0, openIdx);
      break;
    }
  }

  const lower = text.toLowerCase();
  if (lower.includes(SCENE_PROMPT_CLOSE_TAG)) {
    text = text.replace(/<\/scene_prompt>/gi, '');
  }

  return { text, scenePrompt: extracted };
}

export function stripThinkingBlocks(raw: string): string {
  let text = raw;

  while (true) {
    const lower = text.toLowerCase();
    let best: { idx: number; openLen: number; closeTag: string } | null = null;
    for (const [open, close] of THOUGHT_TAG_PAIRS) {
      const idx = lower.indexOf(open);
      if (idx !== -1 && (best === null || idx < best.idx)) {
        best = { idx, openLen: open.length, closeTag: close };
      }
    }
    if (!best) break;
    const afterOpen = best.idx + best.openLen;
    const relClose = lower.indexOf(best.closeTag, afterOpen);
    if (relClose !== -1) {
      text = text.slice(0, best.idx) + text.slice(relClose + best.closeTag.length);
    } else {
      text = text.slice(0, best.idx);
      break;
    }
  }

  const lower = text.toLowerCase();
  let afterOrphan = -1;
  for (const close of ORPHAN_CLOSE_TAGS) {
    const idx = lower.lastIndexOf(close);
    if (idx !== -1) {
      afterOrphan = Math.max(afterOrphan, idx + close.length);
    }
  }
  if (afterOrphan >= 0) {
    text = text.slice(afterOrphan);
  }

  for (const tok of STRAY_CONTROL_TOKENS) {
    if (text.includes(tok)) {
      text = text.split(tok).join('');
    }
  }

  return text.trim();
}

export function stripMarkdownJsonFences(raw: string): string {
  const trimmed = raw.trim();
  let unfenced = trimmed;
  if (trimmed.startsWith('```')) {
    const rest = trimmed.slice(3);
    const nl = rest.indexOf('\n');
    const body = nl >= 0 ? rest.slice(nl + 1) : rest;
    const bodyTrimmed = body.trim();
    unfenced = bodyTrimmed.endsWith('```')
      ? bodyTrimmed.slice(0, -3).trim()
      : bodyTrimmed;
  }

  const start = unfenced.indexOf('{');
  const end = unfenced.lastIndexOf('}');
  if (start !== -1 && end !== -1 && start <= end) {
    return unfenced.slice(start, end + 1);
  }
  return unfenced;
}

type StateMatch =
  | { kind: 'matched'; jsonOffset: number }
  | { kind: 'partial' }
  | { kind: 'no_match' };

type StateScanResult =
  | { kind: 'matched'; narrativeCut: number; jsonStart: number }
  | { kind: 'hold_from'; idx: number }
  | { kind: 'all_clear' };

/**
 * Stateful streaming parser mirroring `crates/rpg-llm/src/stream_parser.rs`.
 */
export class DelimitedStreamParser {
  private phase: 'narrative' | 'state_json' = 'narrative';
  private thoughtCloseTag: string | null = null;
  private inScenePrompt = false;
  private scenePromptAcc = '';
  private scenePromptLatest: string | null = null;
  private thoughtBuf = '';
  private trimLeadingAfterThought = false;
  private pendingNarrative = '';
  private fullNarrative = '';
  private preOrphanNarrative = '';
  private jsonBuffer = '';
  private atLineStart = true;

  inJsonPhase(): boolean {
    return this.phase === 'state_json';
  }

  inThoughtPhase(): boolean {
    return this.thoughtCloseTag !== null;
  }

  pushChunk(chunk: string): string | null {
    if (!chunk) return null;
    const visible = this.filterThoughtChunk(chunk);
    if (!visible) return null;
    return this.pushVisibleChunk(visible);
  }

  private filterThoughtChunk(chunk: string): string {
    this.thoughtBuf += chunk;
    let out = '';

    while (true) {
      if (this.inScenePrompt) {
        const lower = this.thoughtBuf.toLowerCase();
        const idx = lower.indexOf(SCENE_PROMPT_CLOSE_TAG);
        if (idx !== -1) {
          if (idx > 0) this.scenePromptAcc += this.thoughtBuf.slice(0, idx);
          const normalized = this.scenePromptAcc.replace(/\s+/g, ' ').trim();
          if (normalized) this.scenePromptLatest = normalized;
          this.scenePromptAcc = '';
          this.thoughtBuf = this.thoughtBuf.slice(idx + SCENE_PROMPT_CLOSE_TAG.length);
          this.inScenePrompt = false;
          if (!this.fullNarrative && !this.pendingNarrative) {
            this.trimLeadingAfterThought = true;
          }
          continue;
        }
        const keep = longestCiPrefixSuffix(this.thoughtBuf, [SCENE_PROMPT_CLOSE_TAG]);
        const takeLen = this.thoughtBuf.length - keep;
        if (takeLen > 0) {
          this.scenePromptAcc += this.thoughtBuf.slice(0, takeLen);
          this.thoughtBuf = this.thoughtBuf.slice(takeLen);
        }
        break;
      }

      if (this.thoughtCloseTag !== null) {
        const lower = this.thoughtBuf.toLowerCase();
        const idx = lower.indexOf(this.thoughtCloseTag);
        if (idx !== -1) {
          this.thoughtBuf = this.thoughtBuf.slice(idx + this.thoughtCloseTag.length);
          this.thoughtCloseTag = null;
          if (!this.fullNarrative && !this.pendingNarrative) {
            this.trimLeadingAfterThought = true;
          }
          continue;
        }
        const keep = longestCiPrefixSuffix(this.thoughtBuf, [this.thoughtCloseTag]);
        const dropLen = this.thoughtBuf.length - keep;
        if (dropLen > 0) this.thoughtBuf = this.thoughtBuf.slice(dropLen);
        break;
      }

      if (this.trimLeadingAfterThought) {
        const trimmed = this.thoughtBuf.replace(/^[ \t\r\n]+/, '');
        this.thoughtBuf = trimmed;
        if (!this.thoughtBuf) break;
        this.trimLeadingAfterThought = false;
      }

      const lower = this.thoughtBuf.toLowerCase();
      let nextOpen: { idx: number; tagLen: number; closeTag: string | null } | null = null;
      const sceneOpenIdx = lower.indexOf(SCENE_PROMPT_OPEN_TAG);
      if (sceneOpenIdx !== -1) {
        nextOpen = {
          idx: sceneOpenIdx,
          tagLen: SCENE_PROMPT_OPEN_TAG.length,
          closeTag: '__scene_prompt__',
        };
      }
      for (const [open, close] of THOUGHT_TAG_PAIRS) {
        const idx = lower.indexOf(open);
        if (idx !== -1 && (nextOpen === null || idx < nextOpen.idx)) {
          nextOpen = { idx, tagLen: open.length, closeTag: close };
        }
      }
      for (const tok of STRAY_CONTROL_TOKENS) {
        const idx = lower.indexOf(tok);
        if (idx !== -1 && (nextOpen === null || idx < nextOpen.idx)) {
          nextOpen = { idx, tagLen: tok.length, closeTag: null };
        }
      }

      if (nextOpen) {
        if (nextOpen.idx > 0) out += this.thoughtBuf.slice(0, nextOpen.idx);
        this.thoughtBuf = this.thoughtBuf.slice(nextOpen.idx + nextOpen.tagLen);
        if (nextOpen.closeTag === '__scene_prompt__') {
          this.scenePromptAcc = '';
          this.inScenePrompt = true;
        } else if (nextOpen.closeTag) {
          this.thoughtCloseTag = nextOpen.closeTag;
        }
        continue;
      }

      let nextOrphan: { idx: number; tagLen: number } | null = null;
      for (const close of ORPHAN_CLOSE_TAGS) {
        const idx = lower.indexOf(close);
        if (idx !== -1 && (nextOrphan === null || idx < nextOrphan.idx)) {
          nextOrphan = { idx, tagLen: close.length };
        }
      }

      if (nextOrphan) {
        if (this.phase === 'state_json') {
          if (nextOrphan.idx > 0) out += this.thoughtBuf.slice(0, nextOrphan.idx);
          this.thoughtBuf = this.thoughtBuf.slice(nextOrphan.idx + nextOrphan.tagLen);
          continue;
        }
        const snapshot =
          this.fullNarrative +
          this.pendingNarrative +
          out +
          this.thoughtBuf.slice(0, nextOrphan.idx);
        if (snapshot.trim()) this.preOrphanNarrative = snapshot;

        this.thoughtBuf = this.thoughtBuf.slice(nextOrphan.idx + nextOrphan.tagLen);
        this.pendingNarrative = '';
        this.fullNarrative = '';
        this.atLineStart = true;
        this.trimLeadingAfterThought = true;
        out = '';
        continue;
      }

      const keep = longestCiPrefixSuffix(this.thoughtBuf, ALL_NORMAL_MODE_TAGS);
      const emitLen = this.thoughtBuf.length - keep;
      if (emitLen > 0) {
        out += this.thoughtBuf.slice(0, emitLen);
        this.thoughtBuf = this.thoughtBuf.slice(emitLen);
      }
      break;
    }

    return out;
  }

  private pushVisibleChunk(chunk: string): string | null {
    if (this.phase === 'state_json') {
      this.jsonBuffer += chunk;
      return null;
    }

    this.pendingNarrative += chunk;
    const scan = scanNarrativeForStateStart(this.pendingNarrative, this.atLineStart);
    if (scan.kind === 'matched') {
      const emitted = this.pendingNarrative.slice(0, scan.narrativeCut);
      const afterDelim = this.pendingNarrative.slice(scan.jsonStart);
      this.jsonBuffer += afterDelim;
      this.pendingNarrative = '';
      this.phase = 'state_json';
      if (emitted) {
        this.fullNarrative += emitted;
        this.atLineStart = updateLineStart(this.atLineStart, emitted);
        return emitted;
      }
      return null;
    }
    if (scan.kind === 'hold_from') {
      if (scan.idx === 0) return null;
      const emitted = this.pendingNarrative.slice(0, scan.idx);
      this.pendingNarrative = this.pendingNarrative.slice(scan.idx);
      this.fullNarrative += emitted;
      this.atLineStart = updateLineStart(this.atLineStart, emitted);
      return emitted;
    }
    if (!this.pendingNarrative) return null;
    const emitted = this.pendingNarrative;
    this.pendingNarrative = '';
    this.fullNarrative += emitted;
    this.atLineStart = updateLineStart(this.atLineStart, emitted);
    return emitted;
  }

  finish(): FinishedStream {
    let extraTrailing = '';
    if (this.inScenePrompt) {
      this.scenePromptAcc += this.thoughtBuf;
      this.thoughtBuf = '';
      const normalized = this.scenePromptAcc.replace(/\s+/g, ' ').trim();
      if (normalized) this.scenePromptLatest = normalized;
      this.scenePromptAcc = '';
      this.inScenePrompt = false;
    }

    if (this.thoughtCloseTag === null && this.thoughtBuf) {
      const leftover = this.thoughtBuf;
      this.thoughtBuf = '';
      if (!this.trimLeadingAfterThought || leftover.trim()) {
        const cleaned = this.trimLeadingAfterThought ? leftover.trimStart() : leftover;
        if (cleaned) {
          const delta = this.pushVisibleChunk(cleaned);
          if (delta) extraTrailing += delta;
        }
      }
    }

    if (this.phase === 'narrative') {
      let trailing = extraTrailing + this.pendingNarrative;
      this.pendingNarrative = '';
      this.fullNarrative += trailing;

      if (!this.fullNarrative.trim() && this.preOrphanNarrative.trim()) {
        this.fullNarrative = this.preOrphanNarrative;
        this.preOrphanNarrative = '';
        trailing = '';
      }

      const inline = splitInlineOrTrailingStateJson(this.fullNarrative);
      if (inline) {
        const stripped = extractAndStripScenePrompt(inline.narrative);
        return {
          trailing_narrative: '',
          full_narrative: stripped.text.trimEnd(),
          raw_state_json: inline.json || null,
          extracted_scene_prompt: this.scenePromptLatest ?? stripped.scenePrompt,
        };
      }

      const stripped = extractAndStripScenePrompt(this.fullNarrative);
      return {
        trailing_narrative: stripped.text.trim() ? trailing : '',
        full_narrative: stripped.text.trimEnd(),
        raw_state_json: null,
        extracted_scene_prompt: this.scenePromptLatest ?? stripped.scenePrompt,
      };
    }

    const jsonStripped = extractAndStripScenePrompt(this.jsonBuffer);
    const cleanedRaw = stripThinkingBlocks(jsonStripped.text);
    const cleaned = stripMarkdownJsonFences(cleanedRaw);
    const narrStripped = extractAndStripScenePrompt(this.fullNarrative);
    return {
      trailing_narrative: extraTrailing,
      full_narrative: narrStripped.text.trimEnd(),
      raw_state_json: cleaned || null,
      extracted_scene_prompt:
        this.scenePromptLatest ?? jsonStripped.scenePrompt ?? narrStripped.scenePrompt,
    };
  }
}

function scanNarrativeForStateStart(haystack: string, initialAtLineStart: boolean): StateScanResult {
  let firstPartial: number | null = null;

  const checkLine = (lineStart: number): StateScanResult | null => {
    const res = matchStateStartAt(haystack.slice(lineStart));
    if (res.kind === 'matched') {
      return {
        kind: 'matched',
        narrativeCut: lineStart,
        jsonStart: lineStart + res.jsonOffset,
      };
    }
    if (res.kind === 'partial' && firstPartial === null) {
      firstPartial = lineStart;
    }
    return null;
  };

  if (initialAtLineStart) {
    const res = checkLine(0);
    if (res) return res;
  }

  for (let i = 0; i < haystack.length; i++) {
    if (haystack.charCodeAt(i) === 10 && i + 1 < haystack.length) {
      const res = checkLine(i + 1);
      if (res) return res;
    }
  }

  return firstPartial !== null ? { kind: 'hold_from', idx: firstPartial } : { kind: 'all_clear' };
}

function skipHorizontalWs(s: string): number {
  let i = 0;
  while (i < s.length) {
    const c = s.charCodeAt(i);
    if (c === 32 || c === 9 || c === 13) i++;
    else break;
  }
  return i;
}

function skipAllWs(s: string): number {
  let i = 0;
  while (i < s.length) {
    const c = s.charCodeAt(i);
    if (c === 32 || c === 9 || c === 13 || c === 10) i++;
    else break;
  }
  return i;
}

function startsWithCi(haystack: string, needle: string): boolean {
  return haystack.length >= needle.length && haystack.slice(0, needle.length).toLowerCase() === needle;
}

function isCiProperPrefix(candidate: string, full: string): boolean {
  return (
    candidate.length > 0 &&
    candidate.length < full.length &&
    full.startsWith(candidate.toLowerCase())
  );
}

function matchStateStartAt(s: string): StateMatch {
  const i = skipHorizontalWs(s);
  if (i >= s.length) return { kind: 'no_match' };
  const rest = s.slice(i);

  for (const matcher of [
    matchExplicitDelimiter,
    matchCodeFence,
    matchBareStateJson,
    matchDashSeparatorThenState,
  ]) {
    const res = matcher(rest);
    if (res.kind === 'matched') return { kind: 'matched', jsonOffset: i + res.jsonOffset };
    if (res.kind === 'partial') return res;
  }

  return { kind: 'no_match' };
}

function matchExplicitDelimiter(rest: string): StateMatch {
  const exact = ['---state_json---', '**---state_json---**', '--state_json--'];
  for (const delim of exact) {
    if (startsWithCi(rest, delim)) return { kind: 'matched', jsonOffset: delim.length };
  }

  const lineDelims = ['---state_json', '--state_json', 'state_json:'];
  for (const delim of lineDelims) {
    if (startsWithCi(rest, delim)) {
      const after = rest.slice(delim.length);
      if (!after) return { kind: 'partial' };
      if (/^-+$/.test(after) && after.length < 3) return { kind: 'partial' };
      const ws = skipHorizontalWs(after);
      const tail = after.slice(ws);
      if (!tail) return { kind: 'partial' };
      if (tail.startsWith('\n') || tail.startsWith('{') || tail.startsWith('```')) {
        return { kind: 'matched', jsonOffset: delim.length };
      }
    }
  }

  for (const delim of [...exact, 'state_json:']) {
    if (isCiProperPrefix(rest, delim)) return { kind: 'partial' };
  }

  return { kind: 'no_match' };
}

function matchCodeFence(rest: string): StateMatch {
  if (!rest.startsWith('`')) return { kind: 'no_match' };
  if (rest === '`' || rest === '``') return { kind: 'partial' };
  if (!rest.startsWith('```')) return { kind: 'no_match' };

  const afterTicks = rest.slice(3);
  const lang = afterTicks.slice(skipHorizontalWs(afterTicks));
  if (!lang) return rest.length <= 16 ? { kind: 'partial' } : { kind: 'no_match' };

  if (startsWithCi(lang, 'json')) {
    const afterLang = lang.slice(4);
    if (!afterLang) return { kind: 'partial' };
    if (/^[\n\r \t{]/.test(afterLang)) return { kind: 'matched', jsonOffset: 0 };
    return { kind: 'no_match' };
  }
  if (isCiProperPrefix(lang, 'json')) return { kind: 'partial' };

  if (lang.startsWith('\n')) {
    const body = lang.slice(skipAllWs(lang));
    if (!body) return rest.length <= 32 ? { kind: 'partial' } : { kind: 'no_match' };
    if (body.startsWith('{')) return { kind: 'matched', jsonOffset: 0 };
  }

  return { kind: 'no_match' };
}

function matchBareStateJson(rest: string): StateMatch {
  if (!rest.startsWith('{')) return { kind: 'no_match' };
  const inner = rest.slice(1);
  const keySlice = inner.slice(skipAllWs(inner));
  if (!keySlice) return rest.length <= 64 ? { kind: 'partial' } : { kind: 'no_match' };

  for (const key of STATE_JSON_ROOT_KEYS) {
    if (keySlice.startsWith(key)) {
      const afterKey = keySlice.slice(key.length);
      const afterWs = afterKey.slice(skipHorizontalWs(afterKey));
      if (!afterWs) return rest.length <= 64 ? { kind: 'partial' } : { kind: 'no_match' };
      if (afterWs.startsWith(':')) return { kind: 'matched', jsonOffset: 0 };
      return { kind: 'no_match' };
    }
    if (rest.length <= 64 && key.startsWith(keySlice)) {
      return { kind: 'partial' };
    }
  }
  return { kind: 'no_match' };
}

function matchDashSeparatorThenState(rest: string): StateMatch {
  if (!rest.startsWith('-')) return { kind: 'no_match' };
  let dashCount = 0;
  while (dashCount < rest.length && rest.charCodeAt(dashCount) === 45) dashCount++;
  if (dashCount === 1) return rest.length === 1 ? { kind: 'partial' } : { kind: 'no_match' };
  if (dashCount > 6) return { kind: 'no_match' };

  const afterDashes = rest.slice(dashCount);
  const hws = skipHorizontalWs(afterDashes);
  const tail = afterDashes.slice(hws);
  if (!tail) return rest.length <= 16 ? { kind: 'partial' } : { kind: 'no_match' };
  if (!tail.startsWith('\n')) return { kind: 'no_match' };

  const nextWs = skipAllWs(tail);
  const nextOffset = dashCount + hws + nextWs;
  const nextRest = rest.slice(nextOffset);
  if (!nextRest) return rest.length <= 32 ? { kind: 'partial' } : { kind: 'no_match' };

  for (const sub of [
    matchExplicitDelimiter(nextRest),
    matchCodeFence(nextRest),
    matchBareStateJson(nextRest),
  ]) {
    if (sub.kind === 'matched') return { kind: 'matched', jsonOffset: nextOffset + sub.jsonOffset };
    if (sub.kind === 'partial') return sub;
  }
  return { kind: 'no_match' };
}

function trimTrailingSeparatorLine(narrative: string): string {
  const trimmed = narrative.trimEnd();
  const nl = trimmed.lastIndexOf('\n');
  if (nl >= 0) {
    const lastLine = trimmed.slice(nl + 1).trim();
    if (/^-{2,6}$/.test(lastLine)) return trimmed.slice(0, nl).trimEnd();
  } else if (/^-{2,6}$/.test(trimmed)) {
    return '';
  }
  return trimmed;
}

function splitInlineOrTrailingStateJson(
  full: string,
): { narrative: string; json: string } | null {
  const lower = full.toLowerCase();

  const lastDelim = lower.lastIndexOf('---state_json---');
  if (lastDelim !== -1) {
    const after = full.slice(lastDelim + STATE_DELIMITER.length);
    if (after.includes('{')) {
      return {
        narrative: trimTrailingSeparatorLine(full.slice(0, lastDelim)),
        json: stripMarkdownJsonFences(after),
      };
    }
  }

  const fenceIdx = lower.lastIndexOf('```json');
  if (fenceIdx !== -1) {
    const after = full.slice(fenceIdx);
    if (after.includes('{')) {
      return {
        narrative: trimTrailingSeparatorLine(full.slice(0, fenceIdx)),
        json: stripMarkdownJsonFences(after),
      };
    }
  }

  const sceneKeyIdx = full.lastIndexOf('"scene"');
  if (sceneKeyIdx !== -1) {
    const braceIdx = full.lastIndexOf('{', sceneKeyIdx);
    if (braceIdx !== -1) {
      const between = full.slice(braceIdx + 1, sceneKeyIdx);
      if (/^[ \t\r\n]*$/.test(between)) {
        const before = full.slice(0, braceIdx).trimEnd();
        const beforeUnfenced = before.endsWith('```') ? before.slice(0, -3) : before;
        return {
          narrative: trimTrailingSeparatorLine(beforeUnfenced),
          json: stripMarkdownJsonFences(full.slice(braceIdx)),
        };
      }
    }
  }

  return null;
}

function updateLineStart(atLineStart: boolean, emitted: string): boolean {
  let state = atLineStart;
  for (let i = 0; i < emitted.length; i++) {
    const c = emitted.charCodeAt(i);
    if (c === 10) state = true;
    else if (c !== 32 && c !== 9 && c !== 13) state = false;
  }
  return state;
}

function longestCiPrefixSuffix(haystack: string, tags: ReadonlyArray<string>): number {
  let maxTag = 0;
  for (const t of tags) maxTag = Math.max(maxTag, t.length);
  const maxK = Math.min(haystack.length, Math.max(0, maxTag - 1));
  const lower = haystack.toLowerCase();

  for (let k = maxK; k >= 1; k--) {
    const suffix = lower.slice(lower.length - k);
    for (const tag of tags) {
      if (k < tag.length && tag.startsWith(suffix)) {
        return k;
      }
    }
  }
  return 0;
}

// ============================================================================
// TurnStatePayload Validation & Normalization
// ============================================================================

export function fallbackTurnStatePayload(currentScene: SceneDescriptor): TurnStatePayload {
  return {
    scene: structuredClone(currentScene),
    pending_roll: null,
    quick_actions: [
      'Inspect the surroundings carefully',
      'Speak with the nearest figure',
      'Prepare for trouble and move onward',
    ],
    tool_calls: [],
    codex_updates: [],
    audio_cue: 'none',
    image_prompt: null,
  };
}

export function parseTurnStatePayload(
  rawJson: string,
  fallbackScene: SceneDescriptor,
): TurnStatePayload {
  const cleaned = stripMarkdownJsonFences(stripThinkingBlocks(rawJson));
  const obj = JSON.parse(cleaned) as Record<string, unknown>;
  if (!obj || typeof obj !== 'object' || Array.isArray(obj)) {
    throw new Error('State payload must be a JSON object');
  }

  const rawScene = (obj.scene && typeof obj.scene === 'object' ? obj.scene : {}) as Record<
    string,
    unknown
  >;
  const normEnum = (val: unknown): string =>
    typeof val === 'string' ? val.trim().toLowerCase().replace(/[\s-]+/g, '_') : '';

  const biomeCand = normEnum(rawScene.biome) as Biome;
  const timeCand = normEnum(rawScene.time_of_day) as TimeOfDay;
  const weatherCand = normEnum(rawScene.weather) as Weather;
  const lightingCand = normEnum(rawScene.lighting) as Lighting;
  const moodCand = normEnum(rawScene.mood) as Mood;

  const scene: SceneDescriptor = {
    biome: VALID_BIOMES.has(biomeCand) ? biomeCand : fallbackScene.biome,
    time_of_day: VALID_TIMES.has(timeCand) ? timeCand : fallbackScene.time_of_day,
    weather: VALID_WEATHERS.has(weatherCand) ? weatherCand : fallbackScene.weather,
    lighting: VALID_LIGHTINGS.has(lightingCand) ? lightingCand : fallbackScene.lighting,
    mood: VALID_MOODS.has(moodCand) ? moodCand : fallbackScene.mood,
  };

  let pendingRoll: PendingRoll | null = null;
  if (obj.pending_roll && typeof obj.pending_roll === 'object') {
    const pr = obj.pending_roll as Record<string, unknown>;
    if (typeof pr.stat === 'string' && pr.stat.trim()) {
      pendingRoll = {
        stat: pr.stat.trim(),
        dc: typeof pr.dc === 'number' && Number.isFinite(pr.dc) ? Math.round(pr.dc) : 12,
        reason: typeof pr.reason === 'string' ? pr.reason.trim() : 'Skill check',
      };
    }
  }

  const quickActions = Array.isArray(obj.quick_actions)
    ? obj.quick_actions
        .filter((q): q is string => typeof q === 'string' && q.trim().length > 0)
        .map((q) => q.trim())
        .slice(0, 4)
    : [];

  const toolCalls: LlmToolCall[] = Array.isArray(obj.tool_calls)
    ? obj.tool_calls
        .filter(
          (t): t is Record<string, unknown> =>
            Boolean(t) && typeof t === 'object' && typeof (t as Record<string, unknown>).tool === 'string',
        )
        .map((t) => ({
          tool: String(t.tool),
          args:
            t.args && typeof t.args === 'object' && !Array.isArray(t.args)
              ? (t.args as Record<string, unknown>)
              : {},
        }))
    : [];

  const codexUpdates: CodexUpdateProposal[] = Array.isArray(obj.codex_updates)
    ? obj.codex_updates
        .filter(
          (c): c is Record<string, unknown> =>
            Boolean(c) &&
            typeof c === 'object' &&
            typeof (c as Record<string, unknown>).name === 'string' &&
            typeof (c as Record<string, unknown>).note === 'string',
        )
        .map((c) => {
          const kindRaw = normEnum(c.kind);
          const kind: CodexUpdateProposal['kind'] =
            kindRaw === 'npc' || kindRaw === 'location' || kindRaw === 'quest'
              ? kindRaw
              : 'location';
          return {
            kind,
            name: String(c.name).trim(),
            note: String(c.note).trim(),
          };
        })
    : [];

  const cueCand = normEnum(obj.audio_cue) as AudioCue;
  const audioCue: AudioCue = VALID_AUDIO_CUES.has(cueCand) ? cueCand : 'none';

  const imagePrompt =
    typeof obj.image_prompt === 'string' && obj.image_prompt.trim()
      ? obj.image_prompt.trim()
      : null;

  return {
    scene,
    pending_roll: pendingRoll,
    quick_actions:
      quickActions.length > 0
        ? quickActions
        : ['Survey your surroundings', 'Press ahead carefully'],
    tool_calls: toolCalls,
    codex_updates: codexUpdates,
    audio_cue: audioCue,
    image_prompt: imagePrompt,
  };
}
