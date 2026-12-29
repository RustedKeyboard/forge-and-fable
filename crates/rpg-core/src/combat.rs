use serde::{Deserialize, Serialize};

use crate::character::{Ability, CharacterSheet, DeathSaves};
use crate::conditions::{concentration_check_dc, has_action_lockout, has_zero_speed, Condition};
use crate::cr_budget::ChallengeRating;
use crate::CoreError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum GameMode {
    Exploration,
    Combat(CombatState),
}

impl Default for GameMode {
    fn default() -> Self {
        GameMode::Exploration
    }
}

impl GameMode {
    pub fn start_combat(&mut self, combatants: Vec<Combatant>) -> Result<&CombatState, CoreError> {
        if matches!(self, GameMode::Combat(_)) {
            return Err(CoreError::AlreadyInCombat);
        }
        let state = CombatState::new(combatants)?;
        *self = GameMode::Combat(state);
        match self {
            GameMode::Combat(ref s) => Ok(s),
            GameMode::Exploration => unreachable!(),
        }
    }

    pub fn combat_mut(&mut self) -> Result<&mut CombatState, CoreError> {
        match self {
            GameMode::Combat(ref mut state) => Ok(state),
            GameMode::Exploration => Err(CoreError::NotInCombat),
        }
    }

    pub fn end_combat(&mut self) -> Result<CombatState, CoreError> {
        match std::mem::replace(self, GameMode::Exploration) {
            GameMode::Combat(state) => Ok(state),
            GameMode::Exploration => Err(CoreError::NotInCombat),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatantKind {
    Player,
    Ally,
    Enemy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionEconomy {
    pub action_available: bool,
    pub bonus_action_available: bool,
    pub reaction_available: bool,
    pub movement_remaining_ft: u16,
}

impl ActionEconomy {
    pub fn fresh(speed_ft: u16, conditions: &[Condition]) -> Self {
        let locked = has_action_lockout(conditions);
        let speed = if has_zero_speed(conditions) {
            0
        } else {
            speed_ft
        };
        Self {
            action_available: !locked,
            bonus_action_available: !locked,
            reaction_available: !locked,
            movement_remaining_ft: speed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Combatant {
    pub id: String,
    pub name: String,
    pub kind: CombatantKind,
    pub initiative: i16,
    pub dex_score: u8,
    pub max_hp: u16,
    pub current_hp: u16,
    pub temp_hp: u16,
    pub ac: u8,
    pub speed_ft: u16,
    pub conditions: Vec<Condition>,
    pub economy: ActionEconomy,
    pub death_saves: DeathSaves,
    pub is_dead: bool,
    pub cr: Option<ChallengeRating>,
}

impl Combatant {
    pub fn from_character(sheet: &CharacterSheet, initiative: i16) -> Self {
        let economy = ActionEconomy::fresh(sheet.speed_ft, &sheet.conditions);
        Self {
            id: sheet.id.clone(),
            name: sheet.name.clone(),
            kind: CombatantKind::Player,
            initiative,
            dex_score: sheet.abilities.get(Ability::Dexterity),
            max_hp: sheet.max_hp,
            current_hp: sheet.current_hp,
            temp_hp: sheet.temp_hp,
            ac: sheet.armor_class(),
            speed_ft: sheet.speed_ft,
            conditions: sheet.conditions.clone(),
            economy,
            death_saves: sheet.death_saves,
            is_dead: sheet.death_saves.failures >= 3,
            cr: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_enemy(
        id: impl Into<String>,
        name: impl Into<String>,
        initiative: i16,
        dex_score: u8,
        max_hp: u16,
        ac: u8,
        speed_ft: u16,
        cr: Option<ChallengeRating>,
    ) -> Self {
        let hp = max_hp.max(1);
        Self {
            id: id.into(),
            name: name.into(),
            kind: CombatantKind::Enemy,
            initiative,
            dex_score,
            max_hp: hp,
            current_hp: hp,
            temp_hp: 0,
            ac,
            speed_ft,
            conditions: Vec::new(),
            economy: ActionEconomy::fresh(speed_ft, &[]),
            death_saves: DeathSaves::default(),
            is_dead: false,
            cr,
        }
    }

    pub fn has_condition(&self, cond: Condition) -> bool {
        self.conditions.contains(&cond)
    }

    pub fn add_condition(&mut self, cond: Condition) {
        if !self.conditions.contains(&cond) {
            self.conditions.push(cond);
        }
        if cond.prevents_actions() {
            self.economy.action_available = false;
            self.economy.bonus_action_available = false;
            self.economy.reaction_available = false;
        }
        if cond.sets_speed_zero() {
            self.economy.movement_remaining_ft = 0;
        }
    }

    pub fn remove_condition(&mut self, cond: Condition) -> bool {
        let before = self.conditions.len();
        self.conditions.retain(|&c| c != cond);
        self.conditions.len() != before
    }

    pub fn is_active_fighter(&self) -> bool {
        !self.is_dead && self.current_hp > 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamageReport {
    pub combatant_id: String,
    pub raw_damage: u16,
    pub absorbed_by_temp_hp: u16,
    pub hp_lost: u16,
    pub remaining_hp: u16,
    pub became_unconscious: bool,
    pub instant_death: bool,
    pub concentration_check_dc: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatOutcome {
    Ongoing,
    Victory,
    Defeat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatState {
    pub round: u32,
    pub turn_index: usize,
    pub combatants: Vec<Combatant>,
}

impl CombatState {
    pub fn new(mut combatants: Vec<Combatant>) -> Result<Self, CoreError> {
        if combatants.is_empty() {
            return Err(CoreError::EmptyParty);
        }

        // Descending initiative, DEX tie-breaker, then deterministic name order.
        combatants.sort_by(|a, b| {
            b.initiative
                .cmp(&a.initiative)
                .then_with(|| b.dex_score.cmp(&a.dex_score))
                .then_with(|| a.name.cmp(&b.name))
        });

        for c in &mut combatants {
            c.economy = ActionEconomy::fresh(c.speed_ft, &c.conditions);
        }

        Ok(Self {
            round: 1,
            turn_index: 0,
            combatants,
        })
    }

    pub fn active_combatant(&self) -> &Combatant {
        &self.combatants[self.turn_index]
    }

    pub fn active_combatant_mut(&mut self) -> &mut Combatant {
        &mut self.combatants[self.turn_index]
    }

    pub fn find_combatant(&self, id: &str) -> Result<&Combatant, CoreError> {
        self.combatants
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| CoreError::CombatantNotFound(id.to_string()))
    }

    pub fn find_combatant_mut(&mut self, id: &str) -> Result<&mut Combatant, CoreError> {
        self.combatants
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or_else(|| CoreError::CombatantNotFound(id.to_string()))
    }

    pub fn spend_action(&mut self) -> Result<(), CoreError> {
        let active = self.active_combatant_mut();
        if has_action_lockout(&active.conditions) {
            return Err(CoreError::Incapacitated(active.name.clone()));
        }
        if !active.economy.action_available {
            return Err(CoreError::ActionUnavailable("action"));
        }
        active.economy.action_available = false;
        Ok(())
    }

    pub fn spend_bonus_action(&mut self) -> Result<(), CoreError> {
        let active = self.active_combatant_mut();
        if has_action_lockout(&active.conditions) {
            return Err(CoreError::Incapacitated(active.name.clone()));
        }
        if !active.economy.bonus_action_available {
            return Err(CoreError::ActionUnavailable("bonus_action"));
        }
        active.economy.bonus_action_available = false;
        Ok(())
    }

    pub fn spend_movement(&mut self, feet: u16) -> Result<u16, CoreError> {
        let active = self.active_combatant_mut();
        if has_zero_speed(&active.conditions) {
            return Err(CoreError::InsufficientMovement {
                requested: feet,
                remaining: 0,
            });
        }
        if feet > active.economy.movement_remaining_ft {
            return Err(CoreError::InsufficientMovement {
                requested: feet,
                remaining: active.economy.movement_remaining_ft,
            });
        }
        active.economy.movement_remaining_ft -= feet;
        Ok(active.economy.movement_remaining_ft)
    }

    /// Standing from Prone costs half of base movement speed (5e SRD).
    pub fn stand_from_prone(&mut self) -> Result<u16, CoreError> {
        let cost = self.active_combatant().speed_ft / 2;
        let remaining = self.spend_movement(cost)?;
        self.active_combatant_mut().remove_condition(Condition::Prone);
        Ok(remaining)
    }

    /// Applies clamped damage: temp HP first, then current HP; handles 0 HP & concentration checks.
    pub fn apply_damage(&mut self, target_id: &str, raw_damage: u16) -> Result<DamageReport, CoreError> {
        let target = self.find_combatant_mut(target_id)?;

        let absorbed = raw_damage.min(target.temp_hp);
        target.temp_hp -= absorbed;
        let remaining_dmg = raw_damage - absorbed;

        let overflow = remaining_dmg.saturating_sub(target.current_hp);
        let hp_lost = remaining_dmg.min(target.current_hp);
        target.current_hp -= hp_lost;

        let mut became_unconscious = false;
        let mut instant_death = false;

        if target.current_hp == 0 && remaining_dmg > 0 {
            match target.kind {
                CombatantKind::Enemy => {
                    target.is_dead = true;
                    target.add_condition(Condition::Unconscious);
                    target.remove_condition(Condition::Concentrating);
                    became_unconscious = true;
                }
                CombatantKind::Player | CombatantKind::Ally => {
                    if overflow >= target.max_hp {
                        target.is_dead = true;
                        instant_death = true;
                    }
                    target.add_condition(Condition::Unconscious);
                    target.remove_condition(Condition::Concentrating);
                    became_unconscious = true;
                }
            }
        }

        let concentration_check_dc =
            if raw_damage > 0 && target.current_hp > 0 && target.has_condition(Condition::Concentrating) {
                Some(concentration_check_dc(raw_damage))
            } else {
                None
            };

        Ok(DamageReport {
            combatant_id: target.id.clone(),
            raw_damage,
            absorbed_by_temp_hp: absorbed,
            hp_lost,
            remaining_hp: target.current_hp,
            became_unconscious,
            instant_death,
            concentration_check_dc,
        })
    }

    /// Applies clamped healing up to max_hp; clears Unconscious & resets death saves if alive.
    pub fn apply_healing(&mut self, target_id: &str, amount: u16) -> Result<u16, CoreError> {
        let target = self.find_combatant_mut(target_id)?;
        if target.is_dead {
            return Ok(0);
        }
        let before = target.current_hp;
        target.current_hp = target.current_hp.saturating_add(amount).min(target.max_hp);
        let healed = target.current_hp - before;
        if before == 0 && target.current_hp > 0 {
            target.remove_condition(Condition::Unconscious);
            target.death_saves.reset();
        }
        Ok(healed)
    }

    /// Advances turn to the next non-dead combatant, incrementing round on wrap-around.
    pub fn advance_turn(&mut self) -> &Combatant {
        let len = self.combatants.len();
        for _ in 0..len {
            self.turn_index += 1;
            if self.turn_index >= len {
                self.turn_index = 0;
                self.round += 1;
            }
            if !self.combatants[self.turn_index].is_dead {
                break;
            }
        }
        let active = &mut self.combatants[self.turn_index];
        active.economy = ActionEconomy::fresh(active.speed_ft, &active.conditions);
        &self.combatants[self.turn_index]
    }

    pub fn outcome(&self) -> CombatOutcome {
        let any_enemy_up = self
            .combatants
            .iter()
            .any(|c| c.kind == CombatantKind::Enemy && c.is_active_fighter());
        let any_party_up = self
            .combatants
            .iter()
            .any(|c| c.kind != CombatantKind::Enemy && c.is_active_fighter());

        if !any_party_up {
            CombatOutcome::Defeat
        } else if !any_enemy_up {
            CombatOutcome::Victory
        } else {
            CombatOutcome::Ongoing
        }
    }
}
