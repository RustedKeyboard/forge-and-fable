import type {
  Ability,
  AbilityImprovement,
  CampaignRecord,
  CampaignState,
  ChallengeRating,
  CharacterSheet,
  ClampedEntityStats,
  Class,
  CodexEntry,
  Combatant,
  CombatState,
  Condition,
  CreateCharacterInput,
  CustomEntity,
  DiceExpr,
  Die,
  Difficulty,
  EncounterEvaluation,
  EncounterTier,
  GameEvent,
  LevelUpReport,
  LevelUpSpec,
  RestReport,
  RolledAbilitySet,
  RollMode,
  RollOutcome,
  RollingSummary,
  Skill,
  SpellSlots,
  Subclass,
  TieredMemoryView,
} from '../../types/ipc';
import {
  abilityModifier,
  getClassInfo,
  getSpeciesInfo,
  proficiencyBonus,
  SKILLS,
  XP_THRESHOLDS,
} from '../srd';
import type { CampaignBundleData } from './db';

export const MAX_CHARACTER_LEVEL = 5;
export const CAMPAIGN_BUNDLE_SCHEMA_VERSION = 1;

// ============================================================================
// Deterministic Seeded PRNG & 5e SRD Dice Roller
// ============================================================================

export class SeededDiceRoller {
  private state: number;

  constructor(seed: number) {
    // Mulberry32-friendly 32-bit mixing from arbitrary JS number seed
    let x = (Math.floor(seed) ^ 0x9e3779b9) >>> 0;
    x = Math.imul(x ^ (x >>> 16), 0x85ebca6b) >>> 0;
    x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35) >>> 0;
    this.state = (x ^ (x >>> 16)) >>> 0 || 0x12345678;
  }

  private nextU32(): number {
    this.state = (this.state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(this.state ^ (this.state >>> 15), 1 | this.state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return (t ^ (t >>> 14)) >>> 0;
  }

  rollDieSides(sides: number): number {
    const s = Math.max(2, Math.floor(sides));
    return (this.nextU32() % s) + 1;
  }

  rollDie(die: Die): number {
    return this.rollDieSides(dieSides(die));
  }

  rollD20(modifier: number, mode: RollMode = 'normal'): RollOutcome {
    const modStr = modifier === 0 ? '' : modifier > 0 ? `+${modifier}` : `${modifier}`;
    if (mode === 'normal') {
      const r = this.rollDieSides(20);
      return {
        expr: `1d20${modStr}`,
        rolls: [r],
        kept: [r],
        dropped: [],
        modifier,
        total: r + modifier,
        is_nat_20: r === 20,
        is_nat_1: r === 1,
      };
    }

    const r1 = this.rollDieSides(20);
    const r2 = this.rollDieSides(20);
    const keptVal = mode === 'advantage' ? Math.max(r1, r2) : Math.min(r1, r2);
    const droppedVal = mode === 'advantage' ? Math.min(r1, r2) : Math.max(r1, r2);
    const tag = mode === 'advantage' ? 'adv' : 'dis';
    return {
      expr: `2d20${tag}${modStr}`,
      rolls: [r1, r2],
      kept: [keptVal],
      dropped: [droppedVal],
      modifier,
      total: keptVal + modifier,
      is_nat_20: keptVal === 20,
      is_nat_1: keptVal === 1,
    };
  }

  rollExpr(expr: DiceExpr, mode: RollMode = 'normal'): RollOutcome {
    if (expr.count === 1 && expr.die === 'd20' && mode !== 'normal') {
      return this.rollD20(expr.modifier, mode);
    }
    const sides = dieSides(expr.die);
    const rolls: number[] = [];
    for (let i = 0; i < expr.count; i++) {
      rolls.push(this.rollDieSides(sides));
    }
    const sum = rolls.reduce((a, b) => a + b, 0);
    const modStr =
      expr.modifier === 0 ? '' : expr.modifier > 0 ? `+${expr.modifier}` : `${expr.modifier}`;
    const isSingleD20 = expr.count === 1 && expr.die === 'd20';
    return {
      expr: `${expr.count}${expr.die}${modStr}`,
      rolls,
      kept: [...rolls],
      dropped: [],
      modifier: expr.modifier,
      total: sum + expr.modifier,
      is_nat_20: isSingleD20 && rolls[0] === 20,
      is_nat_1: isSingleD20 && rolls[0] === 1,
    };
  }

  abilityCheck(
    modifier: number,
    dc: number,
    mode: RollMode = 'normal',
  ): {
    roll: RollOutcome;
    dc: number;
    success: boolean;
    critical_success: boolean;
    critical_failure: boolean;
  } {
    const roll = this.rollD20(modifier, mode);
    return {
      roll,
      dc,
      success: roll.total >= dc,
      critical_success: roll.is_nat_20,
      critical_failure: roll.is_nat_1,
    };
  }

  roll4d6DropLowestSet(): RolledAbilitySet {
    const scores: number[] = [];
    const breakdowns: [number, number, number, number][] = [];
    for (let i = 0; i < 6; i++) {
      const dice = [
        this.rollDieSides(6),
        this.rollDieSides(6),
        this.rollDieSides(6),
        this.rollDieSides(6),
      ].sort((a, b) => a - b) as [number, number, number, number];
      breakdowns.push(dice);
      scores.push(dice[1] + dice[2] + dice[3]);
    }
    return {
      scores: scores as RolledAbilitySet['scores'],
      breakdowns: breakdowns as RolledAbilitySet['breakdowns'],
    };
  }
}

export function dieSides(die: Die): number {
  switch (die) {
    case 'd4':
      return 4;
    case 'd6':
      return 6;
    case 'd8':
      return 8;
    case 'd10':
      return 10;
    case 'd12':
      return 12;
    case 'd20':
      return 20;
    case 'd100':
      return 100;
  }
}

export function hitDieFixedAverage(hitDie: number): number {
  return Math.floor(hitDie / 2) + 1;
}

export function parseDiceExpr(raw: string): DiceExpr {
  const cleaned = raw.trim().toLowerCase().replace(/\s+/g, '');
  const match = cleaned.match(/^(\d*)d(4|6|8|10|12|20|100)([+-]\d+)?$/);
  if (!match) {
    throw new Error(`Invalid dice expression '${raw}' (expected e.g. 1d20+4 or 2d6)`);
  }
  const count = match[1] ? Number.parseInt(match[1], 10) : 1;
  if (!Number.isFinite(count) || count < 1 || count > 20) {
    throw new Error(`Dice count must be between 1 and 20 (got ${count})`);
  }
  const die = `d${match[2]}` as Die;
  const modifier = match[3] ? Number.parseInt(match[3], 10) : 0;
  if (!Number.isFinite(modifier) || modifier < -50 || modifier > 50) {
    throw new Error(`Dice modifier out of range (got ${modifier})`);
  }
  return { count, die, modifier };
}

export function resolveRollMode(
  requested: RollMode,
  conditions: Condition[],
  isAttackRoll: boolean,
): RollMode {
  const hasDisadv =
    conditions.includes('poisoned') ||
    (isAttackRoll && conditions.includes('prone')) ||
    conditions.includes('stunned') ||
    conditions.includes('unconscious');

  if (!hasDisadv) return requested;
  if (requested === 'advantage') return 'normal';
  return 'disadvantage';
}

// ============================================================================
// Difficulty Scaling Profiles (1:1 with crates/rpg-core/src/difficulty.rs)
// ============================================================================

export interface DifficultyProfile {
  enemy_hp_mult: number;
  enemy_damage_mult: number;
  dc_offset: number;
  loot_mult: number;
  short_rest_heal_mult: number;
  allow_rewind: boolean;
  allow_regenerate: boolean;
  permadeath: boolean;
  death_save_dc: number;
  framing_note: string;
}

export function getDifficultyProfile(difficulty: Difficulty): DifficultyProfile {
  switch (difficulty) {
    case 'story':
      return {
        enemy_hp_mult: 0.75,
        enemy_damage_mult: 0.75,
        dc_offset: -2,
        loot_mult: 1.25,
        short_rest_heal_mult: 1.25,
        allow_rewind: true,
        allow_regenerate: true,
        permadeath: false,
        death_save_dc: 8,
        framing_note:
          'Forgiving heroic pacing; telegraph dangers clearly and favor dramatic momentum over attrition.',
      };
    case 'adventurer':
      return {
        enemy_hp_mult: 1.0,
        enemy_damage_mult: 1.0,
        dc_offset: 0,
        loot_mult: 1.0,
        short_rest_heal_mult: 1.0,
        allow_rewind: true,
        allow_regenerate: true,
        permadeath: false,
        death_save_dc: 10,
        framing_note:
          'Standard 5e SRD stakes; play monsters smart but fair and honor dice outcomes.',
      };
    case 'heroic':
      return {
        enemy_hp_mult: 1.25,
        enemy_damage_mult: 1.25,
        dc_offset: 1,
        loot_mult: 1.15,
        short_rest_heal_mult: 1.0,
        allow_rewind: true,
        allow_regenerate: true,
        permadeath: false,
        death_save_dc: 11,
        framing_note:
          'High-stakes tactical encounters; enemies exploit positioning and mistakes.',
      };
    case 'ironman':
      return {
        enemy_hp_mult: 1.25,
        enemy_damage_mult: 1.25,
        dc_offset: 1,
        loot_mult: 1.25,
        short_rest_heal_mult: 0.85,
        allow_rewind: false,
        allow_regenerate: false,
        permadeath: true,
        death_save_dc: 11,
        framing_note:
          'Unforgiving Ironman stakes with permanent consequences; never soften peril or hand-wave lethal threats.',
      };
  }
}

export function effectiveDc(difficulty: Difficulty, baseDc: number): number {
  const adjusted = baseDc + getDifficultyProfile(difficulty).dc_offset;
  return Math.max(1, Math.min(30, adjusted));
}

export function scaleEnemyHp(difficulty: Difficulty, baseHp: number): number {
  return Math.max(1, Math.round(baseHp * getDifficultyProfile(difficulty).enemy_hp_mult));
}

export function scaleEnemyDamage(difficulty: Difficulty, baseDamage: number): number {
  if (baseDamage <= 0) return 0;
  return Math.max(1, Math.round(baseDamage * getDifficultyProfile(difficulty).enemy_damage_mult));
}

// ============================================================================
// Character Sheet Math, Spell Slots, Rests & Level-Up
// ============================================================================

export function spellSlotsForClassLevel(cls: Class, level: number): SpellSlots {
  const info = getClassInfo(cls);
  let max: [number, number, number] = [0, 0, 0];
  if (info.spellcasting === 'full') {
    if (level === 1) max = [2, 0, 0];
    else if (level === 2) max = [3, 0, 0];
    else if (level === 3) max = [4, 2, 0];
    else if (level === 4) max = [4, 3, 0];
    else max = [4, 3, 2];
  } else if (info.spellcasting === 'half') {
    if (level === 1) max = [0, 0, 0];
    else if (level === 2) max = [2, 0, 0];
    else if (level <= 4) max = [3, 0, 0];
    else max = [4, 2, 0];
  } else if (info.spellcasting === 'pact') {
    if (level === 1) max = [1, 0, 0];
    else if (level === 2) max = [2, 0, 0];
    else if (level <= 4) max = [0, 2, 0];
    else max = [0, 0, 2];
  }
  return { max, current: [...max] as [number, number, number] };
}

export function computeArmorClass(sheet: CharacterSheet): number {
  const dexMod = abilityModifier(sheet.abilities.dexterity);
  const armor = sheet.equipped_armor_id
    ? sheet.inventory.find((i) => i.id === sheet.equipped_armor_id)
    : undefined;
  const shield = sheet.equipped_shield_id
    ? sheet.inventory.find((i) => i.id === sheet.equipped_shield_id)
    : undefined;

  let ac: number;
  if (armor && armor.kind.type === 'armor' && armor.kind.category !== 'shield') {
    if (armor.kind.category === 'light') {
      ac = armor.kind.base_ac + dexMod + armor.kind.magic_bonus;
    } else if (armor.kind.category === 'medium') {
      ac = armor.kind.base_ac + Math.min(2, dexMod) + armor.kind.magic_bonus;
    } else {
      ac = armor.kind.base_ac + armor.kind.magic_bonus;
    }
  } else if (sheet.class === 'barbarian') {
    ac = 10 + dexMod + abilityModifier(sheet.abilities.constitution);
  } else if (sheet.class === 'monk' && !shield) {
    ac = 10 + dexMod + abilityModifier(sheet.abilities.wisdom);
  } else {
    ac = 10 + dexMod;
  }

  if (shield && shield.kind.type === 'armor' && shield.kind.category === 'shield') {
    ac += shield.kind.base_ac + shield.kind.magic_bonus;
  }

  return ac;
}

export function skillModifier(sheet: CharacterSheet, skill: Skill): number {
  const info = SKILLS.find((s) => s.id === skill);
  const ability = info?.ability ?? 'dexterity';
  const base = abilityModifier(sheet.abilities[ability]);
  const prof = sheet.skill_proficiencies.includes(skill) ? proficiencyBonus(sheet.level) : 0;
  return base + prof;
}

export function savingThrowModifier(sheet: CharacterSheet, ability: Ability): number {
  const base = abilityModifier(sheet.abilities[ability]);
  const prof = sheet.save_proficiencies.includes(ability) ? proficiencyBonus(sheet.level) : 0;
  return base + prof;
}

export function initiativeModifier(sheet: CharacterSheet): number {
  return abilityModifier(sheet.abilities.dexterity);
}

export function buildCharacterSheet(input: CreateCharacterInput, idx: number): CharacterSheet {
  const cls = getClassInfo(input.class);
  const sp = getSpeciesInfo(input.species);
  const conMod = abilityModifier(input.abilities.constitution);
  const maxHp = Math.max(1, cls.hitDie + conMod);
  const spellSlots = spellSlotsForClassLevel(input.class, 1);

  return {
    id: input.id?.trim() || `pc_${idx + 1}`,
    name: input.name.trim(),
    species: input.species,
    class: input.class,
    subclass: null,
    background: input.background.trim() || 'Wanderer',
    level: 1,
    xp: 0,
    ability_method: input.ability_method,
    abilities: { ...input.abilities },
    skill_proficiencies: [...input.skill_proficiencies],
    save_proficiencies: [...cls.saves],
    max_hp: maxHp,
    current_hp: maxHp,
    temp_hp: 0,
    hit_dice_total: 1,
    hit_dice_remaining: 1,
    speed_ft: sp.speedFt,
    spell_slots: spellSlots,
    death_saves: { successes: 0, failures: 0 },
    conditions: [],
    gold: 15,
    equipped_weapon_id: input.equipped_weapon_id,
    equipped_armor_id: input.equipped_armor_id,
    equipped_shield_id: input.equipped_shield_id,
    inventory: input.starting_items.map((item) => structuredClone(item)),
  };
}

export function computeShortRest(
  sheet: CharacterSheet,
  hitDiceToSpend: number,
  difficulty: Difficulty,
  roller: SeededDiceRoller,
): RestReport {
  if (hitDiceToSpend > sheet.hit_dice_remaining) {
    throw {
      code: 'invalid_input',
      message: `Requested ${hitDiceToSpend} hit dice, but only ${sheet.hit_dice_remaining} available.`,
    };
  }
  const cls = getClassInfo(sheet.class);
  const conMod = abilityModifier(sheet.abilities.constitution);
  const healMult = getDifficultyProfile(difficulty).short_rest_heal_mult;
  let totalHeal = 0;
  for (let i = 0; i < hitDiceToSpend; i++) {
    const rolled = roller.rollDieSides(cls.hitDie);
    const base = Math.max(1, rolled + conMod);
    totalHeal += Math.max(1, Math.round(base * healMult));
  }
  const hpRestored = Math.min(sheet.max_hp - sheet.current_hp, totalHeal);
  const spellSlotsRestored = cls.spellcasting === 'pact';

  return {
    kind: { kind: 'short_rest', hit_dice_to_spend: hitDiceToSpend },
    hp_restored: hpRestored,
    hit_dice_spent: hitDiceToSpend,
    hit_dice_recovered: 0,
    spell_slots_restored: spellSlotsRestored,
    conditions_cleared: [],
  };
}

export function computeLongRest(sheet: CharacterSheet): RestReport {
  const hpRestored = Math.max(0, sheet.max_hp - sheet.current_hp);
  const recoverCap = Math.max(1, Math.floor(sheet.hit_dice_total / 2));
  const hitDiceRecovered = Math.min(sheet.hit_dice_total, sheet.hit_dice_remaining + recoverCap) - sheet.hit_dice_remaining;
  const spellSlotsRestored = sheet.spell_slots.max.some((n) => n > 0);
  const clearable: Condition[] = ['prone', 'poisoned', 'stunned', 'unconscious'];
  const conditionsCleared = sheet.conditions.filter((c) => clearable.includes(c));

  return {
    kind: { kind: 'long_rest' },
    hp_restored: hpRestored,
    hit_dice_spent: 0,
    hit_dice_recovered: hitDiceRecovered,
    spell_slots_restored: spellSlotsRestored,
    conditions_cleared: conditionsCleared,
  };
}

export function computeLevelUp(
  sheet: CharacterSheet,
  spec: LevelUpSpec,
  roller: SeededDiceRoller,
): LevelUpReport {
  if (sheet.level >= MAX_CHARACTER_LEVEL) {
    throw { code: 'invalid_input', message: `Character is already at max level (${MAX_CHARACTER_LEVEL}).` };
  }
  const nextLevel = sheet.level + 1;
  const requiredXp = XP_THRESHOLDS[nextLevel] ?? 999999;
  if (!spec.milestone_override && sheet.xp < requiredXp) {
    throw {
      code: 'invalid_input',
      message: `Insufficient XP for level ${nextLevel} (${sheet.xp}/${requiredXp}).`,
    };
  }

  const cls = getClassInfo(sheet.class);
  let subclassSelected: Subclass | null = null;
  if (nextLevel === 3) {
    const sub = spec.subclass ?? cls.subclass.id;
    if (sub !== cls.subclass.id) {
      throw { code: 'invalid_input', message: `Subclass '${sub}' is not valid for ${cls.label}.` };
    }
    subclassSelected = sub;
  }

  let asiApplied: AbilityImprovement | null = null;
  let retroactiveConHp = 0;
  const updatedAbilities = { ...sheet.abilities };
  if (nextLevel === 4) {
    if (!spec.asi) {
      throw { code: 'invalid_input', message: 'Level 4 requires an Ability Score Improvement.' };
    }
    const oldConMod = abilityModifier(sheet.abilities.constitution);
    if (spec.asi.mode === 'single_plus_two') {
      const cur = updatedAbilities[spec.asi.ability];
      if (cur > 18) {
        throw { code: 'invalid_input', message: `${spec.asi.ability} (${cur}) cannot exceed 20 with +2.` };
      }
      updatedAbilities[spec.asi.ability] = cur + 2;
    } else {
      if (spec.asi.first === spec.asi.second) {
        throw { code: 'invalid_input', message: 'Split +1/+1 requires two distinct abilities.' };
      }
      if (updatedAbilities[spec.asi.first] >= 20 || updatedAbilities[spec.asi.second] >= 20) {
        throw { code: 'invalid_input', message: 'Ability score cannot exceed 20.' };
      }
      updatedAbilities[spec.asi.first] += 1;
      updatedAbilities[spec.asi.second] += 1;
    }
    const newConMod = abilityModifier(updatedAbilities.constitution);
    if (newConMod > oldConMod) {
      retroactiveConHp = (newConMod - oldConMod) * sheet.level;
    }
    asiApplied = spec.asi;
  }

  const dieGain =
    spec.hp_mode === 'fixed_average'
      ? hitDieFixedAverage(cls.hitDie)
      : roller.rollDieSides(cls.hitDie);
  const conMod = abilityModifier(updatedAbilities.constitution);
  const hpGained = Math.max(1, dieGain + conMod) + retroactiveConHp;

  return {
    old_level: sheet.level,
    new_level: nextLevel,
    hp_gained: hpGained,
    new_max_hp: sheet.max_hp + hpGained,
    new_proficiency_bonus: proficiencyBonus(nextLevel),
    subclass_selected: subclassSelected,
    asi_applied: asiApplied,
  };
}

// ============================================================================
// Combatant Helpers & Deterministic Append-Only Event Replay
// ============================================================================

export function makeCombatantFromCharacter(pc: CharacterSheet, initiative: number): Combatant {
  return {
    id: pc.id,
    name: pc.name,
    kind: 'player',
    initiative,
    dex_score: pc.abilities.dexterity,
    max_hp: pc.max_hp,
    current_hp: pc.current_hp,
    temp_hp: pc.temp_hp,
    ac: computeArmorClass(pc),
    speed_ft: pc.speed_ft,
    conditions: [...pc.conditions],
    economy: {
      action_available: true,
      bonus_action_available: true,
      reaction_available: true,
      movement_remaining_ft: pc.speed_ft,
    },
    death_saves: { ...pc.death_saves },
    is_dead: pc.death_saves.failures >= 3,
    cr: null,
  };
}

export function makeEnemyCombatant(
  id: string,
  name: string,
  initiative: number,
  dexScore: number,
  maxHp: number,
  ac: number,
  speedFt: number,
  cr: ChallengeRating | null,
): Combatant {
  return {
    id,
    name,
    kind: 'enemy',
    initiative,
    dex_score: dexScore,
    max_hp: maxHp,
    current_hp: maxHp,
    temp_hp: 0,
    ac,
    speed_ft: speedFt,
    conditions: [],
    economy: {
      action_available: true,
      bonus_action_available: true,
      reaction_available: true,
      movement_remaining_ft: speedFt,
    },
    death_saves: { successes: 0, failures: 0 },
    is_dead: false,
    cr,
  };
}

export function activeTimeline(events: GameEvent[]): GameEvent[] {
  if (events.length === 0) {
    throw new Error('Event stream cannot be empty');
  }
  const active: GameEvent[] = [];
  let prevSeq: number | null = null;
  for (const ev of events) {
    if (prevSeq !== null && ev.seq <= prevSeq) {
      throw new Error(`Non-monotonic event seq: ${ev.seq} after ${prevSeq}`);
    }
    prevSeq = ev.seq;
    if (ev.payload.type === 'turn_rewound') {
      const targetSeq = ev.payload.restored_to_seq;
      if (!active.some((e) => e.seq === targetSeq)) {
        throw new Error(`TurnRewound target seq ${targetSeq} does not exist in active timeline`);
      }
      const kept = active.filter((e) => e.seq <= targetSeq);
      active.length = 0;
      active.push(...kept);
    } else {
      active.push(ev);
    }
  }
  if (active.length === 0) {
    throw new Error('Active timeline cannot be empty');
  }
  return active;
}

function applyCombatDamage(
  combat: CombatState,
  targetId: string,
  amount: number,
): { instantDeath: boolean; combatant: Combatant } {
  const c = combat.combatants.find((x) => x.id === targetId);
  if (!c) throw new Error(`Combatant '${targetId}' not found`);
  const absorbed = Math.min(amount, c.temp_hp);
  c.temp_hp -= absorbed;
  const rem = amount - absorbed;
  const overflow = Math.max(0, rem - c.current_hp);
  c.current_hp = Math.max(0, c.current_hp - rem);
  let instantDeath = false;
  if (c.current_hp === 0 && rem > 0) {
    if (c.kind === 'enemy') {
      c.is_dead = true;
    } else {
      if (!c.conditions.includes('unconscious')) c.conditions.push('unconscious');
      c.conditions = c.conditions.filter((cond) => cond !== 'concentrating');
      if (overflow >= c.max_hp) {
        c.death_saves.failures = 3;
        c.is_dead = true;
        instantDeath = true;
      }
    }
  }
  return { instantDeath, combatant: c };
}

function applyCombatHealing(combat: CombatState, targetId: string, amount: number): Combatant {
  const c = combat.combatants.find((x) => x.id === targetId);
  if (!c) throw new Error(`Combatant '${targetId}' not found`);
  if (!c.is_dead) {
    const before = c.current_hp;
    c.current_hp = Math.min(c.max_hp, c.current_hp + amount);
    if (before === 0 && c.current_hp > 0) {
      c.conditions = c.conditions.filter((cond) => cond !== 'unconscious');
      c.death_saves = { successes: 0, failures: 0 };
    }
  }
  return c;
}

export function applyEvent(state: CampaignState, ev: GameEvent): void {
  state.turn_index = Math.max(state.turn_index, ev.turn_index);
  state.last_active_seq = ev.seq;
  const p = ev.payload;

  switch (p.type) {
    case 'campaign_created':
      throw new Error('Duplicate campaign_created event in timeline');

    case 'turn_narrative':
      state.current_scene = structuredClone(p.scene);
      state.last_audio_cue = p.audio_cue;
      state.last_quick_actions = [...p.quick_actions];
      break;

    case 'dice_rolled':
      break;

    case 'combat_started': {
      const sorted = p.combatants
        .map((c) => structuredClone(c))
        .sort((a, b) => b.initiative - a.initiative || b.dex_score - a.dex_score || a.id.localeCompare(b.id));
      state.mode = {
        mode: 'combat',
        round: 1,
        turn_index: 0,
        combatants: sorted,
      };
      break;
    }

    case 'combat_turn_advanced': {
      if (state.mode.mode !== 'combat') throw new Error('Not in combat');
      const len = state.mode.combatants.length;
      if (len > 0) {
        const nextIdx = (state.mode.turn_index + 1) % len;
        if (nextIdx === 0) state.mode.round += 1;
        state.mode.turn_index = nextIdx;
        const active = state.mode.combatants[nextIdx];
        if (active) {
          active.economy = {
            action_available: true,
            bonus_action_available: true,
            reaction_available: true,
            movement_remaining_ft: active.speed_ft,
          };
        }
      }
      break;
    }

    case 'damage_applied': {
      const permadeath = getDifficultyProfile(state.difficulty).permadeath;
      if (state.mode.mode === 'combat') {
        const { instantDeath, combatant } = applyCombatDamage(state.mode, p.target_id, p.amount);
        if (combatant.kind === 'player') {
          const sheet = state.party.find((pc) => pc.id === p.target_id);
          if (sheet) {
            sheet.current_hp = combatant.current_hp;
            sheet.temp_hp = combatant.temp_hp;
            sheet.conditions = [...combatant.conditions];
            sheet.death_saves = { ...combatant.death_saves };
          }
          if ((instantDeath || combatant.is_dead) && permadeath) {
            state.permadeath_triggered = true;
          }
        }
      } else {
        const sheet = state.party.find((pc) => pc.id === p.target_id);
        if (!sheet) throw new Error(`Combatant '${p.target_id}' not found`);
        const absorbed = Math.min(p.amount, sheet.temp_hp);
        sheet.temp_hp -= absorbed;
        const rem = p.amount - absorbed;
        const overflow = Math.max(0, rem - sheet.current_hp);
        sheet.current_hp = Math.max(0, sheet.current_hp - rem);
        if (sheet.current_hp === 0 && rem > 0) {
          if (!sheet.conditions.includes('unconscious')) sheet.conditions.push('unconscious');
          sheet.conditions = sheet.conditions.filter((c) => c !== 'concentrating');
          if (overflow >= sheet.max_hp && permadeath) {
            sheet.death_saves.failures = 3;
            state.permadeath_triggered = true;
          }
        }
      }
      break;
    }

    case 'healing_applied': {
      if (state.mode.mode === 'combat') {
        const combatant = applyCombatHealing(state.mode, p.target_id, p.amount);
        if (combatant.kind === 'player') {
          const sheet = state.party.find((pc) => pc.id === p.target_id);
          if (sheet) {
            sheet.current_hp = combatant.current_hp;
            sheet.conditions = [...combatant.conditions];
            sheet.death_saves = { ...combatant.death_saves };
          }
        }
      } else {
        const sheet = state.party.find((pc) => pc.id === p.target_id);
        if (!sheet) throw new Error(`Combatant '${p.target_id}' not found`);
        if (sheet.death_saves.failures < 3) {
          const before = sheet.current_hp;
          sheet.current_hp = Math.min(sheet.max_hp, sheet.current_hp + p.amount);
          if (before === 0 && sheet.current_hp > 0) {
            sheet.conditions = sheet.conditions.filter((c) => c !== 'unconscious');
            sheet.death_saves = { successes: 0, failures: 0 };
          }
        }
      }
      break;
    }

    case 'condition_changed': {
      if (state.mode.mode === 'combat') {
        const target = state.mode.combatants.find((c) => c.id === p.target_id);
        if (!target) throw new Error(`Combatant '${p.target_id}' not found`);
        if (p.added) {
          if (!target.conditions.includes(p.condition)) target.conditions.push(p.condition);
        } else {
          target.conditions = target.conditions.filter((c) => c !== p.condition);
        }
        if (target.kind === 'player') {
          const sheet = state.party.find((pc) => pc.id === p.target_id);
          if (sheet) sheet.conditions = [...target.conditions];
        }
      } else {
        const sheet = state.party.find((pc) => pc.id === p.target_id);
        if (!sheet) throw new Error(`Combatant '${p.target_id}' not found`);
        if (p.added) {
          if (!sheet.conditions.includes(p.condition)) sheet.conditions.push(p.condition);
        } else {
          sheet.conditions = sheet.conditions.filter((c) => c !== p.condition);
        }
      }
      break;
    }

    case 'combat_ended': {
      if (state.mode.mode !== 'combat') throw new Error('Not in combat');
      const permadeath = getDifficultyProfile(state.difficulty).permadeath;
      for (const c of state.mode.combatants) {
        if (c.kind === 'player') {
          const sheet = state.party.find((pc) => pc.id === c.id);
          if (sheet) {
            sheet.current_hp = c.current_hp;
            sheet.temp_hp = c.temp_hp;
            sheet.conditions = [...c.conditions];
            sheet.death_saves = { ...c.death_saves };
          }
          if (c.is_dead && permadeath) {
            state.permadeath_triggered = true;
          }
        }
      }
      state.mode = { mode: 'exploration' };
      break;
    }

    case 'item_transferred': {
      const sheet = state.party.find((pc) => pc.id === p.character_id);
      if (!sheet) throw new Error(`Character '${p.character_id}' not found`);
      if (p.added) {
        sheet.inventory.push(structuredClone(p.item));
      } else {
        sheet.inventory = sheet.inventory.filter((i) => i.id !== p.item.id);
        if (sheet.equipped_weapon_id === p.item.id) sheet.equipped_weapon_id = null;
        if (sheet.equipped_armor_id === p.item.id) sheet.equipped_armor_id = null;
        if (sheet.equipped_shield_id === p.item.id) sheet.equipped_shield_id = null;
      }
      break;
    }

    case 'gold_changed': {
      const sheet = state.party.find((pc) => pc.id === p.character_id);
      if (!sheet) throw new Error(`Character '${p.character_id}' not found`);
      sheet.gold = Math.max(0, sheet.gold + p.delta);
      break;
    }

    case 'xp_awarded': {
      const sheet = state.party.find((pc) => pc.id === p.character_id);
      if (!sheet) throw new Error(`Character '${p.character_id}' not found`);
      sheet.xp += p.amount;
      break;
    }

    case 'rest_taken': {
      const sheet = state.party.find((pc) => pc.id === p.character_id);
      if (!sheet) throw new Error(`Character '${p.character_id}' not found`);
      sheet.current_hp = Math.min(sheet.max_hp, sheet.current_hp + p.hp_restored);
      sheet.hit_dice_remaining = Math.min(
        sheet.hit_dice_total,
        Math.max(0, sheet.hit_dice_remaining - p.hit_dice_spent) + p.hit_dice_recovered,
      );
      if (p.spell_slots_restored) {
        sheet.spell_slots.current = [...sheet.spell_slots.max] as [number, number, number];
      }
      if (p.kind.kind === 'long_rest') {
        sheet.temp_hp = 0;
        sheet.death_saves = { successes: 0, failures: 0 };
      }
      if (p.conditions_cleared.length > 0) {
        sheet.conditions = sheet.conditions.filter((c) => !p.conditions_cleared.includes(c));
      }
      break;
    }

    case 'character_leveled_up': {
      const sheet = state.party.find((pc) => pc.id === p.character_id);
      if (!sheet) throw new Error(`Character '${p.character_id}' not found`);
      sheet.level = p.new_level;
      if (p.subclass) sheet.subclass = p.subclass;
      if (p.asi) {
        if (p.asi.mode === 'single_plus_two') {
          sheet.abilities[p.asi.ability] = Math.min(20, sheet.abilities[p.asi.ability] + 2);
        } else {
          sheet.abilities[p.asi.first] = Math.min(20, sheet.abilities[p.asi.first] + 1);
          sheet.abilities[p.asi.second] = Math.min(20, sheet.abilities[p.asi.second] + 1);
        }
      }
      sheet.max_hp += p.hp_gained;
      sheet.current_hp = Math.min(sheet.max_hp, sheet.current_hp + p.hp_gained);
      sheet.hit_dice_total = p.new_level;
      sheet.hit_dice_remaining = Math.min(sheet.hit_dice_total, sheet.hit_dice_remaining + 1);
      sheet.spell_slots = spellSlotsForClassLevel(sheet.class, p.new_level);
      break;
    }

    case 'world_flag_set':
      state.world_flags[p.key] = p.value;
      break;

    case 'quest_updated':
      if (p.completed) {
        state.active_quests = state.active_quests.filter((q) => q !== p.quest);
        if (!state.completed_quests.includes(p.quest)) {
          state.completed_quests.push(p.quest);
        }
      } else if (!state.active_quests.includes(p.quest) && !state.completed_quests.includes(p.quest)) {
        state.active_quests.push(p.quest);
      }
      break;

    case 'party_member_joined':
      if (state.party.some((pc) => pc.id === p.character.id)) {
        throw new Error(`Duplicate party member id '${p.character.id}'`);
      }
      state.party.push(structuredClone(p.character));
      break;

    case 'turn_rewound':
      break;
  }
}

export function replayCampaignEvents(events: GameEvent[]): CampaignState {
  const timeline = activeTimeline(events);
  const first = timeline[0];
  if (first.payload.type !== 'campaign_created') {
    throw new Error(`First event must be campaign_created, found ${first.payload.type}`);
  }
  if (first.payload.initial_party.length === 0) {
    throw new Error('Party cannot be empty');
  }

  const state: CampaignState = {
    campaign_id: first.campaign_id,
    title: first.payload.title,
    difficulty: first.payload.difficulty,
    persona: structuredClone(first.payload.persona),
    rng_seed: first.payload.rng_seed,
    turn_index: first.turn_index,
    last_active_seq: first.seq,
    party: first.payload.initial_party.map((pc) => structuredClone(pc)),
    mode: { mode: 'exploration' },
    current_scene: structuredClone(first.payload.initial_scene),
    last_audio_cue: 'none',
    last_quick_actions: [
      'Survey the area and look for leads',
      'Check your gear and speak with locals',
      'Press onward into the unknown',
    ],
    active_quests: [],
    completed_quests: [],
    world_flags: {},
    permadeath_triggered: false,
  };

  for (let i = 1; i < timeline.length; i++) {
    applyEvent(state, timeline[i]);
  }
  return state;
}

// ============================================================================
// Tiered Memory, Token Estimation & Chronicle Chunking
// ============================================================================

export function estimateTokens(text: string): number {
  const len = text.trim().length;
  if (len === 0) return 0;
  return Math.max(1, Math.ceil(len / 4));
}

export function buildTieredMemoryView(
  events: GameEvent[],
  warmSummaries: RollingSummary[],
  codex: CodexEntry[],
  hotWindowTurns: number,
): TieredMemoryView {
  const active = activeTimeline(events);
  const maxTurn = active[active.length - 1]?.turn_index ?? 0;
  const minHotTurn = Math.max(0, maxTurn - Math.max(1, hotWindowTurns) + 1);
  const hotRaw = active.filter((ev) => ev.turn_index >= minHotTurn);

  const hotEvents = hotRaw.map((ev) => ({
    seq: ev.seq,
    turn_index: ev.turn_index,
    event_type: ev.event_type,
    summary: summarizeEvent(ev),
    narrative_text: ev.narrative_text,
  }));

  let estTokens = 0;
  for (const h of hotEvents) {
    estTokens += estimateTokens(h.narrative_text ?? h.summary);
  }
  for (const s of warmSummaries) {
    estTokens += s.token_estimate || estimateTokens(s.summary_text);
  }
  for (const c of codex) {
    estTokens += estimateTokens(`${c.name}: ${c.summary}`);
  }

  return {
    hot_window_turns: hotWindowTurns,
    hot_events: hotEvents,
    warm_summaries: structuredClone(warmSummaries),
    cold_codex: structuredClone(codex),
    estimated_tokens: estTokens,
  };
}

export function summarizeEvent(ev: GameEvent): string {
  const p = ev.payload;
  switch (p.type) {
    case 'campaign_created':
      return `Campaign '${p.title}' created (${p.difficulty}).`;
    case 'turn_narrative':
      return `Player: ${p.player_intent}`;
    case 'dice_rolled':
      return `${p.label}: rolled ${p.outcome.total} (${p.outcome.expr})`;
    case 'combat_started':
      return `Combat started (${p.combatants.length} combatants).`;
    case 'combat_turn_advanced':
      return 'Advanced combat turn.';
    case 'damage_applied':
      return `${p.target_id} took ${p.amount} damage.`;
    case 'healing_applied':
      return `${p.target_id} healed ${p.amount} HP.`;
    case 'condition_changed':
      return `${p.added ? 'Added' : 'Removed'} condition ${p.condition} on ${p.target_id}.`;
    case 'combat_ended':
      return 'Combat ended.';
    case 'gold_changed':
      return `${p.character_id} gold ${p.delta >= 0 ? `+${p.delta}` : p.delta} gp.`;
    case 'xp_awarded':
      return `${p.character_id} gained ${p.amount} XP.`;
    case 'rest_taken':
      return `${p.character_id} took ${p.kind.kind} (+${p.hp_restored} HP).`;
    case 'character_leveled_up':
      return `${p.character_id} reached level ${p.new_level} (+${p.hp_gained} HP).`;
    case 'quest_updated':
      return `Quest '${p.quest}' ${p.completed ? 'completed' : 'updated'}.`;
    case 'world_flag_set':
      return `World flag '${p.key}' set.`;
    default:
      return ev.event_type;
  }
}

export interface ChronicleChunk {
  chunk_index: number;
  from_turn: number;
  to_turn: number;
  text: string;
  token_estimate: number;
}

export function chunkEventsForChronicle(
  events: GameEvent[],
  chunkTokenBudget = 1800,
): ChronicleChunk[] {
  const active = activeTimeline(events);
  const lines = active.map((ev) => {
    const body =
      ev.payload.type === 'turn_narrative'
        ? `[Turn ${ev.turn_index}] Player: ${ev.payload.player_intent}\nDM: ${ev.payload.narrative}`
        : `[Turn ${ev.turn_index}] ${summarizeEvent(ev)}`;
    return { turn: ev.turn_index, text: body, tokens: estimateTokens(body) };
  });

  const chunks: ChronicleChunk[] = [];
  let buf: string[] = [];
  let bufTokens = 0;
  let fromTurn = lines[0]?.turn ?? 0;
  let toTurn = fromTurn;

  for (const line of lines) {
    if (buf.length > 0 && bufTokens + line.tokens > chunkTokenBudget) {
      chunks.push({
        chunk_index: chunks.length,
        from_turn: fromTurn,
        to_turn: toTurn,
        text: buf.join('\n'),
        token_estimate: bufTokens,
      });
      buf = [];
      bufTokens = 0;
      fromTurn = line.turn;
    }
    buf.push(line.text);
    bufTokens += line.tokens;
    toTurn = line.turn;
  }

  if (buf.length > 0) {
    chunks.push({
      chunk_index: chunks.length,
      from_turn: fromTurn,
      to_turn: toTurn,
      text: buf.join('\n'),
      token_estimate: bufTokens,
    });
  }

  return chunks;
}

// ============================================================================
// SRD CR Stat Band Clamping & Encounter Budget (1:1 with cr_budget.rs)
// ============================================================================

export interface CrStatBand {
  ac_min: number;
  ac_max: number;
  hp_min: number;
  hp_max: number;
  attack_bonus_min: number;
  attack_bonus_max: number;
  dpr_min: number;
  dpr_max: number;
  save_dc_min: number;
  save_dc_max: number;
}

const CR_XP: Record<ChallengeRating, number> = {
  cr0: 10,
  cr1_8: 25,
  cr1_4: 50,
  cr1_2: 100,
  cr1: 200,
  cr2: 450,
  cr3: 700,
  cr4: 1100,
  cr5: 1800,
  cr6: 2300,
  cr7: 2900,
  cr8: 3900,
  cr9: 5000,
  cr10: 5900,
};

const CR_ORDER: ChallengeRating[] = [
  'cr0',
  'cr1_8',
  'cr1_4',
  'cr1_2',
  'cr1',
  'cr2',
  'cr3',
  'cr4',
  'cr5',
  'cr6',
  'cr7',
  'cr8',
  'cr9',
  'cr10',
];

export function compareCr(a: ChallengeRating, b: ChallengeRating): number {
  return CR_ORDER.indexOf(a) - CR_ORDER.indexOf(b);
}

export function getCrStatBand(cr: ChallengeRating): CrStatBand {
  const table: Record<ChallengeRating, CrStatBand> = {
    cr0: { ac_min: 10, ac_max: 13, hp_min: 1, hp_max: 6, attack_bonus_min: 0, attack_bonus_max: 3, dpr_min: 0, dpr_max: 2, save_dc_min: 10, save_dc_max: 13 },
    cr1_8: { ac_min: 11, ac_max: 13, hp_min: 7, hp_max: 35, attack_bonus_min: 2, attack_bonus_max: 4, dpr_min: 2, dpr_max: 4, save_dc_min: 10, save_dc_max: 13 },
    cr1_4: { ac_min: 11, ac_max: 14, hp_min: 15, hp_max: 49, attack_bonus_min: 2, attack_bonus_max: 4, dpr_min: 4, dpr_max: 6, save_dc_min: 11, save_dc_max: 13 },
    cr1_2: { ac_min: 12, ac_max: 14, hp_min: 25, hp_max: 70, attack_bonus_min: 3, attack_bonus_max: 5, dpr_min: 6, dpr_max: 9, save_dc_min: 11, save_dc_max: 13 },
    cr1: { ac_min: 12, ac_max: 15, hp_min: 35, hp_max: 85, attack_bonus_min: 3, attack_bonus_max: 5, dpr_min: 9, dpr_max: 14, save_dc_min: 12, save_dc_max: 13 },
    cr2: { ac_min: 12, ac_max: 15, hp_min: 55, hp_max: 100, attack_bonus_min: 3, attack_bonus_max: 5, dpr_min: 15, dpr_max: 20, save_dc_min: 12, save_dc_max: 14 },
    cr3: { ac_min: 13, ac_max: 16, hp_min: 70, hp_max: 115, attack_bonus_min: 4, attack_bonus_max: 6, dpr_min: 21, dpr_max: 26, save_dc_min: 12, save_dc_max: 14 },
    cr4: { ac_min: 13, ac_max: 16, hp_min: 85, hp_max: 130, attack_bonus_min: 4, attack_bonus_max: 6, dpr_min: 27, dpr_max: 32, save_dc_min: 13, save_dc_max: 15 },
    cr5: { ac_min: 14, ac_max: 17, hp_min: 100, hp_max: 145, attack_bonus_min: 5, attack_bonus_max: 7, dpr_min: 33, dpr_max: 38, save_dc_min: 13, save_dc_max: 15 },
    cr6: { ac_min: 14, ac_max: 17, hp_min: 115, hp_max: 160, attack_bonus_min: 5, attack_bonus_max: 7, dpr_min: 39, dpr_max: 44, save_dc_min: 14, save_dc_max: 16 },
    cr7: { ac_min: 15, ac_max: 17, hp_min: 130, hp_max: 175, attack_bonus_min: 6, attack_bonus_max: 8, dpr_min: 45, dpr_max: 50, save_dc_min: 14, save_dc_max: 16 },
    cr8: { ac_min: 15, ac_max: 18, hp_min: 145, hp_max: 190, attack_bonus_min: 6, attack_bonus_max: 8, dpr_min: 51, dpr_max: 56, save_dc_min: 15, save_dc_max: 17 },
    cr9: { ac_min: 15, ac_max: 18, hp_min: 160, hp_max: 205, attack_bonus_min: 6, attack_bonus_max: 8, dpr_min: 57, dpr_max: 62, save_dc_min: 15, save_dc_max: 17 },
    cr10: { ac_min: 16, ac_max: 19, hp_min: 175, hp_max: 220, attack_bonus_min: 7, attack_bonus_max: 9, dpr_min: 63, dpr_max: 68, save_dc_min: 16, save_dc_max: 18 },
  };
  return table[cr] ?? table.cr1_4;
}

export function clampEntityStats(
  cr: ChallengeRating,
  proposed: { ac: number; max_hp: number; attack_bonus: number; dpr: number; save_dc: number },
): ClampedEntityStats {
  const band = getCrStatBand(cr);
  const clampedFields: string[] = [];

  const clampNum = (name: string, val: number, min: number, max: number): number => {
    const rounded = Math.round(val);
    const out = Math.max(min, Math.min(max, rounded));
    if (out !== rounded) clampedFields.push(name);
    return out;
  };

  return {
    ac: clampNum('ac', proposed.ac, band.ac_min, band.ac_max),
    max_hp: clampNum('max_hp', proposed.max_hp, band.hp_min, band.hp_max),
    attack_bonus: clampNum('attack_bonus', proposed.attack_bonus, band.attack_bonus_min, band.attack_bonus_max),
    dpr: clampNum('dpr', proposed.dpr, band.dpr_min, band.dpr_max),
    save_dc: clampNum('save_dc', proposed.save_dc, band.save_dc_min, band.save_dc_max),
    was_clamped: clampedFields.length > 0,
    clamped_fields: clampedFields,
  };
}

export function evaluateEncounterBudget(
  partyLevels: number[],
  difficulty: Difficulty,
  enemyCrs: ChallengeRating[],
): EncounterEvaluation {
  const levelThresholds: Record<number, [number, number, number, number]> = {
    1: [25, 50, 75, 100],
    2: [50, 100, 150, 200],
    3: [75, 150, 225, 400],
    4: [125, 250, 375, 500],
    5: [250, 500, 750, 1100],
  };
  let easy = 0;
  let medium = 0;
  let hard = 0;
  let deadly = 0;
  for (const lvl of partyLevels) {
    const [e, m, h, d] = levelThresholds[Math.max(1, Math.min(5, lvl))] ?? levelThresholds[1];
    easy += e;
    medium += m;
    hard += h;
    deadly += d;
  }
  const scale =
    difficulty === 'story' ? 0.85 : difficulty === 'adventurer' ? 1.0 : 1.15;
  easy = Math.round(easy * scale);
  medium = Math.round(medium * scale);
  hard = Math.round(hard * scale);
  deadly = Math.round(deadly * scale);

  const rawXp = enemyCrs.reduce((sum, cr) => sum + (CR_XP[cr] ?? 50), 0);
  const tiers = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0];
  let idx =
    enemyCrs.length <= 1
      ? 1
      : enemyCrs.length === 2
        ? 2
        : enemyCrs.length <= 6
          ? 3
          : enemyCrs.length <= 10
            ? 4
            : enemyCrs.length <= 14
              ? 5
              : 6;
  if (partyLevels.length < 3) idx = Math.min(tiers.length - 1, idx + 1);
  else if (partyLevels.length >= 6) idx = Math.max(0, idx - 1);
  const countMultiplier = tiers[idx];
  const adjustedXp = Math.round(rawXp * countMultiplier);
  const overBudgetCap = Math.round(deadly * 1.5);

  let tier: EncounterTier = 'over_budget';
  if (adjustedXp < easy) tier = 'trivial';
  else if (adjustedXp < medium) tier = 'easy';
  else if (adjustedXp < hard) tier = 'medium';
  else if (adjustedXp < deadly) tier = 'hard';
  else if (adjustedXp <= overBudgetCap) tier = 'deadly';

  return {
    raw_xp: rawXp,
    count_multiplier: countMultiplier,
    adjusted_xp: adjustedXp,
    tier,
    within_budget: tier !== 'over_budget',
  };
}

// ============================================================================
// Versioned Campaign Bundle Validation & Rekeying (1:1 with bundle.rs)
// ============================================================================

export function validateAndPrepareBundleImport(
  rawJson: string,
  strategy: { mode: 'fail_if_exists' } | { mode: 'clone_with_new_id'; new_campaign_id: string },
  campaignExists: (id: string) => boolean,
): { bundle: CampaignBundleData; targetCampaignId: string; state: CampaignState } {
  let parsed: CampaignBundleData;
  try {
    parsed = JSON.parse(rawJson) as CampaignBundleData;
  } catch (err) {
    throw { code: 'invalid_bundle', message: `Invalid JSON bundle: ${(err as Error).message}` };
  }

  if (parsed.schema_version !== CAMPAIGN_BUNDLE_SCHEMA_VERSION) {
    throw {
      code: 'unsupported_bundle_version',
      message: `Unsupported bundle schema_version ${String(parsed.schema_version)} (expected ${CAMPAIGN_BUNDLE_SCHEMA_VERSION}).`,
    };
  }
  if (!parsed.campaign?.id || !Array.isArray(parsed.events) || parsed.events.length === 0) {
    throw { code: 'invalid_bundle', message: 'Bundle is missing campaign metadata or events.' };
  }

  // Re-clamp custom entities against SRD CR bands
  const customEntities: CustomEntity[] = (parsed.custom_entities ?? []).map((ent) => {
    const clamped = clampEntityStats(ent.cr, ent);
    return {
      ...ent,
      ac: clamped.ac,
      max_hp: clamped.max_hp,
      attack_bonus: clamped.attack_bonus,
      dpr: clamped.dpr,
      save_dc: clamped.save_dc,
    };
  });

  const bundle: CampaignBundleData = {
    schema_version: CAMPAIGN_BUNDLE_SCHEMA_VERSION,
    exported_at_epoch_s: parsed.exported_at_epoch_s ?? Math.floor(Date.now() / 1000),
    campaign: structuredClone(parsed.campaign),
    events: structuredClone(parsed.events),
    rolling_summaries: structuredClone(parsed.rolling_summaries ?? []),
    codex_entries: structuredClone(parsed.codex_entries ?? []),
    custom_entities: customEntities,
    world_chronicles: structuredClone(parsed.world_chronicles ?? []),
    character_legacies: structuredClone(parsed.character_legacies ?? []),
  };

  // Validate deterministic event replay before touching storage
  const preState = replayCampaignEvents(bundle.events);
  bundle.campaign.current_turn = preState.turn_index;

  let targetCampaignId: string;
  if (strategy.mode === 'fail_if_exists') {
    if (campaignExists(bundle.campaign.id)) {
      throw {
        code: 'campaign_already_exists',
        message: `Campaign '${bundle.campaign.id}' already exists.`,
      };
    }
    targetCampaignId = bundle.campaign.id;
  } else {
    const newId = strategy.new_campaign_id.trim();
    if (!newId) {
      throw { code: 'invalid_input', message: 'New campaign ID cannot be empty.' };
    }
    if (campaignExists(newId)) {
      throw { code: 'campaign_already_exists', message: `Campaign '${newId}' already exists.` };
    }
    rekeyBundle(bundle, newId);
    targetCampaignId = newId;
  }

  const finalState = replayCampaignEvents(bundle.events);
  return { bundle, targetCampaignId, state: finalState };
}

function rekeyBundle(bundle: CampaignBundleData, newId: string): void {
  bundle.campaign.id = newId;
  for (const ev of bundle.events) ev.campaign_id = newId;
  for (const s of bundle.rolling_summaries) {
    s.id = `${newId}__${s.id}`;
    s.campaign_id = newId;
  }
  for (const c of bundle.codex_entries) {
    c.id = `${newId}__${c.id}`;
    c.campaign_id = newId;
  }
  for (const e of bundle.custom_entities) {
    e.id = `${newId}__${e.id}`;
    e.source_campaign_id = newId;
  }
  for (const ch of bundle.world_chronicles) {
    ch.id = `${newId}__${ch.id}`;
    ch.campaign_id = newId;
  }
  for (const leg of bundle.character_legacies) {
    leg.id = `${newId}__${leg.id}`;
    leg.source_campaign_id = newId;
  }
}

export function buildCampaignRecordFromState(
  state: CampaignState,
  createdAt: number,
  updatedAt: number,
): CampaignRecord {
  return {
    id: state.campaign_id,
    title: state.title,
    difficulty: state.difficulty,
    persona: structuredClone(state.persona),
    rng_seed: state.rng_seed,
    current_turn: state.turn_index,
    archived: false,
    created_at: createdAt,
    updated_at: updatedAt,
  };
}
