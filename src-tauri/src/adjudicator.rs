use std::str::FromStr;

use rpg_core::{
    clamp_entity_stats, resolve_roll_mode, Ability, CampaignState, CampaignStore, ChallengeRating,
    CharacterSheet, CodexCategory, CodexEntry, Combatant, Condition, CustomEntity, DiceExpr,
    DiceRoller, GameEventPayload, GameMode, ItemKind, ProposedEntityStats, RollMode, Skill,
};
use rpg_llm::{CodexUpdateKind, CodexUpdateProposal, LlmToolCall, TurnStatePayload};
use serde::{Deserialize, Serialize};

use crate::error::AppError;

const MAX_TURN_GOLD_DELTA: i32 = 500;
const MAX_TURN_XP_AWARD: u32 = 1_000;
const MAX_FALLBACK_DAMAGE: u16 = 60;
const MAX_FALLBACK_HEALING: u16 = 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdjudicationSummary {
    pub engine_events: Vec<String>,
    pub rejected_tool_calls: Vec<String>,
    pub committed_event_count: usize,
    pub codex_updated_count: usize,
}

/// Deterministically validates, clamps, and converts LLM-proposed `tool_calls` and
/// `codex_updates` into append-only `GameEventPayload` records and `CodexEntry` upserts.
///
/// The LLM never directly mutates HP, AC, gold, inventory, conditions, or roll outcomes;
/// every mechanical mutation passes through `rpg-core` rules and clamping here.
pub fn adjudicate_and_commit_turn(
    store: &mut CampaignStore,
    campaign: &CampaignState,
    turn_index: u64,
    timestamp_epoch_s: i64,
    player_intent: &str,
    narrative: &str,
    payload: &TurnStatePayload,
    encounter_pool: &[CustomEntity],
) -> Result<(CampaignState, AdjudicationSummary), AppError> {
    let mut summary = AdjudicationSummary::default();

    // 1. Always commit the TurnNarrative event first for this turn.
    store.append_event(
        &campaign.campaign_id,
        turn_index,
        timestamp_epoch_s,
        GameEventPayload::TurnNarrative {
            player_intent: player_intent.to_string(),
            narrative: narrative.to_string(),
            scene: payload.scene,
            audio_cue: payload.audio_cue,
            quick_actions: payload.quick_actions.clone(),
        },
        Some(narrative.to_string()),
    )?;
    summary.committed_event_count += 1;

    // Seed deterministic RNG from campaign seed + turn index + last active seq.
    let rng_seed = campaign
        .rng_seed
        .wrapping_add(turn_index.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ campaign.last_active_seq.rotate_left(17);
    let mut roller = DiceRoller::from_seed(rng_seed);

    let mut working_state = store.load_campaign_state(&campaign.campaign_id)?;

    // 2. Validate and execute each LLM tool call against the authoritative rules engine.
    for (idx, call) in payload.tool_calls.iter().enumerate() {
        let normalized_tool = call.tool.trim().to_ascii_lowercase();
        if matches!(
            normalized_tool.as_str(),
            "" | "none" | "null" | "noop" | "no_op" | "n/a"
        ) {
            continue;
        }
        let ev_ts = timestamp_epoch_s.saturating_add(idx as i64 + 1);
        match execute_single_tool_call(
            &working_state,
            call,
            encounter_pool,
            &mut roller,
            turn_index,
            idx,
        ) {
            Ok((events, notes)) => {
                for ev in events {
                    store.append_event(&campaign.campaign_id, turn_index, ev_ts, ev, None)?;
                    summary.committed_event_count += 1;
                }
                summary.engine_events.extend(notes);
                // Reload authoritative state so subsequent tool calls in the same turn see fresh HP/combat state.
                working_state = store.load_campaign_state(&campaign.campaign_id)?;
            }
            Err(reason) => {
                summary
                    .rejected_tool_calls
                    .push(format!("{}: {reason}", call.tool));
            }
        }
    }

    // 3. Upsert validated Codex updates (reusing existing entry IDs by category + normalized name).
    if !payload.codex_updates.is_empty() {
        let existing = store.list_codex_entries(&campaign.campaign_id, None)?;
        for update in &payload.codex_updates {
            if let Some(entry) =
                build_codex_entry(&campaign.campaign_id, turn_index, update, &existing)
            {
                store.upsert_codex_entry(&entry)?;
                summary.codex_updated_count += 1;
            }
        }
    }

    let final_state = store.load_campaign_state(&campaign.campaign_id)?;
    Ok((final_state, summary))
}

fn execute_single_tool_call(
    state: &CampaignState,
    call: &LlmToolCall,
    encounter_pool: &[CustomEntity],
    roller: &mut DiceRoller,
    turn_index: u64,
    call_idx: usize,
) -> Result<(Vec<GameEventPayload>, Vec<String>), String> {
    let tool = call.tool.trim().to_ascii_lowercase();
    let args = &call.args;

    match tool.as_str() {
        "roll_skill_check" | "roll_check" | "roll_saving_throw" => {
            let actor = resolve_character(state, args)?;
            let stat_str = args
                .get("stat")
                .or_else(|| args.get("skill"))
                .or_else(|| args.get("ability"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing 'stat' argument".to_string())?;
            let raw_dc = args
                .get("dc")
                .and_then(|v| v.as_u64())
                .unwrap_or(12)
                .clamp(5, 30) as u8;
            let effective_dc = state.difficulty.effective_dc(raw_dc);

            let (label, modifier) = resolve_stat_modifier(actor, stat_str, tool == "roll_saving_throw")?;
            let requested_mode = parse_roll_mode(args.get("mode").and_then(|v| v.as_str()));
            let effective_mode = resolve_roll_mode(requested_mode, &actor.conditions, false);

            let check = roller.ability_check(modifier as i16, effective_dc, effective_mode);
            let outcome_word = if check.critical_success {
                "CRITICAL SUCCESS"
            } else if check.critical_failure {
                "CRITICAL FAILURE"
            } else if check.success {
                "SUCCESS"
            } else {
                "FAILURE"
            };
            let note = format!(
                "{} rolled {} check ({} vs DC {}): {} [{}]",
                actor.name, label, check.roll.total, effective_dc, outcome_word, check.roll.expr
            );
            Ok((
                vec![GameEventPayload::DiceRolled {
                    actor_id: actor.id.clone(),
                    label: format!("{label} (DC {effective_dc})"),
                    outcome: check.roll,
                }],
                vec![note],
            ))
        }

        "roll_attack" => {
            let attacker = resolve_character(state, args)?;
            let target_id = args
                .get("target")
                .or_else(|| args.get("target_id"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing 'target' argument".to_string())?;

            let (target_name, target_ac) = match &state.mode {
                GameMode::Combat(combat) => {
                    let target = combat
                        .find_combatant(target_id)
                        .map_err(|_| format!("combatant '{target_id}' not found"))?;
                    (target.name.clone(), target.ac)
                }
                GameMode::Exploration => {
                    return Err("roll_attack requires active combat".to_string());
                }
            };

            let (attack_bonus, dmg_expr) = resolve_character_weapon_attack(attacker);
            let requested_mode = parse_roll_mode(args.get("mode").and_then(|v| v.as_str()));
            let effective_mode = resolve_roll_mode(requested_mode, &attacker.conditions, true);
            let atk_roll = roller.roll_d20(attack_bonus as i16, effective_mode);

            let mut events = vec![GameEventPayload::DiceRolled {
                actor_id: attacker.id.clone(),
                label: format!("Attack vs {target_name} (AC {target_ac})"),
                outcome: atk_roll.clone(),
            }];
            let mut notes = Vec::new();

            let hit = !atk_roll.is_nat_1 && (atk_roll.is_nat_20 || atk_roll.total >= target_ac as i32);
            if hit {
                let effective_dmg_expr = if atk_roll.is_nat_20 {
                    DiceExpr::new(
                        dmg_expr.count.saturating_mul(2),
                        dmg_expr.die,
                        dmg_expr.modifier,
                    )
                } else {
                    dmg_expr
                };
                let dmg_roll = roller.roll_expr(effective_dmg_expr);
                let dmg_amount = dmg_roll.total.clamp(1, MAX_FALLBACK_DAMAGE as i32) as u16;
                events.push(GameEventPayload::DiceRolled {
                    actor_id: attacker.id.clone(),
                    label: format!("Damage to {target_name}"),
                    outcome: dmg_roll,
                });
                events.push(GameEventPayload::DamageApplied {
                    target_id: target_id.to_string(),
                    amount: dmg_amount,
                });
                notes.push(format!(
                    "{} {} {} (rolled {} vs AC {}) for {} damage.",
                    attacker.name,
                    if atk_roll.is_nat_20 { "critically hit" } else { "hit" },
                    target_name,
                    atk_roll.total,
                    target_ac,
                    dmg_amount
                ));
            } else {
                notes.push(format!(
                    "{} missed {} (rolled {} vs AC {}).",
                    attacker.name, target_name, atk_roll.total, target_ac
                ));
            }

            Ok((events, notes))
        }

        "apply_damage" => {
            let target_id = args
                .get("target_id")
                .or_else(|| args.get("target"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing 'target_id' argument".to_string())?;
            validate_target_exists(state, target_id)?;

            let mut events = Vec::new();
            let raw_amount: u16 = if let Some(dice_str) = args.get("dice").and_then(|v| v.as_str()) {
                let expr = DiceExpr::from_str(dice_str)
                    .map_err(|e| format!("invalid damage dice '{dice_str}': {e}"))?;
                if expr.count > 8 {
                    return Err("damage dice count exceeds SRD tier cap (max 8 dice)".into());
                }
                let roll = roller.roll_expr(expr);
                let amt = roll.total.clamp(1, MAX_FALLBACK_DAMAGE as i32) as u16;
                events.push(GameEventPayload::DiceRolled {
                    actor_id: target_id.to_string(),
                    label: format!("Damage ({dice_str})"),
                    outcome: roll,
                });
                amt
            } else if let Some(amount) = args.get("amount").and_then(|v| v.as_u64()) {
                amount.clamp(1, MAX_FALLBACK_DAMAGE as u64) as u16
            } else {
                return Err("missing 'dice' or 'amount' argument".to_string());
            };

            let scaled_amount = if state.find_character(target_id).is_some() {
                state.difficulty.scale_enemy_damage(raw_amount)
            } else {
                raw_amount
            };

            events.push(GameEventPayload::DamageApplied {
                target_id: target_id.to_string(),
                amount: scaled_amount,
            });
            Ok((
                events,
                vec![format!("Applied {scaled_amount} damage to {target_id}.")],
            ))
        }

        "apply_healing" => {
            let target_id = resolve_target_id_with_solo_default(state, args)?;
            validate_target_exists(state, &target_id)?;

            let mut events = Vec::new();
            let amount: u16 = if let Some(dice_str) = args.get("dice").and_then(|v| v.as_str()) {
                let expr = DiceExpr::from_str(dice_str)
                    .map_err(|e| format!("invalid healing dice '{dice_str}': {e}"))?;
                if expr.count > 8 {
                    return Err("healing dice count exceeds cap (max 8 dice)".into());
                }
                let roll = roller.roll_expr(expr);
                let amt = roll.total.clamp(1, MAX_FALLBACK_HEALING as i32) as u16;
                events.push(GameEventPayload::DiceRolled {
                    actor_id: target_id.clone(),
                    label: format!("Healing ({dice_str})"),
                    outcome: roll,
                });
                amt
            } else if let Some(amount) = args.get("amount").and_then(|v| v.as_u64()) {
                amount.clamp(1, MAX_FALLBACK_HEALING as u64) as u16
            } else {
                return Err("missing 'dice' or 'amount' argument".to_string());
            };

            events.push(GameEventPayload::HealingApplied {
                target_id: target_id.clone(),
                amount,
            });
            Ok((
                events,
                vec![format!("Restored {amount} HP to {target_id}.")],
            ))
        }

        "add_condition" | "remove_condition" => {
            let target_id = resolve_target_id_with_solo_default(state, args)?;
            validate_target_exists(state, &target_id)?;

            let cond_val = args
                .get("condition")
                .ok_or_else(|| "missing 'condition' argument".to_string())?;
            let condition: Condition = serde_json::from_value(cond_val.clone())
                .map_err(|_| format!("invalid condition: {cond_val}"))?;
            let added = tool == "add_condition";

            Ok((
                vec![GameEventPayload::ConditionChanged {
                    target_id: target_id.clone(),
                    condition,
                    added,
                }],
                vec![format!(
                    "{} condition {:?} {} {target_id}.",
                    if added { "Applied" } else { "Cleared" },
                    condition,
                    if added { "to" } else { "from" }
                )],
            ))
        }

        "start_combat" => {
            if matches!(state.mode, GameMode::Combat(_)) {
                return Err("combat is already active".to_string());
            }
            let raw_enemies = args
                .get("enemies")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "missing 'enemies' array".to_string())?;
            if raw_enemies.is_empty() {
                return Err("enemies list cannot be empty".to_string());
            }

            let mut combatants = Vec::new();
            for pc in &state.party {
                let init = roller
                    .roll_d20(pc.initiative_modifier() as i16, RollMode::Normal)
                    .total as i16;
                combatants.push(Combatant::from_character(pc, init));
            }

            let mut enemy_names = Vec::new();
            for (e_idx, enemy_val) in raw_enemies.iter().take(6).enumerate() {
                let enemy_id = format!("enemy_t{turn_index}_c{call_idx}_{e_idx}");
                let init = roller.roll_d20(1, RollMode::Normal).total as i16;

                let combatant = if let Some(custom_id) =
                    enemy_val.get("entity_id").and_then(|v| v.as_str())
                {
                    let found = encounter_pool
                        .iter()
                        .find(|e| e.id == custom_id)
                        .ok_or_else(|| format!("custom entity '{custom_id}' not found in pool"))?;
                    let scaled_hp = state.difficulty.scale_enemy_hp(found.max_hp);
                    Combatant::new_enemy(
                        enemy_id,
                        found.name.clone(),
                        init,
                        12,
                        scaled_hp,
                        found.ac,
                        30,
                        Some(found.cr),
                    )
                } else {
                    let name = enemy_val
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Hostile Foe");
                    let cr = enemy_val
                        .get("cr")
                        .and_then(|v| serde_json::from_value::<ChallengeRating>(v.clone()).ok())
                        .unwrap_or(ChallengeRating::Cr1_4);
                    let proposed = ProposedEntityStats {
                        ac: enemy_val.get("ac").and_then(|v| v.as_u64()).unwrap_or(13) as u8,
                        max_hp: enemy_val
                            .get("max_hp")
                            .or_else(|| enemy_val.get("hp"))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(12) as u16,
                        attack_bonus: 3,
                        dpr: 6,
                        save_dc: 11,
                    };
                    let clamped = clamp_entity_stats(cr, proposed);
                    let scaled_hp = state.difficulty.scale_enemy_hp(clamped.max_hp);
                    Combatant::new_enemy(
                        enemy_id,
                        name,
                        init,
                        12,
                        scaled_hp,
                        clamped.ac,
                        30,
                        Some(cr),
                    )
                };

                enemy_names.push(combatant.name.clone());
                combatants.push(combatant);
            }

            Ok((
                vec![GameEventPayload::CombatStarted { combatants }],
                vec![format!("Combat started against: {}.", enemy_names.join(", "))],
            ))
        }

        "advance_combat_turn" => {
            if !matches!(state.mode, GameMode::Combat(_)) {
                return Err("not in combat".to_string());
            }
            Ok((
                vec![GameEventPayload::CombatTurnAdvanced],
                vec!["Advanced combat initiative to the next turn.".to_string()],
            ))
        }

        "end_combat" => {
            if !matches!(state.mode, GameMode::Combat(_)) {
                return Err("not in combat".to_string());
            }
            Ok((
                vec![GameEventPayload::CombatEnded],
                vec!["Combat ended; returning to Exploration mode.".to_string()],
            ))
        }

        "award_xp" => {
            let actor = resolve_character(state, args)?;
            let raw_amount = args
                .get("amount")
                .or_else(|| args.get("xp"))
                .or_else(|| args.get("delta"))
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "missing 'amount' argument".to_string())?;
            let clamped = (raw_amount.min(MAX_TURN_XP_AWARD as u64)) as u32;
            if clamped == 0 {
                return Err("XP award must be greater than 0".to_string());
            }
            Ok((
                vec![GameEventPayload::XpAwarded {
                    character_id: actor.id.clone(),
                    amount: clamped,
                }],
                vec![format!("Awarded {clamped} XP to {}.", actor.name)],
            ))
        }

        "change_gold" => {
            let actor = resolve_character(state, args)?;
            let raw_delta = args
                .get("delta")
                .or_else(|| args.get("amount"))
                .or_else(|| args.get("gold"))
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "missing 'delta' argument".to_string())?;
            let clamped = raw_delta.clamp(-MAX_TURN_GOLD_DELTA as i64, MAX_TURN_GOLD_DELTA as i64) as i32;
            if clamped == 0 {
                return Err("gold delta cannot be zero".to_string());
            }
            Ok((
                vec![GameEventPayload::GoldChanged {
                    character_id: actor.id.clone(),
                    delta: clamped,
                }],
                vec![format!("Adjusted {}'s gold by {:+} gp.", actor.name, clamped)],
            ))
        }

        "update_quest" => {
            let quest = args
                .get("quest")
                .or_else(|| args.get("title"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "missing 'quest' argument".to_string())?;
            let completed = args
                .get("completed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Ok((
                vec![GameEventPayload::QuestUpdated {
                    quest: quest.to_string(),
                    completed,
                }],
                vec![format!(
                    "Quest '{}' {}.",
                    quest,
                    if completed { "completed" } else { "updated" }
                )],
            ))
        }

        "set_world_flag" => {
            let key = args
                .get("key")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 64)
                .ok_or_else(|| "missing or invalid 'key' argument".to_string())?;
            let value = args
                .get("value")
                .cloned()
                .unwrap_or(serde_json::Value::Bool(true));
            Ok((
                vec![GameEventPayload::WorldFlagSet {
                    key: key.to_string(),
                    value,
                }],
                vec![format!("World flag '{key}' recorded.")],
            ))
        }

        other => Err(format!("unsupported or disallowed tool call '{other}'")),
    }
}

fn resolve_character<'a>(
    state: &'a CampaignState,
    args: &serde_json::Value,
) -> Result<&'a CharacterSheet, String> {
    if let Some(id) = args
        .get("character_id")
        .or_else(|| args.get("actor_id"))
        .and_then(|v| v.as_str())
    {
        return state
            .find_character(id)
            .ok_or_else(|| format!("character '{id}' not found"));
    }
    state
        .party
        .first()
        .ok_or_else(|| "party has no active characters".to_string())
}

fn resolve_target_id_with_solo_default(
    state: &CampaignState,
    args: &serde_json::Value,
) -> Result<String, String> {
    if let Some(id) = args
        .get("target_id")
        .or_else(|| args.get("target"))
        .or_else(|| args.get("character_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(id.to_string());
    }
    if state.party.len() == 1 {
        return Ok(state.party[0].id.clone());
    }
    Err("missing 'target_id' argument".to_string())
}

fn validate_target_exists(state: &CampaignState, target_id: &str) -> Result<(), String> {
    if state.find_character(target_id).is_some() {
        return Ok(());
    }
    if let GameMode::Combat(ref combat) = state.mode {
        if combat.find_combatant(target_id).is_ok() {
            return Ok(());
        }
    }
    Err(format!("target '{target_id}' does not exist"))
}

fn parse_roll_mode(raw: Option<&str>) -> RollMode {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("advantage") | Some("adv") => RollMode::Advantage,
        Some("disadvantage") | Some("dis") => RollMode::Disadvantage,
        _ => RollMode::Normal,
    }
}

fn resolve_stat_modifier(
    sheet: &CharacterSheet,
    stat_raw: &str,
    is_save: bool,
) -> Result<(String, i8), String> {
    let normalized = stat_raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let quoted = format!("\"{normalized}\"");

    if let Ok(skill) = serde_json::from_str::<Skill>(&quoted) {
        return Ok((normalized, sheet.skill_modifier(skill)));
    }

    let ability_opt = match normalized.as_str() {
        "str" | "strength" => Some(Ability::Strength),
        "dex" | "dexterity" => Some(Ability::Dexterity),
        "con" | "constitution" => Some(Ability::Constitution),
        "int" | "intelligence" => Some(Ability::Intelligence),
        "wis" | "wisdom" => Some(Ability::Wisdom),
        "cha" | "charisma" => Some(Ability::Charisma),
        _ => None,
    };

    if let Some(ability) = ability_opt {
        let modifier = if is_save {
            sheet.saving_throw_modifier(ability)
        } else {
            sheet.ability_modifier(ability)
        };
        let label = if is_save {
            format!("{normalized}_save")
        } else {
            normalized
        };
        return Ok((label, modifier));
    }

    Err(format!("unknown stat/skill '{stat_raw}'"))
}

fn resolve_character_weapon_attack(sheet: &CharacterSheet) -> (i8, DiceExpr) {
    if let Some(weapon_id) = sheet.equipped_weapon_id.as_deref() {
        if let Some(item) = sheet.find_item(weapon_id) {
            if let ItemKind::Weapon(ref weapon) = item.kind {
                let bonus = sheet.weapon_attack_bonus(weapon, true);
                let ability_mod = if weapon.ranged {
                    sheet.ability_modifier(Ability::Dexterity)
                } else if weapon.finesse {
                    sheet
                        .ability_modifier(Ability::Strength)
                        .max(sheet.ability_modifier(Ability::Dexterity))
                } else {
                    sheet.ability_modifier(Ability::Strength)
                };
                let dmg_mod = (ability_mod + weapon.magic_bonus) as i16;
                let expr = DiceExpr::new(
                    weapon.damage.count,
                    weapon.damage.die,
                    weapon.damage.modifier + dmg_mod,
                );
                return (bonus, expr);
            }
        }
    }

    // Fallback unarmed strike: STR + prof to hit, 1d4 + STR damage (clamped >= 1).
    let str_mod = sheet.ability_modifier(Ability::Strength);
    (
        str_mod + sheet.proficiency_bonus(),
        DiceExpr::new(1, rpg_core::Die::D4, str_mod as i16),
    )
}

fn build_codex_entry(
    campaign_id: &str,
    turn_index: u64,
    update: &CodexUpdateProposal,
    existing: &[CodexEntry],
) -> Option<CodexEntry> {
    let name = update.name.trim();
    let note = update.note.trim();
    if name.is_empty() || note.is_empty() {
        return None;
    }

    let category = match update.kind {
        CodexUpdateKind::Npc => CodexCategory::Npc,
        CodexUpdateKind::Location => CodexCategory::Location,
        CodexUpdateKind::Quest => CodexCategory::Quest,
    };

    if let Some(prev) = existing
        .iter()
        .find(|e| e.category == category && e.name.eq_ignore_ascii_case(name))
    {
        let mut merged = prev.clone();
        merged.summary = note.to_string();
        merged.last_updated_turn = turn_index;
        return Some(merged);
    }

    let slug: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let id = format!("codex_{}_{}", category.as_str(), slug.trim_matches('_'));

    Some(CodexEntry {
        id,
        campaign_id: campaign_id.to_string(),
        category,
        name: name.to_string(),
        summary: note.to_string(),
        tags: Vec::new(),
        status: "active".to_string(),
        first_seen_turn: turn_index,
        last_updated_turn: turn_index,
        metadata: serde_json::json!({}),
    })
}
