import { describe, expect, it } from 'vitest';
import type { CampaignState, GameEvent, TurnStatePayload } from '../../../types/ipc';
import { adjudicateTurn } from '../adjudicator';
import { BUILTIN_DM_PERSONAS } from '../promptBuilder';
import { buildCharacterSheet, replayCampaignEvents } from '../rulesEngine';

function createInitialCampaign(): { state: CampaignState; events: GameEvent[] } {
  const pc = buildCharacterSheet(
    {
      id: 'pc_1',
      name: 'Lyraeth',
      species: 'elf',
      class: 'rogue',
      background: 'Criminal',
      ability_method: 'standard_array',
      abilities: {
        strength: 8,
        dexterity: 15,
        constitution: 12,
        intelligence: 13,
        wisdom: 14,
        charisma: 10,
      },
      skill_proficiencies: ['stealth', 'perception'],
      starting_items: [],
      equipped_weapon_id: null,
      equipped_armor_id: null,
      equipped_shield_id: null,
    },
    0,
  );
  const created: GameEvent = {
    id: 1,
    campaign_id: 'camp_adj',
    seq: 1,
    turn_index: 0,
    timestamp_epoch_s: 1000,
    event_type: 'campaign_created',
    payload: {
      type: 'campaign_created',
      title: 'Shadow Ledger',
      difficulty: 'adventurer',
      persona: BUILTIN_DM_PERSONAS[0],
      rng_seed: 12345,
      initial_party: [pc],
      initial_scene: {
        biome: 'dungeon',
        time_of_day: 'night',
        weather: 'clear',
        lighting: 'torchlight_flicker',
        mood: 'tense',
      },
    },
    narrative_text: null,
  };
  return { state: replayCampaignEvents([created]), events: [created] };
}

describe('adjudicateTurn', () => {
  it('clamps excessive gold/XP, starts combat, rejects disallowed tools, and upserts codex', () => {
    const { state, events } = createInitialCampaign();
    let nextId = 2;
    const payload: TurnStatePayload = {
      scene: { ...state.current_scene, mood: 'combat' },
      pending_roll: null,
      quick_actions: ['Strike the goblin', 'Take cover'],
      tool_calls: [
        { tool: 'change_gold', args: { character_id: 'pc_1', delta: 99999 } },
        { tool: 'award_xp', args: { character_id: 'pc_1', amount: 50000 } },
        { tool: 'start_combat', args: { enemies: [{ name: 'Goblin Raider', cr: 'cr1_4', ac: 99, hp: 500 }] } },
        { tool: 'add_condition', args: { target_id: 'pc_1', condition: 'poisoned' } },
        { tool: 'give_god_mode', args: {} },
      ],
      codex_updates: [
        { kind: 'npc', name: 'Vex the Fence', note: 'Runs a black-market stall near the cistern.' },
      ],
      audio_cue: 'sword_clash',
      image_prompt: null,
    };

    const res = adjudicateTurn({
      campaign: state,
      existingEvents: events,
      existingCodex: [],
      turnIndex: 1,
      timestampEpochS: 2000,
      playerIntent: 'I ambush the goblin sentry.',
      narrative: 'Steel flashes in the torchlight.',
      payload,
      encounterPool: [],
      allocateEventId: () => nextId++,
    });

    // Clamping invariants
    expect(res.finalState.party[0].gold).toBe(15 + 500);
    expect(res.finalState.party[0].xp).toBe(1000);
    expect(res.finalState.party[0].conditions).toContain('poisoned');

    // Combat started with CR 1/4 clamped stats
    expect(res.finalState.mode.mode).toBe('combat');
    if (res.finalState.mode.mode === 'combat') {
      const goblin = res.finalState.mode.combatants.find((c) => c.kind === 'enemy');
      expect(goblin).toBeDefined();
      expect(goblin!.ac).toBeLessThanOrEqual(14);
      expect(goblin!.max_hp).toBeLessThanOrEqual(49);
    }

    // Disallowed tool rejected cleanly
    expect(res.summary.rejected_tool_calls).toHaveLength(1);
    expect(res.summary.rejected_tool_calls[0]).toContain('give_god_mode');

    // Codex updated
    expect(res.updatedCodex).toHaveLength(1);
    expect(res.updatedCodex[0].name).toBe('Vex the Fence');
  });
});
