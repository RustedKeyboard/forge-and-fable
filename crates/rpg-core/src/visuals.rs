use serde::{Deserialize, Serialize};

use crate::dice::DiceExpr;

/// Reusable offline biome backdrop plates (`{{ALLOWED_BIOMES}}` in system prompt).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Biome {
    #[default]
    Tavern,
    Village,
    Forest,
    Dungeon,
    Cavern,
    Ruins,
    Swamp,
    Mountain,
    Plains,
    Castle,
    Crypt,
    Coast,
}

impl Biome {
    pub const ALL: &'static [Biome] = &[
        Biome::Tavern,
        Biome::Village,
        Biome::Forest,
        Biome::Dungeon,
        Biome::Cavern,
        Biome::Ruins,
        Biome::Swamp,
        Biome::Mountain,
        Biome::Plains,
        Biome::Castle,
        Biome::Crypt,
        Biome::Coast,
    ];

    pub const fn as_snake_case(self) -> &'static str {
        match self {
            Biome::Tavern => "tavern",
            Biome::Village => "village",
            Biome::Forest => "forest",
            Biome::Dungeon => "dungeon",
            Biome::Cavern => "cavern",
            Biome::Ruins => "ruins",
            Biome::Swamp => "swamp",
            Biome::Mountain => "mountain",
            Biome::Plains => "plains",
            Biome::Castle => "castle",
            Biome::Crypt => "crypt",
            Biome::Coast => "coast",
        }
    }

    pub fn prompt_enum_list() -> String {
        Self::ALL
            .iter()
            .map(|b| b.as_snake_case())
            .collect::<Vec<_>>()
            .join(" | ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeOfDay {
    Dawn,
    #[default]
    Day,
    Sunset,
    Night,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    #[default]
    Clear,
    Fog,
    Rain,
    Storm,
    Snow,
    Embers,
    Dust,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lighting {
    #[default]
    Daylight,
    TorchlightFlicker,
    Moonlight,
    ArcaneGlow,
    PitchDark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    #[default]
    Calm,
    Mysterious,
    Tense,
    Combat,
    Triumphant,
    Grim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCue {
    #[default]
    None,
    DiceClatter,
    SwordClash,
    SpellCast,
    DoorCreak,
    TavernCheer,
    LevelUp,
    DangerSting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneDescriptor {
    pub biome: Biome,
    pub time_of_day: TimeOfDay,
    pub weather: Weather,
    pub lighting: Lighting,
    pub mood: Mood,
}

impl Default for SceneDescriptor {
    fn default() -> Self {
        Self {
            biome: Biome::Tavern,
            time_of_day: TimeOfDay::Night,
            weather: Weather::Clear,
            lighting: Lighting::TorchlightFlicker,
            mood: Mood::Calm,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemRarity {
    #[default]
    Common,
    Uncommon,
    Rare,
    VeryRare,
    Legendary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementalAffinity {
    #[default]
    None,
    Fire,
    Frost,
    Lightning,
    Necrotic,
    Radiant,
    Poison,
    Arcane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialFinish {
    Iron,
    #[default]
    Steel,
    Silver,
    Obsidian,
    Mithral,
    Gold,
    Bone,
    Wood,
    Leather,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponCategory {
    SimpleMelee,
    SimpleRanged,
    MartialMelee,
    MartialRanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BladeStyle {
    Straight,
    Curved,
    Greataxe,
    Warhammer,
    Dagger,
    Spear,
    Bow,
    Staff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardStyle {
    SimpleCross,
    Ornate,
    Ring,
    Basket,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HiltStyle {
    LeatherWrapped,
    WireBound,
    BoneGrip,
    RunedWood,
    Gilded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmorCategory {
    Light,
    Medium,
    Heavy,
    Shield,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmorTrim {
    Plain,
    Studded,
    PlateFluted,
    Runic,
    Spiked,
    Cloaked,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ItemVisualSpec {
    pub rarity: ItemRarity,
    pub material: MaterialFinish,
    pub elemental: ElementalAffinity,
    pub blade: Option<BladeStyle>,
    pub guard: Option<GuardStyle>,
    pub hilt: Option<HiltStyle>,
    pub armor_trim: Option<ArmorTrim>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaponData {
    pub category: WeaponCategory,
    pub damage: DiceExpr,
    pub finesse: bool,
    pub ranged: bool,
    pub versatile_damage: Option<DiceExpr>,
    pub magic_bonus: i8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmorData {
    pub category: ArmorCategory,
    pub base_ac: u8,
    pub stealth_disadvantage: bool,
    pub min_strength: Option<u8>,
    pub magic_bonus: i8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ItemKind {
    Weapon(WeaponData),
    Armor(ArmorData),
    Consumable {
        heal_dice: Option<DiceExpr>,
        charges: u8,
    },
    Gear,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub weight_lb: f32,
    pub value_gp: u32,
    pub kind: ItemKind,
    pub visual: ItemVisualSpec,
}
