import { describe, expect, it } from 'vitest';
import type { CreateCampaignRequest } from '../../../types/ipc';
import { PwaDatabase } from '../db';
import {
  clampEntityStats,
  parseDiceExpr,
  SeededDiceRoller,
} from '../rulesEngine';
import { WebPwaBackend } from '../webBackend';

function sampleCreateRequest(
  overrides?: Partial<CreateCampaignRequest>,
): CreateCampaignRequest {
  return {
    campaign_id: 'camp_test_1',
    title: 'Embers of Ironhold',
    difficulty: 'adventurer',
    persona_id: 'classic_chronicler',
    rng_seed: 4242,
    party: [
      {
        id: 'pc_1',
        name: 'Alden Voss',
        species: 'human',
        class: 'fighter',
        background: 'Soldier',
        ability_method: 'standard_array',
        abilities: {
          strength: 15,
          dexterity: 14,
          constitution: 13,
          intelligence: 10,
          wisdom: 12,
          charisma: 8,
        },
        skill_proficiencies: ['athletics', 'perception'],
        starting_items: [],
        equipped_weapon_id: null,
        equipped_armor_id: null,
        equipped_shield_id: null,
      },
    ],
    ...overrides,
  };
}

describe('rulesEngine & WebPwaBackend persistence', () => {
  it('parses dice expressions and rolls deterministically with a seed', () => {
    const expr = parseDiceExpr('2d6+3');
    expect(expr).toEqual({ count: 2, die: 'd6', modifier: 3 });

    const r1 = new SeededDiceRoller(999).rollExpr(expr);
    const r2 = new SeededDiceRoller(999).rollExpr(expr);
    expect(r1).toEqual(r2);
    expect(r1.total).toBeGreaterThanOrEqual(5);
    expect(r1.total).toBeLessThanOrEqual(15);
  });

  it('clamps out-of-band custom entity stats to SRD CR bands', () => {
    const clamped = clampEntityStats('cr1_4', {
      ac: 25,
      max_hp: 999,
      attack_bonus: 15,
      dpr: 100,
      save_dc: 22,
    });
    expect(clamped.was_clamped).toBe(true);
    expect(clamped.ac).toBe(14);
    expect(clamped.max_hp).toBe(49);
    expect(clamped.attack_bonus).toBe(4);
    expect(clamped.dpr).toBe(6);
    expect(clamped.save_dc).toBe(13);
  });

  it('supports rest, level-up (L1->L4 with subclass & ASI), and schema-v1 bundle round-trip', async () => {
    const db = new PwaDatabase(true);
    const backend = new WebPwaBackend(db);

    const state = await backend.createCampaign(sampleCreateRequest());
    expect(state.party[0].max_hp).toBe(11); // d10 + CON(+1)

    // Level up L1 -> L2 -> L3 (subclass) -> L4 (ASI +2 CON retroactive HP)
    const lv2 = await backend.levelUpCharacter({
      campaign_id: state.campaign_id,
      character_id: 'pc_1',
      spec: { hp_mode: 'fixed_average', subclass: null, asi: null, milestone_override: true },
    });
    expect(lv2.report.new_level).toBe(2);
    expect(lv2.campaign_state.party[0].max_hp).toBe(11 + 6 + 1); // 18

    const lv3 = await backend.levelUpCharacter({
      campaign_id: state.campaign_id,
      character_id: 'pc_1',
      spec: { hp_mode: 'fixed_average', subclass: 'champion', asi: null, milestone_override: true },
    });
    expect(lv3.campaign_state.party[0].subclass).toBe('champion');

    const lv4 = await backend.levelUpCharacter({
      campaign_id: state.campaign_id,
      character_id: 'pc_1',
      spec: {
        hp_mode: 'fixed_average',
        subclass: null,
        asi: { mode: 'single_plus_two', ability: 'constitution' },
        milestone_override: true,
      },
    });
    expect(lv4.campaign_state.party[0].abilities.constitution).toBe(15); // +2 mod (+1 over prior)
    // Fixed average 6 + new CON(+2) + 3 retroactive HP for levels 1-3 = 11 HP gained
    expect(lv4.report.hp_gained).toBe(11);

    // Export schema_version: 1 bundle and import as a clone
    const exported = await backend.exportCampaignBundle({
      campaign_id: state.campaign_id,
      write_to_exports_dir: false,
    });
    const parsedBundle = JSON.parse(exported.bundle_json) as { schema_version: number };
    expect(parsedBundle.schema_version).toBe(1);

    const imported = await backend.importCampaignBundle({
      bundle_json: exported.bundle_json,
      strategy: { mode: 'clone_with_new_id', new_campaign_id: 'camp_cloned' },
    });
    expect(imported.imported_campaign_id).toBe('camp_cloned');
    expect(imported.campaign_state.party[0].level).toBe(4);
    expect(imported.campaign_state.party[0].subclass).toBe('champion');

    // Ironman locks rewind
    await backend.createCampaign(
      sampleCreateRequest({ campaign_id: 'camp_ironman', difficulty: 'ironman' }),
    );
    await expect(backend.rewindLastTurn('camp_ironman')).rejects.toMatchObject({
      code: 'ironman_locked',
    });
  });
});
