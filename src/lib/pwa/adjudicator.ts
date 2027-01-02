import type {
  Ability,
  AdjudicationSummary,
  CampaignState,
  ChallengeRating,
  CharacterSheet,
  CodexCategory,
  CodexEntry,
  CodexUpdateProposal,
  Condition,
  CustomEntity,
  DiceExpr,
  GameEvent,
  GameEventPayload,
  LlmToolCall,
  RollMode,
  Skill,
  TurnStatePayload,
} from '../../types/ipc';
import { abilityModifier, proficiencyBonus, SKILLS } from '../srd';
import {
  applyEvent,
  clampEntityStats,
  effectiveDc,
  initiativeModifier,
  makeCombatantFromCharacter,
  makeEnemyCombatant,
  parseDiceExpr,
  resolveRollMode,
  savingThrowModifier,
  scaleEnemyDamage,
  scaleEnemyHp,
  SeededDiceRoller,
  skillModifier,
} from './rulesEngine';

const MAX_TURN_GOLD_DELTA = 500;
const MAX_TURN_XP_AWARD = 1000;
const MAX_FALLBACK_DAMAGE = 60;
const MAX_FALLBACK_HEALING = 60;

const VALID_CONDITIONS = new Set<Condition>([
  'prone',
  'poisoned',
  'stunned',
  'concentrating',
  'unconscious',
]);

const VALID_CRS = new Set<ChallengeRating>([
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
]);

export interface AdjudicationResult {
  finalState: CampaignState;
  newEvents: GameEvent[];
  updatedCodex: CodexEntry[];
  summary: AdjudicationSummary;
}

/**
 * Deterministically validates, clamps, and converts LLM-proposed `tool_calls` and
 * `codex_updates` into append-only `GameEvent` records and `CodexEntry` upserts.
 *
 * 1:1 mirror of `src-tauri/src/adjudicator.rs`.
 */
export function adjudicateTurn(params: {
  campaign: CampaignState;
  existingEvents: GameEvent[];
  existingCodex: CodexEntry[];
  turnIndex: number;
  timestampEpochS: number;
  playerIntent: string;
  narrative: string;
  payload: TurnStatePayload;
  encounterPool: CustomEntity[];
  allocateEventId: () => number;
}): AdjudicationResult {
  const {
    campaign,
    existingEvents,
    existingCodex,
    turnIndex,
    timestampEpochS,
    playerIntent,
    narrative,
    payload,
    encounterPool,
    allocateEventId,
  } = params;

  const workingState = structuredClone(campaign);
  let nextSeq = (existingEvents[existingEvents.length - 1]?.seq ?? 0) + 1;
  const newEvents: GameEvent[] = [];
  const summary: AdjudicationSummary = {
    engine_events: [],
    rejected_tool_calls: [],
    committed_event_count: 0,
    codex_updated_count: 0,
  };

  const pushEvent = (evPayload: GameEventPayload, ts: number, narrativeText: string | null) => {
    const ev: GameEvent = {
      id: allocateEventId(),
      campaign_id: campaign.campaign_id,
      seq: nextSeq++,
      turn_index: turnIndex,
      timestamp_epoch_s: ts,
      event_type: evPayload.type,
      payload: evPayload,
      narrative_text: narrativeText,
    };
    applyEvent(workingState, ev);
    newEvents.push(ev);
    summary.committed_event_count += 1;
  };

  // 1. Always commit the TurnNarrative event first.
  pushEvent(
    {
      type: 'turn_narrative',
      player_intent: playerIntent,
      narrative,
      scene: payload.scene,
      audio_cue: payload.audio_cue,
      quick_actions: payload.quick_actions,
    },
    timestampEpochS,
    narrative,
  );

  // Seed deterministic roller from campaign seed + turn index + last active seq.
  const rngSeed =
    ((campaign.rng_seed + turnIndex * 2654435761) ^ ((campaign.last_active_seq << 7) >>> 0)) >>> 0;
  const roller = new SeededDiceRoller(rngSeed);

  // 2. Validate & execute each tool call against authoritative 5e SRD rules.
  for (let idx = 0; idx < payload.tool_calls.length; idx++) {
    const call = payload.tool_calls[idx];
    const normalizedTool = (call.tool ?? '').trim().toLowerCase();
    if (
      normalizedTool === '' ||
      normalizedTool === 'none' ||
      normalizedTool === 'null' ||
      normalizedTool === 'noop' ||
      normalizedTool === 'no_op' ||
      normalizedTool === 'n/a'
    ) {
      continue;
    }

    const evTs = timestampEpochS + idx + 1;
    try {
      const { events, notes } = executeSingleToolCall(
        workingState,
        call,
        encounterPool,
        roller,
        turnIndex,
        idx,
      );
      for (const evPayload of events) {
        pushEvent(evPayload, evTs, null);
      }
      summary.engine_events.push(...notes);
    } catch (reason) {
      summary.rejected_tool_calls.push(
        `${call.tool}: ${reason instanceof Error ? reason.message : String(reason)}`,
      );
    }
  }

  // 3. Upsert validated Codex updates (reusing existing entry IDs by category + case-insensitive name).
  const updatedCodex: CodexEntry[] = [];
  const codexPool = existingCodex.map((c) => structuredClone(c));
  for (const update of payload.codex_updates) {
    const entry = buildCodexEntry(campaign.campaign_id, turnIndex, update, codexPool);
    if (entry) {
      const prevIdx = codexPool.findIndex((c) => c.id === entry.id);
      if (prevIdx >= 0) codexPool[prevIdx] = entry;
      else codexPool.push(entry);
      updatedCodex.push(entry);
      summary.codex_updated_count += 1;
    }
  }

  return {
    finalState: workingState,
    newEvents,
    updatedCodex,
    summary,
  };
}

function executeSingleToolCall(
  state: CampaignState,
  call: LlmToolCall,
  encounterPool: CustomEntity[],
  roller: SeededDiceRoller,
  turnIndex: number,
  callIdx: number,
): { events: GameEventPayload[]; notes: string[] } {
  const tool = call.tool.trim().toLowerCase();
  const args = (call.args && typeof call.args === 'object' ? call.args : {}) as Record<
    string,
    unknown
  >;

  switch (tool) {
    case 'roll_skill_check':
    case 'roll_check':
    case 'roll_saving_throw': {
      const actor = resolveCharacter(state, args);
      const statStr = asString(args.stat ?? args.skill ?? args.ability);
      if (!statStr) throw new Error("missing 'stat' argument");
      const rawDc = clampInt(asNumber(args.dc) ?? 12, 5, 30);
      const effDc = effectiveDc(state.difficulty, rawDc);
      const { label, modifier } = resolveStatModifier(actor, statStr, tool === 'roll_saving_throw');
      const requestedMode = parseRollMode(asString(args.mode));
      const effMode = resolveRollMode(requestedMode, actor.conditions, false);
      const check = roller.abilityCheck(modifier, effDc, effMode);
      const outcomeWord = check.critical_success
        ? 'CRITICAL SUCCESS'
        : check.critical_failure
          ? 'CRITICAL FAILURE'
          : check.success
            ? 'SUCCESS'
            : 'FAILURE';
      return {
        events: [
          {
            type: 'dice_rolled',
            actor_id: actor.id,
            label: `${label} (DC ${effDc})`,
            outcome: check.roll,
          },
        ],
        notes: [
          `${actor.name} rolled ${label} check (${check.roll.total} vs DC ${effDc}): ${outcomeWord} [${check.roll.expr}]`,
        ],
      };
    }

    case 'roll_attack': {
      const attacker = resolveCharacter(state, args);
      const targetId = asString(args.target ?? args.target_id);
      if (!targetId) throw new Error("missing 'target' argument");
      if (state.mode.mode !== 'combat') {
        throw new Error('roll_attack requires active combat');
      }
      const target = state.mode.combatants.find((c) => c.id === targetId);
      if (!target) throw new Error(`combatant '${targetId}' not found`);

      const { attackBonus, damageExpr } = resolveCharacterWeaponAttack(attacker);
      const requestedMode = parseRollMode(asString(args.mode));
      const effMode = resolveRollMode(requestedMode, attacker.conditions, true);
      const atkRoll = roller.rollD20(attackBonus, effMode);

      const events: GameEventPayload[] = [
        {
          type: 'dice_rolled',
          actor_id: attacker.id,
          label: `Attack vs ${target.name} (AC ${target.ac})`,
          outcome: atkRoll,
        },
      ];
      const notes: string[] = [];

      const hit = !atkRoll.is_nat_1 && (atkRoll.is_nat_20 || atkRoll.total >= target.ac);
      if (hit) {
        const effDmgExpr: DiceExpr = atkRoll.is_nat_20
          ? {
              count: damageExpr.count * 2,
              die: damageExpr.die,
              modifier: damageExpr.modifier,
            }
          : damageExpr;
        const dmgRoll = roller.rollExpr(effDmgExpr);
        const dmgAmount = clampInt(dmgRoll.total, 1, MAX_FALLBACK_DAMAGE);
        events.push(
          {
            type: 'dice_rolled',
            actor_id: attacker.id,
            label: `Damage to ${target.name}`,
            outcome: dmgRoll,
          },
          {
            type: 'damage_applied',
            target_id: targetId,
            amount: dmgAmount,
          },
        );
        notes.push(
          `${attacker.name} ${atkRoll.is_nat_20 ? 'critically hit' : 'hit'} ${target.name} (rolled ${atkRoll.total} vs AC ${target.ac}) for ${dmgAmount} damage.`,
        );
      } else {
        notes.push(
          `${attacker.name} missed ${target.name} (rolled ${atkRoll.total} vs AC ${target.ac}).`,
        );
      }
      return { events, notes };
    }

    case 'apply_damage': {
      const targetId = asString(args.target_id ?? args.target);
      if (!targetId) throw new Error("missing 'target_id' argument");
      validateTargetExists(state, targetId);

      const events: GameEventPayload[] = [];
      let rawAmount: number;
      const diceStr = asString(args.dice);
      if (diceStr) {
        const expr = parseDiceExpr(diceStr);
        if (expr.count > 8) throw new Error('damage dice count exceeds SRD tier cap (max 8 dice)');
        const roll = roller.rollExpr(expr);
        rawAmount = clampInt(roll.total, 1, MAX_FALLBACK_DAMAGE);
        events.push({
          type: 'dice_rolled',
          actor_id: targetId,
          label: `Damage (${diceStr})`,
          outcome: roll,
        });
      } else {
        const num = asNumber(args.amount);
        if (num === null) throw new Error("missing 'dice' or 'amount' argument");
        rawAmount = clampInt(num, 1, MAX_FALLBACK_DAMAGE);
      }

      const scaled = state.party.some((pc) => pc.id === targetId)
        ? scaleEnemyDamage(state.difficulty, rawAmount)
        : rawAmount;
      events.push({ type: 'damage_applied', target_id: targetId, amount: scaled });
      return { events, notes: [`Applied ${scaled} damage to ${targetId}.`] };
    }

    case 'apply_healing': {
      const targetId = resolveTargetIdWithSoloDefault(state, args);
      validateTargetExists(state, targetId);

      const events: GameEventPayload[] = [];
      let amount: number;
      const diceStr = asString(args.dice);
      if (diceStr) {
        const expr = parseDiceExpr(diceStr);
        if (expr.count > 8) throw new Error('healing dice count exceeds cap (max 8 dice)');
        const roll = roller.rollExpr(expr);
        amount = clampInt(roll.total, 1, MAX_FALLBACK_HEALING);
        events.push({
          type: 'dice_rolled',
          actor_id: targetId,
          label: `Healing (${diceStr})`,
          outcome: roll,
        });
      } else {
        const num = asNumber(args.amount);
        if (num === null) throw new Error("missing 'dice' or 'amount' argument");
        amount = clampInt(num, 1, MAX_FALLBACK_HEALING);
      }

      events.push({ type: 'healing_applied', target_id: targetId, amount });
      return { events, notes: [`Restored ${amount} HP to ${targetId}.`] };
    }

    case 'add_condition':
    case 'remove_condition': {
      const targetId = resolveTargetIdWithSoloDefault(state, args);
      validateTargetExists(state, targetId);
      const condRaw = asString(args.condition)?.toLowerCase() as Condition | undefined;
      if (!condRaw || !VALID_CONDITIONS.has(condRaw)) {
        throw new Error(`invalid condition: ${String(args.condition)}`);
      }
      const added = tool === 'add_condition';
      return {
        events: [{ type: 'condition_changed', target_id: targetId, condition: condRaw, added }],
        notes: [
          `${added ? 'Applied' : 'Cleared'} condition ${condRaw} ${added ? 'to' : 'from'} ${targetId}.`,
        ],
      };
    }

    case 'start_combat': {
      if (state.mode.mode === 'combat') throw new Error('combat is already active');
      const rawEnemies = Array.isArray(args.enemies) ? args.enemies : null;
      if (!rawEnemies || rawEnemies.length === 0) {
        throw new Error("missing or empty 'enemies' array");
      }

      const combatants = state.party.map((pc) => {
        const init = roller.rollD20(initiativeModifier(pc), 'normal').total;
        return makeCombatantFromCharacter(pc, init);
      });

      const enemyNames: string[] = [];
      for (let eIdx = 0; eIdx < Math.min(6, rawEnemies.length); eIdx++) {
        const eVal = (rawEnemies[eIdx] ?? {}) as Record<string, unknown>;
        const enemyId = `enemy_t${turnIndex}_c${callIdx}_${eIdx}`;
        const init = roller.rollD20(1, 'normal').total;
        const customId = asString(eVal.entity_id);
        let combatant;
        if (customId) {
          const found = encounterPool.find((e) => e.id === customId);
          if (!found) throw new Error(`custom entity '${customId}' not found in pool`);
          const scaledHp = scaleEnemyHp(state.difficulty, found.max_hp);
          combatant = makeEnemyCombatant(
            enemyId,
            found.name,
            init,
            12,
            scaledHp,
            found.ac,
            30,
            found.cr,
          );
        } else {
          const name = asString(eVal.name) || 'Hostile Foe';
          const crCandidate = asString(eVal.cr)?.toLowerCase() as ChallengeRating | undefined;
          const cr: ChallengeRating =
            crCandidate && VALID_CRS.has(crCandidate) ? crCandidate : 'cr1_4';
          const clamped = clampEntityStats(cr, {
            ac: asNumber(eVal.ac) ?? 13,
            max_hp: asNumber(eVal.max_hp ?? eVal.hp) ?? 12,
            attack_bonus: 3,
            dpr: 6,
            save_dc: 11,
          });
          const scaledHp = scaleEnemyHp(state.difficulty, clamped.max_hp);
          combatant = makeEnemyCombatant(
            enemyId,
            name,
            init,
            12,
            scaledHp,
            clamped.ac,
            30,
            cr,
          );
        }
        enemyNames.push(combatant.name);
        combatants.push(combatant);
      }

      return {
        events: [{ type: 'combat_started', combatants }],
        notes: [`Combat started against: ${enemyNames.join(', ')}.`],
      };
    }

    case 'advance_combat_turn':
      if (state.mode.mode !== 'combat') throw new Error('not in combat');
      return {
        events: [{ type: 'combat_turn_advanced' }],
        notes: ['Advanced combat initiative to the next turn.'],
      };

    case 'end_combat':
      if (state.mode.mode !== 'combat') throw new Error('not in combat');
      return {
        events: [{ type: 'combat_ended' }],
        notes: ['Combat ended; returning to Exploration mode.'],
      };

    case 'award_xp': {
      const actor = resolveCharacter(state, args);
      const rawAmount = asNumber(args.amount ?? args.xp ?? args.delta);
      if (rawAmount === null) throw new Error("missing 'amount' argument");
      const clamped = clampInt(rawAmount, 0, MAX_TURN_XP_AWARD);
      if (clamped <= 0) throw new Error('XP award must be greater than 0');
      return {
        events: [{ type: 'xp_awarded', character_id: actor.id, amount: clamped }],
        notes: [`Awarded ${clamped} XP to ${actor.name}.`],
      };
    }

    case 'change_gold': {
      const actor = resolveCharacter(state, args);
      const rawDelta = asNumber(args.delta ?? args.amount ?? args.gold);
      if (rawDelta === null) throw new Error("missing 'delta' argument");
      const clamped = clampInt(rawDelta, -MAX_TURN_GOLD_DELTA, MAX_TURN_GOLD_DELTA);
      if (clamped === 0) throw new Error('gold delta cannot be zero');
      return {
        events: [{ type: 'gold_changed', character_id: actor.id, delta: clamped }],
        notes: [`Adjusted ${actor.name}'s gold by ${clamped >= 0 ? `+${clamped}` : clamped} gp.`],
      };
    }

    case 'update_quest': {
      const quest = asString(args.quest ?? args.title)?.trim();
      if (!quest) throw new Error("missing 'quest' argument");
      const completed = Boolean(args.completed);
      return {
        events: [{ type: 'quest_updated', quest, completed }],
        notes: [`Quest '${quest}' ${completed ? 'completed' : 'updated'}.`],
      };
    }

    case 'set_world_flag': {
      const key = asString(args.key)?.trim();
      if (!key || key.length > 64) throw new Error("missing or invalid 'key' argument");
      const value = args.value === undefined ? true : args.value;
      return {
        events: [{ type: 'world_flag_set', key, value }],
        notes: [`World flag '${key}' recorded.`],
      };
    }

    default:
      throw new Error(`unsupported or disallowed tool call '${tool}'`);
  }
}

function resolveTargetIdWithSoloDefault(
  state: CampaignState,
  args: Record<string, unknown>,
): string {
  const id = asString(args.target_id ?? args.target ?? args.character_id)?.trim();
  if (id) return id;
  if (state.party.length === 1) return state.party[0].id;
  throw new Error("missing 'target_id' argument");
}

function resolveCharacter(state: CampaignState, args: Record<string, unknown>): CharacterSheet {
  const id = asString(args.character_id ?? args.actor_id);
  if (id) {
    const found = state.party.find((pc) => pc.id === id);
    if (!found) throw new Error(`character '${id}' not found`);
    return found;
  }
  if (state.party.length === 0) throw new Error('party has no active characters');
  return state.party[0];
}

function validateTargetExists(state: CampaignState, targetId: string): void {
  if (state.party.some((pc) => pc.id === targetId)) return;
  if (state.mode.mode === 'combat' && state.mode.combatants.some((c) => c.id === targetId)) return;
  throw new Error(`target '${targetId}' does not exist`);
}

function parseRollMode(raw: string | undefined): RollMode {
  const norm = raw?.trim().toLowerCase();
  if (norm === 'advantage' || norm === 'adv') return 'advantage';
  if (norm === 'disadvantage' || norm === 'dis') return 'disadvantage';
  return 'normal';
}

function resolveStatModifier(
  sheet: CharacterSheet,
  statRaw: string,
  isSave: boolean,
): { label: string; modifier: number } {
  const norm = statRaw.trim().toLowerCase().replace(/[\s-]+/g, '_');
  const foundSkill = SKILLS.find((s) => s.id === norm);
  if (foundSkill) {
    return { label: norm, modifier: skillModifier(sheet, foundSkill.id as Skill) };
  }
  const abilityMap: Record<string, Ability> = {
    str: 'strength',
    strength: 'strength',
    dex: 'dexterity',
    dexterity: 'dexterity',
    con: 'constitution',
    constitution: 'constitution',
    int: 'intelligence',
    intelligence: 'intelligence',
    wis: 'wisdom',
    wisdom: 'wisdom',
    cha: 'charisma',
    charisma: 'charisma',
  };
  const ability = abilityMap[norm];
  if (ability) {
    return {
      label: isSave ? `${norm}_save` : norm,
      modifier: isSave
        ? savingThrowModifier(sheet, ability)
        : abilityModifier(sheet.abilities[ability]),
    };
  }
  throw new Error(`unknown stat/skill '${statRaw}'`);
}

function resolveCharacterWeaponAttack(sheet: CharacterSheet): {
  attackBonus: number;
  damageExpr: DiceExpr;
} {
  if (sheet.equipped_weapon_id) {
    const item = sheet.inventory.find((i) => i.id === sheet.equipped_weapon_id);
    if (item && item.kind.type === 'weapon') {
      const w = item.kind;
      const strMod = abilityModifier(sheet.abilities.strength);
      const dexMod = abilityModifier(sheet.abilities.dexterity);
      const abilMod = w.ranged ? dexMod : w.finesse ? Math.max(strMod, dexMod) : strMod;
      const attackBonus = abilMod + proficiencyBonus(sheet.level) + w.magic_bonus;
      return {
        attackBonus,
        damageExpr: {
          count: w.damage.count,
          die: w.damage.die,
          modifier: w.damage.modifier + abilMod + w.magic_bonus,
        },
      };
    }
  }
  const strMod = abilityModifier(sheet.abilities.strength);
  return {
    attackBonus: strMod + proficiencyBonus(sheet.level),
    damageExpr: { count: 1, die: 'd4', modifier: strMod },
  };
}

function buildCodexEntry(
  campaignId: string,
  turnIndex: number,
  update: CodexUpdateProposal,
  existing: CodexEntry[],
): CodexEntry | null {
  const name = update.name?.trim();
  const note = update.note?.trim();
  if (!name || !note) return null;

  const category: CodexCategory =
    update.kind === 'npc' || update.kind === 'location' || update.kind === 'quest'
      ? update.kind
      : 'lore';

  const prev = existing.find(
    (e) => e.category === category && e.name.toLowerCase() === name.toLowerCase(),
  );
  if (prev) {
    return {
      ...prev,
      summary: note,
      last_updated_turn: turnIndex,
    };
  }

  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '');
  return {
    id: `codex_${category}_${slug || 'entry'}`,
    campaign_id: campaignId,
    category,
    name,
    summary: note,
    tags: [],
    status: 'active',
    first_seen_turn: turnIndex,
    last_updated_turn: turnIndex,
    metadata: {},
  };
}

function asString(v: unknown): string | undefined {
  return typeof v === 'string' ? v : undefined;
}

function asNumber(v: unknown): number | null {
  if (typeof v === 'number' && Number.isFinite(v)) return v;
  if (typeof v === 'string' && v.trim() !== '') {
    const parsed = Number(v);
    if (Number.isFinite(parsed)) return parsed;
  }
  return null;
}

function clampInt(val: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, Math.round(val)));
}
