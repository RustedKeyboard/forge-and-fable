use serde::{Deserialize, Serialize};

use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Story,
    #[default]
    Adventurer,
    Heroic,
    Ironman,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DifficultyProfile {
    pub enemy_hp_mult: f32,
    pub enemy_damage_mult: f32,
    pub dc_offset: i8,
    pub loot_mult: f32,
    pub short_rest_heal_mult: f32,
    pub allow_rewind: bool,
    pub allow_regenerate: bool,
    pub permadeath: bool,
    pub death_save_dc: u8,
    pub framing_note: &'static str,
}

impl Difficulty {
    pub const fn profile(self) -> DifficultyProfile {
        match self {
            Difficulty::Story => DifficultyProfile {
                enemy_hp_mult: 0.75,
                enemy_damage_mult: 0.75,
                dc_offset: -2,
                loot_mult: 1.25,
                short_rest_heal_mult: 1.25,
                allow_rewind: true,
                allow_regenerate: true,
                permadeath: false,
                death_save_dc: 8,
                framing_note: "Forgiving heroic pacing; telegraph dangers clearly and favor dramatic momentum over attrition.",
            },
            Difficulty::Adventurer => DifficultyProfile {
                enemy_hp_mult: 1.0,
                enemy_damage_mult: 1.0,
                dc_offset: 0,
                loot_mult: 1.0,
                short_rest_heal_mult: 1.0,
                allow_rewind: true,
                allow_regenerate: true,
                permadeath: false,
                death_save_dc: 10,
                framing_note: "Standard 5e SRD stakes; play monsters smart but fair and honor dice outcomes.",
            },
            Difficulty::Heroic => DifficultyProfile {
                enemy_hp_mult: 1.25,
                enemy_damage_mult: 1.25,
                dc_offset: 1,
                loot_mult: 1.15,
                short_rest_heal_mult: 1.0,
                allow_rewind: true,
                allow_regenerate: true,
                permadeath: false,
                death_save_dc: 11,
                framing_note: "High-stakes tactical encounters; enemies exploit positioning and mistakes.",
            },
            Difficulty::Ironman => DifficultyProfile {
                enemy_hp_mult: 1.25,
                enemy_damage_mult: 1.25,
                dc_offset: 1,
                loot_mult: 1.25,
                short_rest_heal_mult: 0.85,
                allow_rewind: false,
                allow_regenerate: false,
                permadeath: true,
                death_save_dc: 11,
                framing_note: "Unforgiving Ironman stakes with permanent consequences; never soften peril or hand-wave lethal threats.",
            },
        }
    }

    pub fn effective_dc(self, base_dc: u8) -> u8 {
        let adjusted = base_dc as i16 + self.profile().dc_offset as i16;
        adjusted.clamp(1, 30) as u8
    }

    pub fn scale_enemy_hp(self, base_hp: u16) -> u16 {
        let scaled = (base_hp as f32 * self.profile().enemy_hp_mult).round();
        (scaled as u16).max(1)
    }

    pub fn scale_enemy_damage(self, base_damage: u16) -> u16 {
        if base_damage == 0 {
            return 0;
        }
        let scaled = (base_damage as f32 * self.profile().enemy_damage_mult).round();
        (scaled as u16).max(1)
    }

    pub fn scale_loot(self, base_gold: u32) -> u32 {
        (base_gold as f32 * self.profile().loot_mult).round() as u32
    }

    pub fn ensure_rewind_allowed(self) -> Result<(), CoreError> {
        if self.profile().allow_rewind {
            Ok(())
        } else {
            Err(CoreError::IronmanLocked("rewind"))
        }
    }

    pub fn ensure_regenerate_allowed(self) -> Result<(), CoreError> {
        if self.profile().allow_regenerate {
            Ok(())
        } else {
            Err(CoreError::IronmanLocked("regenerate"))
        }
    }
}
