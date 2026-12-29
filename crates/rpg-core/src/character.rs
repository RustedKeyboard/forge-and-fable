use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::conditions::Condition;
use crate::dice::Die;
use crate::visuals::{ArmorCategory, Item, ItemKind, WeaponData};
use crate::CoreError;

pub const MAX_CHARACTER_LEVEL: u8 = 5;
pub const STANDARD_ARRAY: [u8; 6] = [15, 14, 13, 12, 10, 8];
pub const POINT_BUY_BUDGET: u16 = 27;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ability {
    Strength,
    Dexterity,
    Constitution,
    Intelligence,
    Wisdom,
    Charisma,
}

impl Ability {
    pub const ALL: [Ability; 6] = [
        Ability::Strength,
        Ability::Dexterity,
        Ability::Constitution,
        Ability::Intelligence,
        Ability::Wisdom,
        Ability::Charisma,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityScores {
    pub strength: u8,
    pub dexterity: u8,
    pub constitution: u8,
    pub intelligence: u8,
    pub wisdom: u8,
    pub charisma: u8,
}

impl AbilityScores {
    pub const fn new(
        strength: u8,
        dexterity: u8,
        constitution: u8,
        intelligence: u8,
        wisdom: u8,
        charisma: u8,
    ) -> Self {
        Self {
            strength,
            dexterity,
            constitution,
            intelligence,
            wisdom,
            charisma,
        }
    }

    pub const fn get(self, ability: Ability) -> u8 {
        match ability {
            Ability::Strength => self.strength,
            Ability::Dexterity => self.dexterity,
            Ability::Constitution => self.constitution,
            Ability::Intelligence => self.intelligence,
            Ability::Wisdom => self.wisdom,
            Ability::Charisma => self.charisma,
        }
    }

    pub fn set(&mut self, ability: Ability, value: u8) {
        match ability {
            Ability::Strength => self.strength = value,
            Ability::Dexterity => self.dexterity = value,
            Ability::Constitution => self.constitution = value,
            Ability::Intelligence => self.intelligence = value,
            Ability::Wisdom => self.wisdom = value,
            Ability::Charisma => self.charisma = value,
        }
    }

    pub const fn as_array(self) -> [u8; 6] {
        [
            self.strength,
            self.dexterity,
            self.constitution,
            self.intelligence,
            self.wisdom,
            self.charisma,
        ]
    }

    pub const fn modifier(self, ability: Ability) -> i8 {
        ability_modifier(self.get(ability))
    }
}

pub const fn ability_modifier(score: u8) -> i8 {
    ((score as i16) - 10).div_euclid(2) as i8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbilityMethod {
    StandardArray,
    PointBuy,
    Roll4d6DropLowest,
}

pub const fn point_buy_cost(score: u8) -> Option<u16> {
    match score {
        8 => Some(0),
        9 => Some(1),
        10 => Some(2),
        11 => Some(3),
        12 => Some(4),
        13 => Some(5),
        14 => Some(7),
        15 => Some(9),
        _ => None,
    }
}

pub fn validate_ability_scores(
    scores: AbilityScores,
    method: AbilityMethod,
) -> Result<(), CoreError> {
    match method {
        AbilityMethod::StandardArray => {
            let mut provided = scores.as_array();
            let mut expected = STANDARD_ARRAY;
            provided.sort_unstable();
            expected.sort_unstable();
            if provided != expected {
                return Err(CoreError::InvalidAbilityScores(
                    "Standard Array requires exact scores [15, 14, 13, 12, 10, 8]".into(),
                ));
            }
            Ok(())
        }
        AbilityMethod::PointBuy => {
            let mut spent = 0u16;
            for ability in Ability::ALL {
                let value = scores.get(ability);
                let cost = point_buy_cost(value).ok_or_else(|| CoreError::AbilityOutOfRange {
                    ability: format!("{ability:?}"),
                    value,
                    min: 8,
                    max: 15,
                })?;
                spent += cost;
            }
            if spent > POINT_BUY_BUDGET {
                return Err(CoreError::InvalidPointBuy {
                    spent,
                    budget: POINT_BUY_BUDGET,
                });
            }
            Ok(())
        }
        AbilityMethod::Roll4d6DropLowest => {
            for ability in Ability::ALL {
                let value = scores.get(ability);
                if !(3..=18).contains(&value) {
                    return Err(CoreError::AbilityOutOfRange {
                        ability: format!("{ability:?}"),
                        value,
                        min: 3,
                        max: 18,
                    });
                }
            }
            Ok(())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skill {
    Acrobatics,
    AnimalHandling,
    Arcana,
    Athletics,
    Deception,
    History,
    Insight,
    Intimidation,
    Investigation,
    Medicine,
    Nature,
    Perception,
    Performance,
    Persuasion,
    Religion,
    SleightOfHand,
    Stealth,
    Survival,
}

impl Skill {
    pub const fn governing_ability(self) -> Ability {
        match self {
            Skill::Athletics => Ability::Strength,
            Skill::Acrobatics | Skill::SleightOfHand | Skill::Stealth => Ability::Dexterity,
            Skill::Arcana
            | Skill::History
            | Skill::Investigation
            | Skill::Nature
            | Skill::Religion => Ability::Intelligence,
            Skill::AnimalHandling
            | Skill::Insight
            | Skill::Medicine
            | Skill::Perception
            | Skill::Survival => Ability::Wisdom,
            Skill::Deception | Skill::Intimidation | Skill::Performance | Skill::Persuasion => {
                Ability::Charisma
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Species {
    Human,
    Elf,
    Dwarf,
    Halfling,
    Dragonborn,
    Gnome,
    HalfElf,
    HalfOrc,
    Tiefling,
}

impl Species {
    pub const fn base_speed_ft(self) -> u16 {
        match self {
            Species::Dwarf | Species::Halfling | Species::Gnome => 25,
            Species::Human
            | Species::Elf
            | Species::Dragonborn
            | Species::HalfElf
            | Species::HalfOrc
            | Species::Tiefling => 30,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellcastingKind {
    None,
    Full,
    Half,
    Pact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Barbarian,
    Bard,
    Cleric,
    Druid,
    Fighter,
    Monk,
    Paladin,
    Ranger,
    Rogue,
    Sorcerer,
    Warlock,
    Wizard,
}

impl Class {
    pub const fn hit_die(self) -> Die {
        match self {
            Class::Barbarian => Die::D12,
            Class::Fighter | Class::Paladin | Class::Ranger => Die::D10,
            Class::Bard
            | Class::Cleric
            | Class::Druid
            | Class::Monk
            | Class::Rogue
            | Class::Warlock => Die::D8,
            Class::Sorcerer | Class::Wizard => Die::D6,
        }
    }

    pub const fn saving_throw_proficiencies(self) -> [Ability; 2] {
        match self {
            Class::Barbarian | Class::Fighter => [Ability::Strength, Ability::Constitution],
            Class::Bard => [Ability::Dexterity, Ability::Charisma],
            Class::Cleric | Class::Paladin | Class::Warlock => [Ability::Wisdom, Ability::Charisma],
            Class::Druid | Class::Wizard => [Ability::Intelligence, Ability::Wisdom],
            Class::Monk | Class::Ranger => [Ability::Strength, Ability::Dexterity],
            Class::Rogue => [Ability::Dexterity, Ability::Intelligence],
            Class::Sorcerer => [Ability::Constitution, Ability::Charisma],
        }
    }

    pub const fn spellcasting_kind(self) -> SpellcastingKind {
        match self {
            Class::Bard | Class::Cleric | Class::Druid | Class::Sorcerer | Class::Wizard => {
                SpellcastingKind::Full
            }
            Class::Paladin | Class::Ranger => SpellcastingKind::Half,
            Class::Warlock => SpellcastingKind::Pact,
            Class::Barbarian | Class::Fighter | Class::Monk | Class::Rogue => {
                SpellcastingKind::None
            }
        }
    }

    pub const fn spellcasting_ability(self) -> Option<Ability> {
        match self {
            Class::Wizard => Some(Ability::Intelligence),
            Class::Cleric | Class::Druid | Class::Ranger => Some(Ability::Wisdom),
            Class::Bard | Class::Paladin | Class::Sorcerer | Class::Warlock => {
                Some(Ability::Charisma)
            }
            Class::Barbarian | Class::Fighter | Class::Monk | Class::Rogue => None,
        }
    }
}

/// Canonical 5e SRD Level-3 subclasses (CC-BY-4.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subclass {
    Berserker,
    CollegeOfLore,
    LifeDomain,
    CircleOfTheLand,
    Champion,
    WayOfTheOpenHand,
    OathOfDevotion,
    Hunter,
    Thief,
    DraconicBloodline,
    TheFiend,
    SchoolOfEvocation,
}

impl Subclass {
    pub const fn parent_class(self) -> Class {
        match self {
            Subclass::Berserker => Class::Barbarian,
            Subclass::CollegeOfLore => Class::Bard,
            Subclass::LifeDomain => Class::Cleric,
            Subclass::CircleOfTheLand => Class::Druid,
            Subclass::Champion => Class::Fighter,
            Subclass::WayOfTheOpenHand => Class::Monk,
            Subclass::OathOfDevotion => Class::Paladin,
            Subclass::Hunter => Class::Ranger,
            Subclass::Thief => Class::Rogue,
            Subclass::DraconicBloodline => Class::Sorcerer,
            Subclass::TheFiend => Class::Warlock,
            Subclass::SchoolOfEvocation => Class::Wizard,
        }
    }
}

/// Spell slot tracker for character levels 1–5 (spell levels 1, 2, 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpellSlots {
    pub max: [u8; 3],
    pub current: [u8; 3],
}

impl SpellSlots {
    pub const fn for_class_level(class: Class, level: u8) -> Self {
        let max = match class.spellcasting_kind() {
            SpellcastingKind::None => [0, 0, 0],
            SpellcastingKind::Full => match level {
                1 => [2, 0, 0],
                2 => [3, 0, 0],
                3 => [4, 2, 0],
                4 => [4, 3, 0],
                5 => [4, 3, 2],
                _ => [0, 0, 0],
            },
            SpellcastingKind::Half => match level {
                1 => [0, 0, 0],
                2 => [2, 0, 0],
                3 => [3, 0, 0],
                4 => [3, 0, 0],
                5 => [4, 2, 0],
                _ => [0, 0, 0],
            },
            SpellcastingKind::Pact => match level {
                1 => [1, 0, 0],
                2 => [2, 0, 0],
                3 | 4 => [0, 2, 0],
                5 => [0, 0, 2],
                _ => [0, 0, 0],
            },
        };
        Self { max, current: max }
    }

    pub fn spend(&mut self, spell_level: u8) -> bool {
        if !(1..=3).contains(&spell_level) {
            return false;
        }
        let idx = (spell_level - 1) as usize;
        if self.current[idx] > 0 {
            self.current[idx] -= 1;
            true
        } else {
            false
        }
    }

    pub fn restore_all(&mut self) {
        self.current = self.max;
    }

    pub fn has_any_slots(&self) -> bool {
        self.max.iter().any(|&n| n > 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeathSaves {
    pub successes: u8,
    pub failures: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeathSaveOutcome {
    Pending,
    RegainedOneHp,
    Stabilized,
    Dead,
}

impl DeathSaves {
    pub fn record_roll(&mut self, d20_roll: u16, dc: u8) -> DeathSaveOutcome {
        if d20_roll == 20 {
            self.reset();
            return DeathSaveOutcome::RegainedOneHp;
        }
        if d20_roll == 1 {
            self.failures = self.failures.saturating_add(2).min(3);
        } else if d20_roll >= dc as u16 {
            self.successes = self.successes.saturating_add(1).min(3);
        } else {
            self.failures = self.failures.saturating_add(1).min(3);
        }

        if self.failures >= 3 {
            DeathSaveOutcome::Dead
        } else if self.successes >= 3 {
            DeathSaveOutcome::Stabilized
        } else {
            DeathSaveOutcome::Pending
        }
    }

    pub fn reset(&mut self) {
        self.successes = 0;
        self.failures = 0;
    }
}

pub const fn proficiency_bonus(level: u8) -> i8 {
    match level {
        1..=4 => 2,
        5 => 3,
        _ => 2,
    }
}

pub const fn xp_threshold_for_level(level: u8) -> Option<u32> {
    match level {
        1 => Some(0),
        2 => Some(300),
        3 => Some(900),
        4 => Some(2_700),
        5 => Some(6_500),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterSheet {
    pub id: String,
    pub name: String,
    pub species: Species,
    pub class: Class,
    pub subclass: Option<Subclass>,
    pub background: String,
    pub level: u8,
    pub xp: u32,
    pub ability_method: AbilityMethod,
    pub abilities: AbilityScores,
    pub skill_proficiencies: BTreeSet<Skill>,
    pub save_proficiencies: BTreeSet<Ability>,
    pub max_hp: u16,
    pub current_hp: u16,
    pub temp_hp: u16,
    pub hit_dice_total: u8,
    pub hit_dice_remaining: u8,
    pub speed_ft: u16,
    pub spell_slots: SpellSlots,
    pub death_saves: DeathSaves,
    pub conditions: Vec<Condition>,
    pub gold: u32,
    pub equipped_weapon_id: Option<String>,
    pub equipped_armor_id: Option<String>,
    pub equipped_shield_id: Option<String>,
    pub inventory: Vec<Item>,
}

impl CharacterSheet {
    #[allow(clippy::too_many_arguments)]
    pub fn new_level_1(
        id: impl Into<String>,
        name: impl Into<String>,
        species: Species,
        class: Class,
        background: impl Into<String>,
        ability_method: AbilityMethod,
        abilities: AbilityScores,
        skill_proficiencies: BTreeSet<Skill>,
    ) -> Result<Self, CoreError> {
        validate_ability_scores(abilities, ability_method)?;

        let con_mod = abilities.modifier(Ability::Constitution) as i16;
        let max_hp = (class.hit_die().sides() as i16 + con_mod).max(1) as u16;
        let save_proficiencies = class.saving_throw_proficiencies().into_iter().collect();
        let spell_slots = SpellSlots::for_class_level(class, 1);

        Ok(Self {
            id: id.into(),
            name: name.into(),
            species,
            class,
            subclass: None,
            background: background.into(),
            level: 1,
            xp: 0,
            ability_method,
            abilities,
            skill_proficiencies,
            save_proficiencies,
            max_hp,
            current_hp: max_hp,
            temp_hp: 0,
            hit_dice_total: 1,
            hit_dice_remaining: 1,
            speed_ft: species.base_speed_ft(),
            spell_slots,
            death_saves: DeathSaves::default(),
            conditions: Vec::new(),
            gold: 15,
            equipped_weapon_id: None,
            equipped_armor_id: None,
            equipped_shield_id: None,
            inventory: Vec::new(),
        })
    }

    pub const fn proficiency_bonus(&self) -> i8 {
        proficiency_bonus(self.level)
    }

    pub const fn ability_modifier(&self, ability: Ability) -> i8 {
        self.abilities.modifier(ability)
    }

    pub fn skill_modifier(&self, skill: Skill) -> i8 {
        let base = self.ability_modifier(skill.governing_ability());
        if self.skill_proficiencies.contains(&skill) {
            base + self.proficiency_bonus()
        } else {
            base
        }
    }

    pub fn saving_throw_modifier(&self, ability: Ability) -> i8 {
        let base = self.ability_modifier(ability);
        if self.save_proficiencies.contains(&ability) {
            base + self.proficiency_bonus()
        } else {
            base
        }
    }

    pub const fn initiative_modifier(&self) -> i8 {
        self.ability_modifier(Ability::Dexterity)
    }

    pub fn find_item(&self, item_id: &str) -> Option<&Item> {
        self.inventory.iter().find(|item| item.id == item_id)
    }

    /// Computes authoritative 5e SRD Armor Class from equipped armor, shield, and class features.
    pub fn armor_class(&self) -> u8 {
        let dex_mod = self.ability_modifier(Ability::Dexterity) as i16;

        let equipped_armor = self
            .equipped_armor_id
            .as_deref()
            .and_then(|id| self.find_item(id))
            .and_then(|item| match &item.kind {
                ItemKind::Armor(a) if a.category != ArmorCategory::Shield => Some(a),
                _ => None,
            });

        let equipped_shield = self
            .equipped_shield_id
            .as_deref()
            .and_then(|id| self.find_item(id))
            .and_then(|item| match &item.kind {
                ItemKind::Armor(a) if a.category == ArmorCategory::Shield => Some(a),
                _ => None,
            });

        let base_ac: i16 = if let Some(armor) = equipped_armor {
            let dex_contribution = match armor.category {
                ArmorCategory::Light => dex_mod,
                ArmorCategory::Medium => dex_mod.min(2),
                ArmorCategory::Heavy | ArmorCategory::Shield => 0,
            };
            armor.base_ac as i16 + dex_contribution + armor.magic_bonus as i16
        } else {
            // Unarmored AC (including Barbarian / Monk Unarmored Defense)
            let standard = 10 + dex_mod;
            match self.class {
                Class::Barbarian => {
                    let con_mod = self.ability_modifier(Ability::Constitution) as i16;
                    standard.max(10 + dex_mod + con_mod)
                }
                Class::Monk if equipped_shield.is_none() => {
                    let wis_mod = self.ability_modifier(Ability::Wisdom) as i16;
                    standard.max(10 + dex_mod + wis_mod)
                }
                _ => standard,
            }
        };

        let shield_bonus: i16 = equipped_shield
            .map(|s| s.base_ac as i16 + s.magic_bonus as i16)
            .unwrap_or(0);

        (base_ac + shield_bonus).clamp(1, 35) as u8
    }

    pub fn spell_save_dc(&self) -> Option<u8> {
        let ability = self.class.spellcasting_ability()?;
        let dc = 8 + self.proficiency_bonus() as i16 + self.ability_modifier(ability) as i16;
        Some(dc.clamp(1, 30) as u8)
    }

    pub fn spell_attack_bonus(&self) -> Option<i8> {
        let ability = self.class.spellcasting_ability()?;
        Some(self.proficiency_bonus() + self.ability_modifier(ability))
    }

    pub fn weapon_attack_bonus(&self, weapon: &WeaponData, proficient: bool) -> i8 {
        let str_mod = self.ability_modifier(Ability::Strength);
        let dex_mod = self.ability_modifier(Ability::Dexterity);
        let ability_mod = if weapon.ranged {
            dex_mod
        } else if weapon.finesse {
            str_mod.max(dex_mod)
        } else {
            str_mod
        };
        let prof = if proficient {
            self.proficiency_bonus()
        } else {
            0
        };
        ability_mod + prof + weapon.magic_bonus
    }

    pub fn xp_for_next_level(&self) -> Option<u32> {
        if self.level >= MAX_CHARACTER_LEVEL {
            None
        } else {
            xp_threshold_for_level(self.level + 1)
        }
    }
}
