use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::character::{CharacterSheet, SpellSlots, Subclass};
use crate::combat::{CombatState, Combatant, CombatantKind, GameMode};
use crate::conditions::Condition;
use crate::dice::RollOutcome;
use crate::difficulty::Difficulty;
use crate::persona::DmPersona;
use crate::progression::{AbilityImprovement, RestKind};
use crate::visuals::{AudioCue, Item, SceneDescriptor};
use crate::CoreError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignRecord {
    pub id: String,
    pub title: String,
    pub difficulty: Difficulty,
    pub persona: DmPersona,
    pub rng_seed: u64,
    pub current_turn: u64,
    pub archived: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignState {
    pub campaign_id: String,
    pub title: String,
    pub difficulty: Difficulty,
    pub persona: DmPersona,
    pub rng_seed: u64,
    pub turn_index: u64,
    pub last_active_seq: u64,
    pub party: Vec<CharacterSheet>,
    pub mode: GameMode,
    pub current_scene: SceneDescriptor,
    pub last_audio_cue: AudioCue,
    pub last_quick_actions: Vec<String>,
    pub active_quests: Vec<String>,
    pub completed_quests: Vec<String>,
    pub world_flags: BTreeMap<String, serde_json::Value>,
    pub permadeath_triggered: bool,
}

impl CampaignState {
    pub fn find_character(&self, id: &str) -> Option<&CharacterSheet> {
        self.party.iter().find(|c| c.id == id)
    }

    pub fn find_character_mut(&mut self, id: &str) -> Option<&mut CharacterSheet> {
        self.party.iter_mut().find(|c| c.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GameEventPayload {
    CampaignCreated {
        title: String,
        difficulty: Difficulty,
        persona: DmPersona,
        rng_seed: u64,
        initial_party: Vec<CharacterSheet>,
        initial_scene: SceneDescriptor,
    },
    TurnNarrative {
        player_intent: String,
        narrative: String,
        scene: SceneDescriptor,
        audio_cue: AudioCue,
        quick_actions: Vec<String>,
    },
    DiceRolled {
        actor_id: String,
        label: String,
        outcome: RollOutcome,
    },
    CombatStarted {
        combatants: Vec<Combatant>,
    },
    CombatTurnAdvanced,
    DamageApplied {
        target_id: String,
        amount: u16,
    },
    HealingApplied {
        target_id: String,
        amount: u16,
    },
    ConditionChanged {
        target_id: String,
        condition: Condition,
        added: bool,
    },
    CombatEnded,
    ItemTransferred {
        character_id: String,
        item: Item,
        added: bool,
    },
    GoldChanged {
        character_id: String,
        delta: i32,
    },
    XpAwarded {
        character_id: String,
        amount: u32,
    },
    RestTaken {
        character_id: String,
        kind: RestKind,
        hp_restored: u16,
        hit_dice_spent: u8,
        hit_dice_recovered: u8,
        spell_slots_restored: bool,
        conditions_cleared: Vec<Condition>,
    },
    CharacterLeveledUp {
        character_id: String,
        new_level: u8,
        hp_gained: u16,
        subclass: Option<Subclass>,
        asi: Option<AbilityImprovement>,
    },
    WorldFlagSet {
        key: String,
        value: serde_json::Value,
    },
    QuestUpdated {
        quest: String,
        completed: bool,
    },
    PartyMemberJoined {
        character: Box<CharacterSheet>,
    },
    TurnRewound {
        reverted_turn_index: u64,
        restored_to_seq: u64,
        restored_turn_index: u64,
    },
}

impl GameEventPayload {
    pub const fn event_type_name(&self) -> &'static str {
        match self {
            Self::CampaignCreated { .. } => "campaign_created",
            Self::TurnNarrative { .. } => "turn_narrative",
            Self::DiceRolled { .. } => "dice_rolled",
            Self::CombatStarted { .. } => "combat_started",
            Self::CombatTurnAdvanced => "combat_turn_advanced",
            Self::DamageApplied { .. } => "damage_applied",
            Self::HealingApplied { .. } => "healing_applied",
            Self::ConditionChanged { .. } => "condition_changed",
            Self::CombatEnded => "combat_ended",
            Self::ItemTransferred { .. } => "item_transferred",
            Self::GoldChanged { .. } => "gold_changed",
            Self::XpAwarded { .. } => "xp_awarded",
            Self::RestTaken { .. } => "rest_taken",
            Self::CharacterLeveledUp { .. } => "character_leveled_up",
            Self::WorldFlagSet { .. } => "world_flag_set",
            Self::QuestUpdated { .. } => "quest_updated",
            Self::PartyMemberJoined { .. } => "party_member_joined",
            Self::TurnRewound { .. } => "turn_rewound",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameEvent {
    pub id: i64,
    pub campaign_id: String,
    pub seq: u64,
    pub turn_index: u64,
    pub timestamp_epoch_s: i64,
    pub event_type: String,
    pub payload: GameEventPayload,
    pub narrative_text: Option<String>,
}

/// Resolves the canonical active event sequence from an append-only event log,
/// discarding any branches reverted by `TurnRewound` markers without mutating storage.
pub fn active_timeline(events: &[GameEvent]) -> Result<Vec<&GameEvent>, CoreError> {
    if events.is_empty() {
        return Err(CoreError::InvalidEventStream(
            "event stream cannot be empty".into(),
        ));
    }

    let mut active: Vec<&GameEvent> = Vec::with_capacity(events.len());
    let mut prev_seq: Option<u64> = None;

    for ev in events {
        if let Some(last) = prev_seq {
            if ev.seq <= last {
                return Err(CoreError::InvalidEventStream(format!(
                    "non-monotonic event seq: {} after {}",
                    ev.seq, last
                )));
            }
        }
        prev_seq = Some(ev.seq);

        match &ev.payload {
            GameEventPayload::TurnRewound {
                restored_to_seq, ..
            } => {
                if !active.iter().any(|e| e.seq == *restored_to_seq) {
                    return Err(CoreError::InvalidEventStream(format!(
                        "TurnRewound target seq {restored_to_seq} does not exist in active timeline"
                    )));
                }
                active.retain(|e| e.seq <= *restored_to_seq);
            }
            _ => active.push(ev),
        }
    }

    if active.is_empty() {
        return Err(CoreError::InvalidEventStream(
            "active timeline cannot be empty".into(),
        ));
    }

    Ok(active)
}

/// Deterministically reconstructs `CampaignState` by replaying the active event timeline.
pub fn replay_campaign_events(events: &[GameEvent]) -> Result<CampaignState, CoreError> {
    let timeline = active_timeline(events)?;
    let first = timeline[0];

    let mut state = match &first.payload {
        GameEventPayload::CampaignCreated {
            title,
            difficulty,
            persona,
            rng_seed,
            initial_party,
            initial_scene,
        } => {
            if initial_party.is_empty() {
                return Err(CoreError::EmptyParty);
            }
            CampaignState {
                campaign_id: first.campaign_id.clone(),
                title: title.clone(),
                difficulty: *difficulty,
                persona: persona.clone(),
                rng_seed: *rng_seed,
                turn_index: first.turn_index,
                last_active_seq: first.seq,
                party: initial_party.clone(),
                mode: GameMode::Exploration,
                current_scene: *initial_scene,
                last_audio_cue: AudioCue::None,
                last_quick_actions: Vec::new(),
                active_quests: Vec::new(),
                completed_quests: Vec::new(),
                world_flags: BTreeMap::new(),
                permadeath_triggered: false,
            }
        }
        other => {
            return Err(CoreError::InvalidEventStream(format!(
                "first event must be campaign_created, found {}",
                other.event_type_name()
            )));
        }
    };

    for ev in &timeline[1..] {
        apply_event(&mut state, ev)?;
    }

    Ok(state)
}

/// Applies a single authoritative `GameEvent` onto a `CampaignState` in place.
/// Used both by deterministic replay and by multiplayer Guest shadow mirrors.
pub fn apply_event(state: &mut CampaignState, ev: &GameEvent) -> Result<(), CoreError> {
    state.turn_index = state.turn_index.max(ev.turn_index);
    state.last_active_seq = ev.seq;

    match &ev.payload {
        GameEventPayload::CampaignCreated { .. } => {
            return Err(CoreError::InvalidEventStream(
                "duplicate campaign_created event in timeline".into(),
            ));
        }
        GameEventPayload::TurnNarrative {
            scene,
            audio_cue,
            quick_actions,
            ..
        } => {
            state.current_scene = *scene;
            state.last_audio_cue = *audio_cue;
            state.last_quick_actions = quick_actions.clone();
        }
        GameEventPayload::DiceRolled { .. } => {
            // Pure audit record of RNG rolls; state transitions follow as explicit events.
        }
        GameEventPayload::CombatStarted { combatants } => {
            state.mode.start_combat(combatants.clone())?;
        }
        GameEventPayload::CombatTurnAdvanced => {
            let combat = state.mode.combat_mut()?;
            combat.advance_turn();
        }
        GameEventPayload::DamageApplied { target_id, amount } => {
            if let GameMode::Combat(ref mut combat) = state.mode {
                let report = combat.apply_damage(target_id, *amount)?;
                let combatant_snapshot = combat.find_combatant(target_id)?.clone();
                if combatant_snapshot.kind == CombatantKind::Player {
                    if let Some(sheet) = state.find_character_mut(target_id) {
                        sheet.current_hp = combatant_snapshot.current_hp;
                        sheet.temp_hp = combatant_snapshot.temp_hp;
                        sheet.conditions = combatant_snapshot.conditions.clone();
                        sheet.death_saves = combatant_snapshot.death_saves;
                    }
                    if (report.instant_death || combatant_snapshot.is_dead)
                        && state.difficulty.profile().permadeath
                    {
                        state.permadeath_triggered = true;
                    }
                }
            } else {
                let permadeath = state.difficulty.profile().permadeath;
                let mut triggered_permadeath = false;
                if let Some(sheet) = state.find_character_mut(target_id) {
                    let absorbed = (*amount).min(sheet.temp_hp);
                    sheet.temp_hp -= absorbed;
                    let rem = *amount - absorbed;
                    let overflow = rem.saturating_sub(sheet.current_hp);
                    sheet.current_hp = sheet.current_hp.saturating_sub(rem);
                    if sheet.current_hp == 0 && rem > 0 {
                        if !sheet.conditions.contains(&Condition::Unconscious) {
                            sheet.conditions.push(Condition::Unconscious);
                        }
                        sheet.conditions.retain(|&c| c != Condition::Concentrating);
                        if overflow >= sheet.max_hp && permadeath {
                            sheet.death_saves.failures = 3;
                            triggered_permadeath = true;
                        }
                    }
                } else {
                    return Err(CoreError::CombatantNotFound(target_id.clone()));
                }
                if triggered_permadeath {
                    state.permadeath_triggered = true;
                }
            }
        }
        GameEventPayload::HealingApplied { target_id, amount } => {
            if let GameMode::Combat(ref mut combat) = state.mode {
                combat.apply_healing(target_id, *amount)?;
                let combatant_snapshot = combat.find_combatant(target_id)?.clone();
                if combatant_snapshot.kind == CombatantKind::Player {
                    if let Some(sheet) = state.find_character_mut(target_id) {
                        sheet.current_hp = combatant_snapshot.current_hp;
                        sheet.conditions = combatant_snapshot.conditions.clone();
                        sheet.death_saves = combatant_snapshot.death_saves;
                    }
                }
            } else if let Some(sheet) = state.find_character_mut(target_id) {
                if sheet.death_saves.failures < 3 {
                    let before = sheet.current_hp;
                    sheet.current_hp = sheet.current_hp.saturating_add(*amount).min(sheet.max_hp);
                    if before == 0 && sheet.current_hp > 0 {
                        sheet.conditions.retain(|&c| c != Condition::Unconscious);
                        sheet.death_saves.reset();
                    }
                }
            } else {
                return Err(CoreError::CombatantNotFound(target_id.clone()));
            }
        }
        GameEventPayload::ConditionChanged {
            target_id,
            condition,
            added,
        } => {
            if let GameMode::Combat(ref mut combat) = state.mode {
                let target = combat.find_combatant_mut(target_id)?;
                if *added {
                    target.add_condition(*condition);
                } else {
                    target.remove_condition(*condition);
                }
                let is_player = target.kind == CombatantKind::Player;
                let updated_conditions = target.conditions.clone();
                if is_player {
                    if let Some(sheet) = state.find_character_mut(target_id) {
                        sheet.conditions = updated_conditions;
                    }
                }
            } else if let Some(sheet) = state.find_character_mut(target_id) {
                if *added {
                    if !sheet.conditions.contains(condition) {
                        sheet.conditions.push(*condition);
                    }
                } else {
                    sheet.conditions.retain(|c| c != condition);
                }
            } else {
                return Err(CoreError::CombatantNotFound(target_id.clone()));
            }
        }
        GameEventPayload::CombatEnded => {
            let ended: CombatState = state.mode.end_combat()?;
            for c in &ended.combatants {
                if c.kind == CombatantKind::Player {
                    if let Some(sheet) = state.find_character_mut(&c.id) {
                        sheet.current_hp = c.current_hp;
                        sheet.temp_hp = c.temp_hp;
                        sheet.conditions = c.conditions.clone();
                        sheet.death_saves = c.death_saves;
                    }
                    if c.is_dead && state.difficulty.profile().permadeath {
                        state.permadeath_triggered = true;
                    }
                }
            }
        }
        GameEventPayload::ItemTransferred {
            character_id,
            item,
            added,
        } => {
            let sheet = state
                .find_character_mut(character_id)
                .ok_or_else(|| CoreError::CombatantNotFound(character_id.clone()))?;
            if *added {
                sheet.inventory.push(item.clone());
            } else if let Some(pos) = sheet.inventory.iter().position(|i| i.id == item.id) {
                sheet.inventory.remove(pos);
                if sheet.equipped_weapon_id.as_deref() == Some(item.id.as_str()) {
                    sheet.equipped_weapon_id = None;
                }
                if sheet.equipped_armor_id.as_deref() == Some(item.id.as_str()) {
                    sheet.equipped_armor_id = None;
                }
                if sheet.equipped_shield_id.as_deref() == Some(item.id.as_str()) {
                    sheet.equipped_shield_id = None;
                }
            }
        }
        GameEventPayload::GoldChanged {
            character_id,
            delta,
        } => {
            let sheet = state
                .find_character_mut(character_id)
                .ok_or_else(|| CoreError::CombatantNotFound(character_id.clone()))?;
            if *delta >= 0 {
                sheet.gold = sheet.gold.saturating_add(*delta as u32);
            } else {
                sheet.gold = sheet.gold.saturating_sub(delta.unsigned_abs());
            }
        }
        GameEventPayload::XpAwarded {
            character_id,
            amount,
        } => {
            let sheet = state
                .find_character_mut(character_id)
                .ok_or_else(|| CoreError::CombatantNotFound(character_id.clone()))?;
            sheet.xp = sheet.xp.saturating_add(*amount);
        }
        GameEventPayload::RestTaken {
            character_id,
            kind,
            hp_restored,
            hit_dice_spent,
            hit_dice_recovered,
            spell_slots_restored,
            conditions_cleared,
        } => {
            let sheet = state
                .find_character_mut(character_id)
                .ok_or_else(|| CoreError::CombatantNotFound(character_id.clone()))?;
            sheet.current_hp = sheet
                .current_hp
                .saturating_add(*hp_restored)
                .min(sheet.max_hp);
            sheet.hit_dice_remaining = sheet
                .hit_dice_remaining
                .saturating_sub(*hit_dice_spent)
                .saturating_add(*hit_dice_recovered)
                .min(sheet.hit_dice_total);
            if *spell_slots_restored {
                sheet.spell_slots.restore_all();
            }
            if matches!(kind, RestKind::LongRest) {
                sheet.temp_hp = 0;
                sheet.death_saves.reset();
            }
            for cleared in conditions_cleared {
                sheet.conditions.retain(|c| c != cleared);
            }
        }
        GameEventPayload::CharacterLeveledUp {
            character_id,
            new_level,
            hp_gained,
            subclass,
            asi,
        } => {
            let sheet = state
                .find_character_mut(character_id)
                .ok_or_else(|| CoreError::CombatantNotFound(character_id.clone()))?;
            sheet.level = *new_level;
            if let Some(sub) = subclass {
                sheet.subclass = Some(*sub);
            }
            if let Some(improvement) = asi {
                match improvement {
                    AbilityImprovement::SinglePlusTwo { ability } => {
                        let v = sheet.abilities.get(*ability).saturating_add(2).min(20);
                        sheet.abilities.set(*ability, v);
                    }
                    AbilityImprovement::SplitPlusOne { first, second } => {
                        let a = sheet.abilities.get(*first).saturating_add(1).min(20);
                        let b = sheet.abilities.get(*second).saturating_add(1).min(20);
                        sheet.abilities.set(*first, a);
                        sheet.abilities.set(*second, b);
                    }
                }
            }
            sheet.max_hp = sheet.max_hp.saturating_add(*hp_gained);
            sheet.current_hp = sheet
                .current_hp
                .saturating_add(*hp_gained)
                .min(sheet.max_hp);
            sheet.hit_dice_total = *new_level;
            sheet.hit_dice_remaining = sheet
                .hit_dice_remaining
                .saturating_add(1)
                .min(sheet.hit_dice_total);
            sheet.spell_slots = SpellSlots::for_class_level(sheet.class, *new_level);
        }
        GameEventPayload::WorldFlagSet { key, value } => {
            state.world_flags.insert(key.clone(), value.clone());
        }
        GameEventPayload::QuestUpdated { quest, completed } => {
            if *completed {
                state.active_quests.retain(|q| q != quest);
                if !state.completed_quests.contains(quest) {
                    state.completed_quests.push(quest.clone());
                }
            } else if !state.active_quests.contains(quest)
                && !state.completed_quests.contains(quest)
            {
                state.active_quests.push(quest.clone());
            }
        }
        GameEventPayload::PartyMemberJoined { character } => {
            if state.find_character(&character.id).is_some() {
                return Err(CoreError::InvalidEventStream(format!(
                    "duplicate party member id '{}' in party_member_joined event",
                    character.id
                )));
            }
            state.party.push((**character).clone());
        }
        GameEventPayload::TurnRewound { .. } => {
            // Filtered out by active_timeline() prior to replay.
        }
    }

    Ok(())
}
