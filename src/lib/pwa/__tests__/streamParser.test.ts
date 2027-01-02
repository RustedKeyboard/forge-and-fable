import { describe, expect, it } from 'vitest';
import type { SceneDescriptor } from '../../../types/ipc';
import {
  DelimitedStreamParser,
  parseTurnStatePayload,
  stripThinkingBlocks,
} from '../streamParser';

const DEFAULT_SCENE: SceneDescriptor = {
  biome: 'tavern',
  time_of_day: 'night',
  weather: 'clear',
  lighting: 'torchlight_flicker',
  mood: 'calm',
};

describe('DelimitedStreamParser', () => {
  it('splits ---STATE_JSON--- cleanly across arbitrary chunk boundaries', () => {
    const parser = new DelimitedStreamParser();
    const chunks = [
      'The torch ',
      'flickers.\n---ST',
      'ATE_',
      'JSON---\n',
      '{"scene":{"biome":"dungeon","time_of_day":"night","weather":"fog","lighting":"pitch_dark","mood":"tense"},"quick_actions":["Listen at the door"],"tool_calls":[],"codex_updates":[],"audio_cue":"door_creak","image_prompt":null}',
    ];
    let streamed = '';
    for (const c of chunks) {
      const delta = parser.pushChunk(c);
      if (delta) streamed += delta;
    }
    const fin = parser.finish();
    streamed += fin.trailing_narrative;

    expect(streamed.trim()).toBe('The torch flickers.');
    expect(fin.full_narrative).toBe('The torch flickers.');
    expect(fin.raw_state_json).toContain('"biome":"dungeon"');

    const payload = parseTurnStatePayload(fin.raw_state_json!, DEFAULT_SCENE);
    expect(payload.scene.biome).toBe('dungeon');
    expect(payload.audio_cue).toBe('door_creak');
    expect(payload.quick_actions).toEqual(['Listen at the door']);
  });

  it('strips <think> and <|channel>thought blocks across 1-character chunks', () => {
    const input =
      '<think>Plan a goblin ambush.</think>\nA cold draft sweeps the corridor.\n---STATE_JSON---\n{"scene":{"biome":"cavern"},"quick_actions":["Draw steel"],"tool_calls":[],"codex_updates":[],"audio_cue":"danger_sting"}';
    const parser = new DelimitedStreamParser();
    let streamed = '';
    for (const ch of input) {
      const delta = parser.pushChunk(ch);
      if (delta) streamed += delta;
    }
    const fin = parser.finish();
    streamed += fin.trailing_narrative;

    expect(streamed.trim()).toBe('A cold draft sweeps the corridor.');
    expect(fin.full_narrative).toBe('A cold draft sweeps the corridor.');
    expect(fin.raw_state_json).not.toBeNull();
    const parsed = parseTurnStatePayload(fin.raw_state_json!, DEFAULT_SCENE);
    expect(parsed.scene.biome).toBe('cavern');
    expect(parsed.scene.time_of_day).toBe('night'); // falls back cleanly
  });

  it('handles fenced ```json fallback without explicit delimiter', () => {
    const parser = new DelimitedStreamParser();
    const input =
      'Rain drums on the inn shutters.\n```json\n{"scene":{"biome":"tavern","weather":"rain"},"quick_actions":["Order ale"],"tool_calls":[],"codex_updates":[],"audio_cue":"tavern_cheer"}\n```';
    parser.pushChunk(input);
    const fin = parser.finish();
    expect(fin.full_narrative).toBe('Rain drums on the inn shutters.');
    expect(fin.raw_state_json).toBeTruthy();
    const parsed = parseTurnStatePayload(fin.raw_state_json!, DEFAULT_SCENE);
    expect(parsed.scene.weather).toBe('rain');
  });

  it('strips reasoning blocks in non-streaming helper', () => {
    const raw = '<|channel>thought internal plan <channel|>{"ok":true}';
    expect(stripThinkingBlocks(raw)).toBe('{"ok":true}');
  });

  it('extracts and strips <scene_prompt> across 1-character chunks without leaking to prose', () => {
    const input =
      'Rain hammers the mossy ramparts.\n<scene_prompt>rain-lashed obsidian bridge over a glowing chasm, wide angle, no people</scene_prompt>\n---STATE_JSON---\n{"scene":{"biome":"ruins"},"quick_actions":["Cross"],"tool_calls":[],"codex_updates":[],"audio_cue":"none","image_prompt":null}';
    const parser = new DelimitedStreamParser();
    let streamed = '';
    for (const ch of input) {
      const delta = parser.pushChunk(ch);
      if (delta) streamed += delta;
    }
    const fin = parser.finish();
    streamed += fin.trailing_narrative;

    expect(streamed).not.toContain('scene_prompt');
    expect(streamed).not.toContain('obsidian bridge');
    expect(fin.full_narrative).toBe('Rain hammers the mossy ramparts.');
    expect(fin.extracted_scene_prompt).toBe(
      'rain-lashed obsidian bridge over a glowing chasm, wide angle, no people',
    );
    expect(fin.raw_state_json).toContain('"biome":"ruins"');
  });
});
