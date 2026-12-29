use serde::{Deserialize, Serialize};
use std::str::FromStr;

use crate::character::{CharacterSheet, Class, Species, Subclass};
use crate::combat::Combatant;
use crate::cr_budget::{
    clamp_entity_stats, ChallengeRating, ClampedEntityStats, ProposedEntityStats,
};
use crate::difficulty::Difficulty;
use crate::visuals::{Biome, Item};
use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Monster,
    Npc,
    Boss,
    Companion,
}

impl EntityKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monster => "monster",
            Self::Npc => "npc",
            Self::Boss => "boss",
            Self::Companion => "companion",
        }
    }
}

impl FromStr for EntityKind {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "monster" => Ok(Self::Monster),
            "npc" => Ok(Self::Npc),
            "boss" => Ok(Self::Boss),
            "companion" => Ok(Self::Companion),
            other => Err(CoreError::SerializationError(format!(
                "unknown entity kind: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomEntity {
    pub id: String,
    pub name: String,
    pub kind: EntityKind,
    pub cr: ChallengeRating,
    pub ac: u8,
    pub max_hp: u16,
    pub attack_bonus: i8,
    pub dpr: u16,
    pub save_dc: u8,
    pub traits: Vec<String>,
    pub lore: String,
    pub biomes: Vec<Biome>,
    pub tags: Vec<String>,
    pub visual_hint: Option<String>,
    pub enabled_for_encounters: bool,
    pub source_campaign_id: Option<String>,
    pub created_at: i64,
}

impl CustomEntity {
    /// Creates a `CustomEntity` whose combat stats are strictly clamped to its SRD CR band.
    #[allow(clippy::too_many_arguments)]
    pub fn new_clamped(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: EntityKind,
        cr: ChallengeRating,
        proposed: ProposedEntityStats,
        traits: Vec<String>,
        lore: impl Into<String>,
        biomes: Vec<Biome>,
        tags: Vec<String>,
        visual_hint: Option<String>,
        enabled_for_encounters: bool,
        source_campaign_id: Option<String>,
        created_at: i64,
    ) -> (Self, ClampedEntityStats) {
        let clamped = clamp_entity_stats(cr, proposed);
        let entity = Self {
            id: id.into(),
            name: name.into(),
            kind,
            cr,
            ac: clamped.ac,
            max_hp: clamped.max_hp,
            attack_bonus: clamped.attack_bonus,
            dpr: clamped.dpr,
            save_dc: clamped.save_dc,
            traits,
            lore: lore.into(),
            biomes,
            tags,
            visual_hint,
            enabled_for_encounters,
            source_campaign_id,
            created_at,
        };
        (entity, clamped)
    }

    /// Re-clamps this entity's combat stats in place against its `ChallengeRating` band.
    pub fn clamp_in_place(&mut self) -> ClampedEntityStats {
        let clamped = clamp_entity_stats(
            self.cr,
            ProposedEntityStats {
                ac: self.ac,
                max_hp: self.max_hp,
                attack_bonus: self.attack_bonus,
                dpr: self.dpr,
                save_dc: self.save_dc,
            },
        );
        self.ac = clamped.ac;
        self.max_hp = clamped.max_hp;
        self.attack_bonus = clamped.attack_bonus;
        self.dpr = clamped.dpr;
        self.save_dc = clamped.save_dc;
        clamped
    }

    pub fn to_enemy_combatant(
        &self,
        combatant_id: impl Into<String>,
        initiative: i16,
        dex_score: u8,
        speed_ft: u16,
    ) -> Combatant {
        Combatant::new_enemy(
            combatant_id,
            self.name.clone(),
            initiative,
            dex_score,
            self.max_hp,
            self.ac,
            speed_ft,
            Some(self.cr),
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncounterPoolFilter {
    pub biome: Option<Biome>,
    pub max_cr: Option<ChallengeRating>,
    pub kind: Option<EntityKind>,
    pub enabled_only: bool,
}

impl EncounterPoolFilter {
    pub fn matches(&self, entity: &CustomEntity) -> bool {
        if self.enabled_only && !entity.enabled_for_encounters {
            return false;
        }
        if let Some(kind) = self.kind {
            if entity.kind != kind {
                return false;
            }
        }
        if let Some(max_cr) = self.max_cr {
            if entity.cr > max_cr {
                return false;
            }
        }
        if let Some(biome) = self.biome {
            if !entity.biomes.is_empty() && !entity.biomes.contains(&biome) {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldChronicle {
    pub id: String,
    pub campaign_id: String,
    pub campaign_title: String,
    pub difficulty: Difficulty,
    pub total_turns: u64,
    pub epilogue_markdown: String,
    pub continuity_seed_json: serde_json::Value,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyOutcome {
    Active,
    Retired,
    Fallen,
    Ascended,
}

impl LegacyOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Retired => "retired",
            Self::Fallen => "fallen",
            Self::Ascended => "ascended",
        }
    }
}

impl FromStr for LegacyOutcome {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "active" => Ok(Self::Active),
            "retired" => Ok(Self::Retired),
            "fallen" => Ok(Self::Fallen),
            "ascended" => Ok(Self::Ascended),
            other => Err(CoreError::SerializationError(format!(
                "unknown legacy outcome: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterLegacy {
    pub id: String,
    pub source_campaign_id: Option<String>,
    pub character_name: String,
    pub species: Species,
    pub class: Class,
    pub subclass: Option<Subclass>,
    pub final_level: u8,
    pub outcome: LegacyOutcome,
    pub deeds_summary: String,
    pub signature_items: Vec<Item>,
    pub sheet_snapshot: CharacterSheet,
    pub created_at: i64,
}

impl CharacterLegacy {
    pub fn from_sheet(
        id: impl Into<String>,
        source_campaign_id: Option<String>,
        sheet: &CharacterSheet,
        outcome: LegacyOutcome,
        deeds_summary: impl Into<String>,
        signature_items: Vec<Item>,
        created_at: i64,
    ) -> Self {
        Self {
            id: id.into(),
            source_campaign_id,
            character_name: sheet.name.clone(),
            species: sheet.species,
            class: sheet.class,
            subclass: sheet.subclass,
            final_level: sheet.level,
            outcome,
            deeds_summary: deeds_summary.into(),
            signature_items,
            sheet_snapshot: sheet.clone(),
            created_at,
        }
    }
}
