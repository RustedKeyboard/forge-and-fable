use serde::{Deserialize, Serialize};

use crate::difficulty::Difficulty;
use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeRating {
    Cr0,
    Cr1_8,
    Cr1_4,
    Cr1_2,
    Cr1,
    Cr2,
    Cr3,
    Cr4,
    Cr5,
    Cr6,
    Cr7,
    Cr8,
    Cr9,
    Cr10,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrStatBand {
    pub ac_min: u8,
    pub ac_max: u8,
    pub hp_min: u16,
    pub hp_max: u16,
    pub attack_bonus_min: i8,
    pub attack_bonus_max: i8,
    pub dpr_min: u16,
    pub dpr_max: u16,
    pub save_dc_min: u8,
    pub save_dc_max: u8,
}

impl ChallengeRating {
    pub const fn xp(self) -> u32 {
        match self {
            ChallengeRating::Cr0 => 10,
            ChallengeRating::Cr1_8 => 25,
            ChallengeRating::Cr1_4 => 50,
            ChallengeRating::Cr1_2 => 100,
            ChallengeRating::Cr1 => 200,
            ChallengeRating::Cr2 => 450,
            ChallengeRating::Cr3 => 700,
            ChallengeRating::Cr4 => 1_100,
            ChallengeRating::Cr5 => 1_800,
            ChallengeRating::Cr6 => 2_300,
            ChallengeRating::Cr7 => 2_900,
            ChallengeRating::Cr8 => 3_900,
            ChallengeRating::Cr9 => 5_000,
            ChallengeRating::Cr10 => 5_900,
        }
    }

    pub const fn as_f32(self) -> f32 {
        match self {
            ChallengeRating::Cr0 => 0.0,
            ChallengeRating::Cr1_8 => 0.125,
            ChallengeRating::Cr1_4 => 0.25,
            ChallengeRating::Cr1_2 => 0.5,
            ChallengeRating::Cr1 => 1.0,
            ChallengeRating::Cr2 => 2.0,
            ChallengeRating::Cr3 => 3.0,
            ChallengeRating::Cr4 => 4.0,
            ChallengeRating::Cr5 => 5.0,
            ChallengeRating::Cr6 => 6.0,
            ChallengeRating::Cr7 => 7.0,
            ChallengeRating::Cr8 => 8.0,
            ChallengeRating::Cr9 => 9.0,
            ChallengeRating::Cr10 => 10.0,
        }
    }

    /// Expected 5e SRD monster statistics band used to clamp custom/LLM-generated entities.
    pub const fn stat_band(self) -> CrStatBand {
        match self {
            ChallengeRating::Cr0 => CrStatBand {
                ac_min: 10, ac_max: 13, hp_min: 1, hp_max: 6,
                attack_bonus_min: 0, attack_bonus_max: 3, dpr_min: 0, dpr_max: 2,
                save_dc_min: 10, save_dc_max: 13,
            },
            ChallengeRating::Cr1_8 => CrStatBand {
                ac_min: 11, ac_max: 13, hp_min: 7, hp_max: 35,
                attack_bonus_min: 2, attack_bonus_max: 4, dpr_min: 2, dpr_max: 4,
                save_dc_min: 10, save_dc_max: 13,
            },
            ChallengeRating::Cr1_4 => CrStatBand {
                ac_min: 11, ac_max: 14, hp_min: 15, hp_max: 49,
                attack_bonus_min: 2, attack_bonus_max: 4, dpr_min: 4, dpr_max: 6,
                save_dc_min: 11, save_dc_max: 13,
            },
            ChallengeRating::Cr1_2 => CrStatBand {
                ac_min: 12, ac_max: 14, hp_min: 25, hp_max: 70,
                attack_bonus_min: 3, attack_bonus_max: 5, dpr_min: 6, dpr_max: 9,
                save_dc_min: 11, save_dc_max: 13,
            },
            ChallengeRating::Cr1 => CrStatBand {
                ac_min: 12, ac_max: 15, hp_min: 35, hp_max: 85,
                attack_bonus_min: 3, attack_bonus_max: 5, dpr_min: 9, dpr_max: 14,
                save_dc_min: 12, save_dc_max: 13,
            },
            ChallengeRating::Cr2 => CrStatBand {
                ac_min: 12, ac_max: 15, hp_min: 55, hp_max: 100,
                attack_bonus_min: 3, attack_bonus_max: 5, dpr_min: 15, dpr_max: 20,
                save_dc_min: 12, save_dc_max: 14,
            },
            ChallengeRating::Cr3 => CrStatBand {
                ac_min: 13, ac_max: 16, hp_min: 70, hp_max: 115,
                attack_bonus_min: 4, attack_bonus_max: 6, dpr_min: 21, dpr_max: 26,
                save_dc_min: 12, save_dc_max: 14,
            },
            ChallengeRating::Cr4 => CrStatBand {
                ac_min: 13, ac_max: 16, hp_min: 85, hp_max: 130,
                attack_bonus_min: 4, attack_bonus_max: 6, dpr_min: 27, dpr_max: 32,
                save_dc_min: 13, save_dc_max: 15,
            },
            ChallengeRating::Cr5 => CrStatBand {
                ac_min: 14, ac_max: 17, hp_min: 100, hp_max: 145,
                attack_bonus_min: 5, attack_bonus_max: 7, dpr_min: 33, dpr_max: 38,
                save_dc_min: 13, save_dc_max: 15,
            },
            ChallengeRating::Cr6 => CrStatBand {
                ac_min: 14, ac_max: 17, hp_min: 115, hp_max: 160,
                attack_bonus_min: 5, attack_bonus_max: 7, dpr_min: 39, dpr_max: 44,
                save_dc_min: 14, save_dc_max: 16,
            },
            ChallengeRating::Cr7 => CrStatBand {
                ac_min: 15, ac_max: 17, hp_min: 130, hp_max: 175,
                attack_bonus_min: 6, attack_bonus_max: 8, dpr_min: 45, dpr_max: 50,
                save_dc_min: 14, save_dc_max: 16,
            },
            ChallengeRating::Cr8 => CrStatBand {
                ac_min: 15, ac_max: 18, hp_min: 145, hp_max: 190,
                attack_bonus_min: 6, attack_bonus_max: 8, dpr_min: 51, dpr_max: 56,
                save_dc_min: 15, save_dc_max: 17,
            },
            ChallengeRating::Cr9 => CrStatBand {
                ac_min: 15, ac_max: 18, hp_min: 160, hp_max: 205,
                attack_bonus_min: 6, attack_bonus_max: 8, dpr_min: 57, dpr_max: 62,
                save_dc_min: 15, save_dc_max: 17,
            },
            ChallengeRating::Cr10 => CrStatBand {
                ac_min: 16, ac_max: 19, hp_min: 175, hp_max: 220,
                attack_bonus_min: 7, attack_bonus_max: 9, dpr_min: 63, dpr_max: 68,
                save_dc_min: 16, save_dc_max: 18,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncounterTier {
    Trivial,
    Easy,
    Medium,
    Hard,
    Deadly,
    OverBudget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncounterEvaluation {
    pub raw_xp: u32,
    pub count_multiplier: f32,
    pub adjusted_xp: u32,
    pub tier: EncounterTier,
    pub within_budget: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrBudget {
    pub party_size: usize,
    pub easy_xp: u32,
    pub medium_xp: u32,
    pub hard_xp: u32,
    pub deadly_xp: u32,
    pub difficulty: Difficulty,
}

impl CrBudget {
    /// Computes SRD encounter XP thresholds for a party of Levels 1–5.
    pub fn for_party(party_levels: &[u8], difficulty: Difficulty) -> Result<Self, CoreError> {
        if party_levels.is_empty() {
            return Err(CoreError::EmptyParty);
        }

        let mut easy = 0u32;
        let mut medium = 0u32;
        let mut hard = 0u32;
        let mut deadly = 0u32;

        for &level in party_levels {
            let (e, m, h, d) = match level {
                1 => (25, 50, 75, 100),
                2 => (50, 100, 150, 200),
                3 => (75, 150, 225, 400),
                4 => (125, 250, 375, 500),
                5 => (250, 500, 750, 1_100),
                other => return Err(CoreError::InvalidLevel(other)),
            };
            easy += e;
            medium += m;
            hard += h;
            deadly += d;
        }

        // Scale the acceptable party budget slightly based on chosen Difficulty.
        let budget_scale = match difficulty {
            Difficulty::Story => 0.85f32,
            Difficulty::Adventurer => 1.0,
            Difficulty::Heroic => 1.15,
            Difficulty::Ironman => 1.15,
        };

        Ok(Self {
            party_size: party_levels.len(),
            easy_xp: (easy as f32 * budget_scale).round() as u32,
            medium_xp: (medium as f32 * budget_scale).round() as u32,
            hard_xp: (hard as f32 * budget_scale).round() as u32,
            deadly_xp: (deadly as f32 * budget_scale).round() as u32,
            difficulty,
        })
    }

    pub fn evaluate_encounter(&self, enemy_crs: &[ChallengeRating]) -> EncounterEvaluation {
        let raw_xp: u32 = enemy_crs.iter().map(|cr| cr.xp()).sum();
        let count_multiplier = encounter_count_multiplier(enemy_crs.len(), self.party_size);
        let adjusted_xp = (raw_xp as f32 * count_multiplier).round() as u32;

        let over_budget_cap = (self.deadly_xp as f32 * 1.5).round() as u32;
        let tier = if adjusted_xp < self.easy_xp {
            EncounterTier::Trivial
        } else if adjusted_xp < self.medium_xp {
            EncounterTier::Easy
        } else if adjusted_xp < self.hard_xp {
            EncounterTier::Medium
        } else if adjusted_xp < self.deadly_xp {
            EncounterTier::Hard
        } else if adjusted_xp <= over_budget_cap {
            EncounterTier::Deadly
        } else {
            EncounterTier::OverBudget
        };

        EncounterEvaluation {
            raw_xp,
            count_multiplier,
            adjusted_xp,
            tier,
            within_budget: tier != EncounterTier::OverBudget,
        }
    }
}

fn encounter_count_multiplier(enemy_count: usize, party_size: usize) -> f32 {
    let tiers: [f32; 7] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0];
    let base_idx: isize = match enemy_count {
        0 | 1 => 1,
        2 => 2,
        3..=6 => 3,
        7..=10 => 4,
        11..=14 => 5,
        _ => 6,
    };
    let adjusted_idx = if party_size < 3 {
        (base_idx + 1).clamp(0, (tiers.len() - 1) as isize)
    } else if party_size >= 6 {
        (base_idx - 1).clamp(0, (tiers.len() - 1) as isize)
    } else {
        base_idx
    };
    tiers[adjusted_idx as usize]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedEntityStats {
    pub ac: u8,
    pub max_hp: u16,
    pub attack_bonus: i8,
    pub dpr: u16,
    pub save_dc: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClampedEntityStats {
    pub ac: u8,
    pub max_hp: u16,
    pub attack_bonus: i8,
    pub dpr: u16,
    pub save_dc: u8,
    pub was_clamped: bool,
    pub clamped_fields: Vec<String>,
}

/// Clamps proposed stats (e.g., from LLM entity forge) strictly inside the SRD CR band.
pub fn clamp_entity_stats(
    cr: ChallengeRating,
    proposed: ProposedEntityStats,
) -> ClampedEntityStats {
    let band = cr.stat_band();
    let mut clamped_fields = Vec::new();

    let ac = proposed.ac.clamp(band.ac_min, band.ac_max);
    if ac != proposed.ac {
        clamped_fields.push("ac".to_string());
    }

    let max_hp = proposed.max_hp.clamp(band.hp_min, band.hp_max);
    if max_hp != proposed.max_hp {
        clamped_fields.push("max_hp".to_string());
    }

    let attack_bonus = proposed
        .attack_bonus
        .clamp(band.attack_bonus_min, band.attack_bonus_max);
    if attack_bonus != proposed.attack_bonus {
        clamped_fields.push("attack_bonus".to_string());
    }

    let dpr = proposed.dpr.clamp(band.dpr_min, band.dpr_max);
    if dpr != proposed.dpr {
        clamped_fields.push("dpr".to_string());
    }

    let save_dc = proposed.save_dc.clamp(band.save_dc_min, band.save_dc_max);
    if save_dc != proposed.save_dc {
        clamped_fields.push("save_dc".to_string());
    }

    ClampedEntityStats {
        ac,
        max_hp,
        attack_bonus,
        dpr,
        save_dc,
        was_clamped: !clamped_fields.is_empty(),
        clamped_fields,
    }
}
