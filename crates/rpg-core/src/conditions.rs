use serde::{Deserialize, Serialize};

use crate::dice::RollMode;

/// Core 5e SRD conditions enforced deterministically by the rules engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    Prone,
    Poisoned,
    Stunned,
    Concentrating,
    Unconscious,
}

impl Condition {
    /// True if the creature is incapacitated and cannot take actions or reactions.
    pub const fn prevents_actions(self) -> bool {
        matches!(self, Condition::Stunned | Condition::Unconscious)
    }

    /// True if the condition reduces movement speed to 0.
    pub const fn sets_speed_zero(self) -> bool {
        matches!(self, Condition::Unconscious)
    }

    /// True if the condition imposes disadvantage on the creature's attack rolls.
    pub const fn imposes_attack_disadvantage(self) -> bool {
        matches!(self, Condition::Prone | Condition::Poisoned)
    }

    /// True if the condition imposes disadvantage on ability checks.
    pub const fn imposes_ability_check_disadvantage(self) -> bool {
        matches!(self, Condition::Poisoned)
    }

    /// True if the creature automatically fails Strength and Dexterity saving throws.
    pub const fn auto_fails_str_dex_saves(self) -> bool {
        matches!(self, Condition::Stunned | Condition::Unconscious)
    }

    /// True if melee attackers within 5 ft have advantage against this creature.
    pub const fn melee_attackers_have_advantage(self) -> bool {
        matches!(
            self,
            Condition::Prone | Condition::Stunned | Condition::Unconscious
        )
    }
}

/// 5e SRD concentration saving throw DC: max(10, floor(damage / 2)).
pub const fn concentration_check_dc(damage: u16) -> u8 {
    let half = damage / 2;
    if half < 10 {
        10
    } else if half > u8::MAX as u16 {
        u8::MAX
    } else {
        half as u8
    }
}

pub fn has_action_lockout(conditions: &[Condition]) -> bool {
    conditions.iter().any(|c| c.prevents_actions())
}

pub fn has_zero_speed(conditions: &[Condition]) -> bool {
    conditions.iter().any(|c| c.sets_speed_zero())
}

/// Resolves 5e advantage/disadvantage cancellation when active conditions apply.
pub fn resolve_roll_mode(base: RollMode, conditions: &[Condition], is_attack: bool) -> RollMode {
    let has_condition_disadv = if is_attack {
        conditions.iter().any(|c| c.imposes_attack_disadvantage())
    } else {
        conditions
            .iter()
            .any(|c| c.imposes_ability_check_disadvantage())
    };

    if !has_condition_disadv {
        return base;
    }

    match base {
        RollMode::Advantage => RollMode::Normal,
        RollMode::Normal | RollMode::Disadvantage => RollMode::Disadvantage,
    }
}
