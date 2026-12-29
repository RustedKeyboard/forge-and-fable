use serde::{Deserialize, Serialize};

use crate::character::{
    xp_threshold_for_level, Ability, CharacterSheet, SpellSlots, SpellcastingKind, Subclass,
    MAX_CHARACTER_LEVEL,
};
use crate::conditions::Condition;
use crate::dice::DiceRoller;
use crate::difficulty::Difficulty;
use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RestKind {
    ShortRest { hit_dice_to_spend: u8 },
    LongRest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestReport {
    pub kind: RestKind,
    pub hp_restored: u16,
    pub hit_dice_spent: u8,
    pub hit_dice_recovered: u8,
    pub spell_slots_restored: bool,
    pub conditions_cleared: Vec<Condition>,
}

pub fn apply_short_rest(
    sheet: &mut CharacterSheet,
    hit_dice_to_spend: u8,
    difficulty: Difficulty,
    roller: &mut DiceRoller,
) -> Result<RestReport, CoreError> {
    if hit_dice_to_spend > sheet.hit_dice_remaining {
        return Err(CoreError::InsufficientHitDice {
            requested: hit_dice_to_spend,
            available: sheet.hit_dice_remaining,
        });
    }

    let con_mod = sheet.ability_modifier(Ability::Constitution) as i16;
    let heal_mult = difficulty.profile().short_rest_heal_mult;
    let mut total_heal: u16 = 0;

    for _ in 0..hit_dice_to_spend {
        let rolled = roller.roll_die(sheet.class.hit_die()) as i16;
        let base_heal = (rolled + con_mod).max(1) as f32;
        let scaled = (base_heal * heal_mult).round().max(1.0) as u16;
        total_heal = total_heal.saturating_add(scaled);
    }

    sheet.hit_dice_remaining -= hit_dice_to_spend;
    let hp_before = sheet.current_hp;
    sheet.current_hp = sheet.current_hp.saturating_add(total_heal).min(sheet.max_hp);
    let hp_restored = sheet.current_hp - hp_before;

    let mut spell_slots_restored = false;
    if sheet.class.spellcasting_kind() == SpellcastingKind::Pact {
        sheet.spell_slots.restore_all();
        spell_slots_restored = true;
    }

    Ok(RestReport {
        kind: RestKind::ShortRest { hit_dice_to_spend },
        hp_restored,
        hit_dice_spent: hit_dice_to_spend,
        hit_dice_recovered: 0,
        spell_slots_restored,
        conditions_cleared: Vec::new(),
    })
}

pub fn apply_long_rest(sheet: &mut CharacterSheet, _difficulty: Difficulty) -> RestReport {
    let hp_before = sheet.current_hp;
    sheet.current_hp = sheet.max_hp;
    sheet.temp_hp = 0;
    let hp_restored = sheet.current_hp.saturating_sub(hp_before);

    // 5e SRD: recover at least half of total hit dice (minimum 1).
    let recover_cap = (sheet.hit_dice_total / 2).max(1);
    let hd_before = sheet.hit_dice_remaining;
    sheet.hit_dice_remaining = (sheet.hit_dice_remaining + recover_cap).min(sheet.hit_dice_total);
    let hit_dice_recovered = sheet.hit_dice_remaining - hd_before;

    let spell_slots_restored = sheet.spell_slots.has_any_slots();
    sheet.spell_slots.restore_all();
    sheet.death_saves.reset();

    let mut conditions_cleared = Vec::new();
    sheet.conditions.retain(|&c| {
        if matches!(
            c,
            Condition::Prone | Condition::Poisoned | Condition::Stunned | Condition::Unconscious
        ) {
            conditions_cleared.push(c);
            false
        } else {
            true
        }
    });

    RestReport {
        kind: RestKind::LongRest,
        hp_restored,
        hit_dice_spent: 0,
        hit_dice_recovered,
        spell_slots_restored,
        conditions_cleared,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HpGainMode {
    FixedAverage,
    Rolled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AbilityImprovement {
    SinglePlusTwo { ability: Ability },
    SplitPlusOne { first: Ability, second: Ability },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUpSpec {
    pub hp_mode: HpGainMode,
    pub subclass: Option<Subclass>,
    pub asi: Option<AbilityImprovement>,
    pub milestone_override: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUpReport {
    pub old_level: u8,
    pub new_level: u8,
    pub hp_gained: u16,
    pub new_max_hp: u16,
    pub new_proficiency_bonus: i8,
    pub subclass_selected: Option<Subclass>,
    pub asi_applied: Option<AbilityImprovement>,
}

pub fn can_level_up(sheet: &CharacterSheet) -> bool {
    if sheet.level >= MAX_CHARACTER_LEVEL {
        return false;
    }
    xp_threshold_for_level(sheet.level + 1)
        .map(|req| sheet.xp >= req)
        .unwrap_or(false)
}

pub fn apply_level_up(
    sheet: &mut CharacterSheet,
    spec: LevelUpSpec,
    roller: &mut DiceRoller,
) -> Result<LevelUpReport, CoreError> {
    if sheet.level >= MAX_CHARACTER_LEVEL {
        return Err(CoreError::MaxLevelReached(MAX_CHARACTER_LEVEL));
    }

    let next_level = sheet.level + 1;
    let required_xp = xp_threshold_for_level(next_level).ok_or(CoreError::InvalidLevel(next_level))?;
    if !spec.milestone_override && sheet.xp < required_xp {
        return Err(CoreError::InsufficientXp {
            current: sheet.xp,
            required: required_xp,
        });
    }

    // Validate Level 3 mandatory subclass matching class.
    let mut subclass_selected = None;
    if next_level == 3 {
        let sub = spec.subclass.ok_or(CoreError::SubclassRequired)?;
        if sub.parent_class() != sheet.class {
            return Err(CoreError::InvalidSubclassForClass {
                subclass: format!("{sub:?}"),
                class: format!("{:?}", sheet.class),
            });
        }
        subclass_selected = Some(sub);
    }

    // Validate Level 4 ASI (capped at 20).
    let mut asi_applied = None;
    let mut retroactive_con_hp: u16 = 0;
    if next_level == 4 {
        let asi = spec.asi.ok_or(CoreError::AsiRequired)?;
        let old_con_mod = sheet.ability_modifier(Ability::Constitution);
        let mut updated_abilities = sheet.abilities;

        match asi {
            AbilityImprovement::SinglePlusTwo { ability } => {
                let current = updated_abilities.get(ability);
                if current > 18 {
                    return Err(CoreError::InvalidAsi(format!(
                        "{ability:?} ({current}) cannot exceed 20 with +2"
                    )));
                }
                updated_abilities.set(ability, current + 2);
            }
            AbilityImprovement::SplitPlusOne { first, second } => {
                if first == second {
                    return Err(CoreError::InvalidAsi(
                        "SplitPlusOne requires two distinct abilities".into(),
                    ));
                }
                let a = updated_abilities.get(first);
                let b = updated_abilities.get(second);
                if a >= 20 || b >= 20 {
                    return Err(CoreError::InvalidAsi(
                        "Ability score cannot exceed 20".into(),
                    ));
                }
                updated_abilities.set(first, a + 1);
                updated_abilities.set(second, b + 1);
            }
        }

        let new_con_mod = updated_abilities.modifier(Ability::Constitution);
        if new_con_mod > old_con_mod {
            // 5e SRD: CON mod increase grants +1 HP retroactively for each previous level.
            retroactive_con_hp = ((new_con_mod - old_con_mod) as u16) * (sheet.level as u16);
        }

        sheet.abilities = updated_abilities;
        asi_applied = Some(asi);
    }

    let die_gain = match spec.hp_mode {
        HpGainMode::FixedAverage => sheet.class.hit_die().fixed_level_up_average() as i16,
        HpGainMode::Rolled => roller.roll_die(sheet.class.hit_die()) as i16,
    };
    let con_mod = sheet.ability_modifier(Ability::Constitution) as i16;
    let level_hp_gain = (die_gain + con_mod).max(1) as u16;
    let total_hp_gain = level_hp_gain + retroactive_con_hp;

    let old_level = sheet.level;
    sheet.level = next_level;
    if let Some(sub) = subclass_selected {
        sheet.subclass = Some(sub);
    }
    sheet.max_hp = sheet.max_hp.saturating_add(total_hp_gain);
    sheet.current_hp = sheet.current_hp.saturating_add(total_hp_gain).min(sheet.max_hp);
    sheet.hit_dice_total = next_level;
    sheet.hit_dice_remaining = (sheet.hit_dice_remaining + 1).min(sheet.hit_dice_total);
    sheet.spell_slots = SpellSlots::for_class_level(sheet.class, next_level);

    Ok(LevelUpReport {
        old_level,
        new_level: next_level,
        hp_gained: total_hp_gain,
        new_max_hp: sheet.max_hp,
        new_proficiency_bonus: sheet.proficiency_bonus(),
        subclass_selected,
        asi_applied,
    })
}
