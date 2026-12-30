pub mod bundle;
pub mod character;
pub mod combat;
pub mod conditions;
pub mod cr_budget;
pub mod dice;
pub mod difficulty;
pub mod events;
pub mod memory;
pub mod meta;
pub mod persona;
pub mod progression;
pub mod storage;
pub mod visuals;

use thiserror::Error;

pub use bundle::{
    export_campaign_bundle, export_campaign_bundle_json, import_campaign_bundle,
    import_campaign_bundle_json, CampaignBundle, ImportStrategy, CAMPAIGN_BUNDLE_SCHEMA_VERSION,
};
pub use character::{
    ability_modifier, point_buy_cost, proficiency_bonus, validate_ability_scores,
    xp_threshold_for_level, Ability, AbilityMethod, AbilityScores, CharacterSheet, Class,
    DeathSaveOutcome, DeathSaves, Skill, Species, SpellSlots, SpellcastingKind, Subclass,
    MAX_CHARACTER_LEVEL, POINT_BUY_BUDGET, STANDARD_ARRAY,
};
pub use combat::{
    ActionEconomy, CombatOutcome, CombatState, Combatant, CombatantKind, DamageReport, GameMode,
};
pub use conditions::{
    concentration_check_dc, has_action_lockout, has_zero_speed, resolve_roll_mode, Condition,
};
pub use cr_budget::{
    clamp_entity_stats, ChallengeRating, ClampedEntityStats, CrBudget, CrStatBand,
    EncounterEvaluation, EncounterTier, ProposedEntityStats,
};
pub use dice::{CheckResult, DiceExpr, DiceRoller, Die, RollMode, RollOutcome, RolledAbilitySet};
pub use difficulty::{Difficulty, DifficultyProfile};
pub use events::{
    active_timeline, apply_event, replay_campaign_events, CampaignRecord, CampaignState, GameEvent,
    GameEventPayload,
};
pub use memory::{
    build_tiered_memory, chunk_events_for_chronicle, estimate_tokens, ChronicleChunk,
    ChronicleEventDigest, CodexCategory, CodexEntry, HotTurnEntry, RollingSummary,
    TieredMemoryView,
};
pub use meta::{
    CharacterLegacy, CustomEntity, EncounterPoolFilter, EntityKind, LegacyOutcome, WorldChronicle,
};
pub use persona::{
    default_persona, find_persona, load_default_personas, DmPersona, Lethality, Pacing,
    PersonaSliders, Verbosity, EMBEDDED_PERSONAS_JSON,
};
pub use progression::{
    apply_level_up, apply_long_rest, apply_short_rest, can_level_up, AbilityImprovement,
    HpGainMode, LevelUpReport, LevelUpSpec, RestKind, RestReport,
};
pub use storage::CampaignStore;
pub use visuals::{
    ArmorCategory, ArmorData, ArmorTrim, AudioCue, Biome, BladeStyle, ElementalAffinity,
    GuardStyle, HiltStyle, Item, ItemKind, ItemRarity, ItemVisualSpec, Lighting, MaterialFinish,
    Mood, SceneDescriptor, TimeOfDay, WeaponCategory, WeaponData, Weather,
};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("invalid dice expression: {0}")]
    InvalidDiceExpression(String),

    #[error("invalid ability scores: {0}")]
    InvalidAbilityScores(String),

    #[error("point buy spent {spent} exceeds budget {budget}")]
    InvalidPointBuy { spent: u16, budget: u16 },

    #[error("ability {ability} value {value} out of allowed range {min}..={max}")]
    AbilityOutOfRange {
        ability: String,
        value: u8,
        min: u8,
        max: u8,
    },

    #[error("invalid character level: {0} (supported: 1..=5)")]
    InvalidLevel(u8),

    #[error("character has already reached maximum supported level {0}")]
    MaxLevelReached(u8),

    #[error("insufficient XP: have {current}, need {required}")]
    InsufficientXp { current: u32, required: u32 },

    #[error("subclass selection is required at level 3")]
    SubclassRequired,

    #[error("subclass {subclass} is not valid for class {class}")]
    InvalidSubclassForClass { subclass: String, class: String },

    #[error("ability score improvement is required at level 4")]
    AsiRequired,

    #[error("invalid ability score improvement: {0}")]
    InvalidAsi(String),

    #[error("insufficient hit dice: requested {requested}, available {available}")]
    InsufficientHitDice { requested: u8, available: u8 },

    #[error("operation requires active combat mode")]
    NotInCombat,

    #[error("combat is already active")]
    AlreadyInCombat,

    #[error("combatant not found: {0}")]
    CombatantNotFound(String),

    #[error("{0} is not available this turn")]
    ActionUnavailable(&'static str),

    #[error("insufficient movement: requested {requested} ft, remaining {remaining} ft")]
    InsufficientMovement { requested: u16, remaining: u16 },

    #[error("combatant {0} is incapacitated and cannot act")]
    Incapacitated(String),

    #[error("action '{0}' is permanently locked on Ironman difficulty")]
    IronmanLocked(&'static str),

    #[error("failed to load embedded personas: {0}")]
    PersonaLoadError(String),

    #[error("persona not found: {0}")]
    PersonaNotFound(String),

    #[error("invalid persona: {0}")]
    InvalidPersona(String),

    #[error("party or combatant list cannot be empty")]
    EmptyParty,

    #[error("database error: {0}")]
    DatabaseError(String),

    #[error("serialization error: {0}")]
    SerializationError(String),

    #[error("campaign not found: {0}")]
    CampaignNotFound(String),

    #[error("campaign already exists: {0}")]
    CampaignAlreadyExists(String),

    #[error("invalid event stream: {0}")]
    InvalidEventStream(String),

    #[error("no completed turns available to rewind")]
    NothingToRewind,

    #[error("unsupported campaign bundle schema version {found} (supported: {supported})")]
    UnsupportedBundleVersion { found: u32, supported: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::str::FromStr;

    fn sample_fighter() -> CharacterSheet {
        let mut skills = BTreeSet::new();
        skills.insert(Skill::Athletics);
        skills.insert(Skill::Perception);
        CharacterSheet::new_level_1(
            "pc_1",
            "Alden",
            Species::Human,
            Class::Fighter,
            "Soldier",
            AbilityMethod::StandardArray,
            AbilityScores::new(15, 14, 13, 10, 12, 8),
            skills,
        )
        .expect("valid standard array fighter")
    }

    #[test]
    fn embedded_personas_load_and_clamp_sliders() {
        let personas = load_default_personas().expect("personas.json should parse");
        assert_eq!(personas.len(), 5);
        assert!(personas.iter().any(|p| p.id == "classic_chronicler"));
        assert!(personas.iter().any(|p| p.id == "old_school_meatgrinder"));

        let mut p = find_persona("snarky_tactician").expect("should find snarky_tactician");
        assert_eq!(p.humor, 8);
        p.apply_sliders(PersonaSliders {
            verbosity: Some(Verbosity::Detailed),
            lethality: Some(Lethality::Brutal),
            humor: Some(99),
            pacing: Some(Pacing::Sandbox),
        });
        assert_eq!(p.humor, 10);
        assert_eq!(p.verbosity, Verbosity::Detailed);
        assert_eq!(p.pacing, Pacing::Sandbox);
        assert!(p.validate().is_ok());
    }

    #[test]
    fn dice_roller_is_deterministic_and_parses_expressions() {
        let mut r1 = DiceRoller::from_seed(42);
        let mut r2 = DiceRoller::from_seed(42);

        let expr = DiceExpr::from_str("2d6+3").expect("valid dice expr");
        let out1 = r1.roll_expr(expr);
        let out2 = r2.roll_expr(expr);
        assert_eq!(out1, out2);
        assert_eq!(out1.rolls.len(), 2);
        assert!((5..=15).contains(&out1.total));

        let adv = r1.roll_d20(2, RollMode::Advantage);
        assert_eq!(adv.rolls.len(), 2);
        assert_eq!(adv.kept[0], *adv.rolls.iter().max().unwrap());

        let dis = r1.roll_d20(2, RollMode::Disadvantage);
        assert_eq!(dis.kept[0], *dis.rolls.iter().min().unwrap());

        let stats = r1.roll_4d6_drop_lowest();
        for score in stats.scores {
            assert!((3..=18).contains(&score));
        }

        assert!(DiceExpr::from_str("0d6").is_err());
        assert!(DiceExpr::from_str("2d7").is_err());
    }

    #[test]
    fn ability_methods_and_character_calculators() {
        // Point buy exact 27 points: 15(9), 15(9), 15(9), 8(0), 8(0), 8(0) = 27
        let valid_pb = AbilityScores::new(15, 15, 15, 8, 8, 8);
        assert!(validate_ability_scores(valid_pb, AbilityMethod::PointBuy).is_ok());

        // Over budget (28 points)
        let over_pb = AbilityScores::new(15, 15, 15, 9, 8, 8);
        assert!(matches!(
            validate_ability_scores(over_pb, AbilityMethod::PointBuy),
            Err(CoreError::InvalidPointBuy {
                spent: 28,
                budget: 27
            })
        ));

        // Out of Point Buy range
        let high_pb = AbilityScores::new(16, 10, 10, 10, 10, 10);
        assert!(matches!(
            validate_ability_scores(high_pb, AbilityMethod::PointBuy),
            Err(CoreError::AbilityOutOfRange { .. })
        ));

        // Standard array invalid duplicate
        let bad_std = AbilityScores::new(15, 15, 13, 12, 10, 8);
        assert!(validate_ability_scores(bad_std, AbilityMethod::StandardArray).is_err());

        // AC & skill calculations
        let mut fighter = sample_fighter();
        assert_eq!(fighter.max_hp, 11); // d10 (10) + CON +1
        assert_eq!(fighter.proficiency_bonus(), 2);
        assert_eq!(fighter.skill_modifier(Skill::Athletics), 4); // STR +2 + prof +2
        assert_eq!(fighter.skill_modifier(Skill::Stealth), 2); // DEX +2, unproficient
        assert_eq!(fighter.armor_class(), 12); // unarmored 10 + DEX +2

        // Equip medium armor (scale mail AC 14, DEX capped at +2) + shield (+2) -> AC 18
        fighter.inventory.push(Item {
            id: "scale_mail".into(),
            name: "Scale Mail".into(),
            weight_lb: 45.0,
            value_gp: 50,
            kind: ItemKind::Armor(ArmorData {
                category: ArmorCategory::Medium,
                base_ac: 14,
                stealth_disadvantage: true,
                min_strength: None,
                magic_bonus: 0,
            }),
            visual: ItemVisualSpec::default(),
        });
        fighter.inventory.push(Item {
            id: "wooden_shield".into(),
            name: "Shield".into(),
            weight_lb: 6.0,
            value_gp: 10,
            kind: ItemKind::Armor(ArmorData {
                category: ArmorCategory::Shield,
                base_ac: 2,
                stealth_disadvantage: false,
                min_strength: None,
                magic_bonus: 0,
            }),
            visual: ItemVisualSpec::default(),
        });
        fighter.equipped_armor_id = Some("scale_mail".into());
        fighter.equipped_shield_id = Some("wooden_shield".into());
        assert_eq!(fighter.armor_class(), 18);
    }

    #[test]
    fn combat_state_machine_economy_and_conditions() {
        let fighter = sample_fighter();
        let pc = Combatant::from_character(&fighter, 14);
        let goblin = Combatant::new_enemy(
            "gob_1",
            "Goblin Scout",
            18,
            14,
            7,
            15,
            30,
            Some(ChallengeRating::Cr1_4),
        );

        let mut mode = GameMode::Exploration;
        mode.start_combat(vec![pc, goblin]).expect("start combat");

        let combat = mode.combat_mut().unwrap();
        assert_eq!(combat.round, 1);
        assert_eq!(combat.active_combatant().id, "gob_1");

        // Goblin spends action, movement, then passes turn
        combat.spend_action().unwrap();
        assert!(combat.spend_action().is_err());
        assert_eq!(combat.spend_movement(20).unwrap(), 10);
        assert!(combat.spend_movement(15).is_err());

        // Advance to player
        let next = combat.advance_turn();
        assert_eq!(next.id, "pc_1");
        assert_eq!(next.economy.movement_remaining_ft, 30);

        // Prone stand-up costs half speed (15 ft)
        combat.active_combatant_mut().add_condition(Condition::Prone);
        assert_eq!(
            resolve_roll_mode(
                RollMode::Normal,
                &combat.active_combatant().conditions,
                true
            ),
            RollMode::Disadvantage
        );
        assert_eq!(combat.stand_from_prone().unwrap(), 15);
        assert!(!combat.active_combatant().has_condition(Condition::Prone));

        // Concentration check DC on damage
        combat
            .active_combatant_mut()
            .add_condition(Condition::Concentrating);
        let dmg = combat.apply_damage("pc_1", 4).unwrap();
        assert_eq!(dmg.remaining_hp, 7);
        assert_eq!(dmg.concentration_check_dc, Some(10));
        assert_eq!(concentration_check_dc(26), 13);

        // Stunned prevents actions
        combat.active_combatant_mut().add_condition(Condition::Stunned);
        assert!(matches!(
            combat.spend_action(),
            Err(CoreError::Incapacitated(_))
        ));

        // Defeat enemy -> Victory
        let kill = combat.apply_damage("gob_1", 10).unwrap();
        assert_eq!(kill.remaining_hp, 0);
        assert!(kill.became_unconscious);
        assert_eq!(combat.outcome(), CombatOutcome::Victory);

        mode.end_combat().expect("end combat");
        assert!(matches!(mode, GameMode::Exploration));
    }

    #[test]
    fn rest_and_level_up_progression_l1_to_l5() {
        let mut roller = DiceRoller::from_seed(99);
        let mut fighter = sample_fighter();
        fighter.current_hp = 3;

        // Short rest spends 1 hit die
        let short = apply_short_rest(&mut fighter, 1, Difficulty::Adventurer, &mut roller).unwrap();
        assert_eq!(short.hit_dice_spent, 1);
        assert!(short.hp_restored >= 1);
        assert_eq!(fighter.hit_dice_remaining, 0);

        // Long rest restores full HP and at least 1 hit die
        let long = apply_long_rest(&mut fighter, Difficulty::Adventurer);
        assert_eq!(fighter.current_hp, fighter.max_hp);
        assert_eq!(long.hit_dice_recovered, 1);

        // Level 1 -> 2 (needs 300 XP)
        assert!(!can_level_up(&fighter));
        fighter.xp = 6_500;
        assert!(can_level_up(&fighter));

        let l2 = apply_level_up(
            &mut fighter,
            LevelUpSpec {
                hp_mode: HpGainMode::FixedAverage,
                subclass: None,
                asi: None,
                milestone_override: false,
            },
            &mut roller,
        )
        .unwrap();
        assert_eq!(l2.new_level, 2);
        assert_eq!(l2.hp_gained, 7); // d10 fixed avg 6 + CON +1

        // Level 2 -> 3 requires matching subclass
        let bad_sub = apply_level_up(
            &mut fighter,
            LevelUpSpec {
                hp_mode: HpGainMode::FixedAverage,
                subclass: Some(Subclass::SchoolOfEvocation),
                asi: None,
                milestone_override: false,
            },
            &mut roller,
        );
        assert!(matches!(bad_sub, Err(CoreError::InvalidSubclassForClass { .. })));

        let l3 = apply_level_up(
            &mut fighter,
            LevelUpSpec {
                hp_mode: HpGainMode::FixedAverage,
                subclass: Some(Subclass::Champion),
                asi: None,
                milestone_override: false,
            },
            &mut roller,
        )
        .unwrap();
        assert_eq!(l3.new_level, 3);
        assert_eq!(fighter.subclass, Some(Subclass::Champion));

        // Level 3 -> 4 requires ASI; bumping CON from 13 -> 14 gives +1 CON mod retroactively!
        let l4 = apply_level_up(
            &mut fighter,
            LevelUpSpec {
                hp_mode: HpGainMode::FixedAverage,
                subclass: None,
                asi: Some(AbilityImprovement::SplitPlusOne {
                    first: Ability::Strength,
                    second: Ability::Constitution,
                }),
                milestone_override: false,
            },
            &mut roller,
        )
        .unwrap();
        assert_eq!(l4.new_level, 4);
        assert_eq!(fighter.abilities.get(Ability::Constitution), 14);
        assert_eq!(l4.hp_gained, 8 + 3); // (6 + 2) + 3 retroactive HP for L1..3

        // Level 4 -> 5 bumps proficiency bonus to +3
        let l5 = apply_level_up(
            &mut fighter,
            LevelUpSpec {
                hp_mode: HpGainMode::FixedAverage,
                subclass: None,
                asi: None,
                milestone_override: false,
            },
            &mut roller,
        )
        .unwrap();
        assert_eq!(l5.new_level, 5);
        assert_eq!(l5.new_proficiency_bonus, 3);

        // Level 6 blocked
        let l6 = apply_level_up(
            &mut fighter,
            LevelUpSpec {
                hp_mode: HpGainMode::FixedAverage,
                subclass: None,
                asi: None,
                milestone_override: true,
            },
            &mut roller,
        );
        assert!(matches!(l6, Err(CoreError::MaxLevelReached(5))));
    }

    #[test]
    fn difficulty_and_ironman_locks() {
        assert_eq!(Difficulty::Story.effective_dc(12), 10);
        assert_eq!(Difficulty::Adventurer.scale_enemy_hp(20), 20);
        assert_eq!(Difficulty::Heroic.scale_enemy_hp(20), 25);

        assert!(Difficulty::Adventurer.ensure_rewind_allowed().is_ok());
        assert!(matches!(
            Difficulty::Ironman.ensure_rewind_allowed(),
            Err(CoreError::IronmanLocked("rewind"))
        ));
        assert!(matches!(
            Difficulty::Ironman.ensure_regenerate_allowed(),
            Err(CoreError::IronmanLocked("regenerate"))
        ));
        assert!(Difficulty::Ironman.profile().permadeath);
    }

    #[test]
    fn cr_budget_and_entity_clamping() {
        let budget = CrBudget::for_party(&[1, 1, 1, 1], Difficulty::Adventurer).unwrap();
        assert_eq!(budget.easy_xp, 100);
        assert_eq!(budget.deadly_xp, 400);

        let eval = budget.evaluate_encounter(&[ChallengeRating::Cr1_4, ChallengeRating::Cr1_4]);
        assert_eq!(eval.raw_xp, 100);
        assert_eq!(eval.adjusted_xp, 150);
        assert_eq!(eval.tier, EncounterTier::Easy);
        assert!(eval.within_budget);

        let boss = budget.evaluate_encounter(&[ChallengeRating::Cr5]);
        assert_eq!(boss.tier, EncounterTier::OverBudget);
        assert!(!boss.within_budget);

        let clamped = clamp_entity_stats(
            ChallengeRating::Cr1,
            ProposedEntityStats {
                ac: 25,
                max_hp: 999,
                attack_bonus: 15,
                dpr: 100,
                save_dc: 22,
            },
        );
        assert!(clamped.was_clamped);
        assert_eq!(clamped.ac, 15);
        assert_eq!(clamped.max_hp, 85);
        assert_eq!(clamped.attack_bonus, 5);
        assert_eq!(clamped.dpr, 14);
        assert_eq!(clamped.save_dc, 13);
        assert_eq!(clamped.clamped_fields.len(), 5);
    }

    #[test]
    fn visual_enums_match_prompt_snake_case_contract() {
        let scene = SceneDescriptor {
            biome: Biome::Dungeon,
            time_of_day: TimeOfDay::Night,
            weather: Weather::Embers,
            lighting: Lighting::TorchlightFlicker,
            mood: Mood::Combat,
        };
        let json = serde_json::to_string(&scene).unwrap();
        assert!(json.contains("\"biome\":\"dungeon\""));
        assert!(json.contains("\"time_of_day\":\"night\""));
        assert!(json.contains("\"weather\":\"embers\""));
        assert!(json.contains("\"lighting\":\"torchlight_flicker\""));
        assert!(json.contains("\"mood\":\"combat\""));

        let cue = serde_json::to_string(&AudioCue::DangerSting).unwrap();
        assert_eq!(cue, "\"danger_sting\"");
        assert!(Biome::prompt_enum_list().contains("tavern"));
        assert!(Biome::prompt_enum_list().contains("crypt"));
    }

    #[test]
    fn sqlite_explicit_path_reopen_and_append_only_guard() {
        let unique = format!(
            "forge_fable_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let db_path = dir.join("nested").join("campaigns.sqlite");

        {
            let mut store = CampaignStore::open(&db_path).expect("open explicit db path");
            assert_eq!(store.schema_version().unwrap(), 1);

            let persona = default_persona();
            let state = store
                .create_campaign(
                    "camp_file_1",
                    "Ashen Vale",
                    Difficulty::Adventurer,
                    persona,
                    777,
                    vec![sample_fighter()],
                    SceneDescriptor::default(),
                    1_700_000_000,
                )
                .expect("create campaign");
            assert_eq!(state.campaign_id, "camp_file_1");
            assert_eq!(state.turn_index, 0);

            // Append-only trigger must reject in-place UPDATE on game_events.
            let update_attempt = store.raw_execute_for_test(
                "UPDATE game_events SET narrative_text = 'tampered' WHERE seq = 1",
            );
            assert!(matches!(update_attempt, Err(CoreError::DatabaseError(_))));
        }

        // Reopen from disk and verify persistence & idempotent migrations.
        {
            let store = CampaignStore::open(&db_path).expect("reopen db path");
            assert_eq!(store.schema_version().unwrap(), 1);
            let loaded = store.load_campaign_state("camp_file_1").unwrap();
            assert_eq!(loaded.title, "Ashen Vale");
            assert_eq!(loaded.party.len(), 1);
            assert_eq!(loaded.party[0].name, "Alden");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn event_log_replay_rewind_and_ironman_lock() {
        let mut store = CampaignStore::open_in_memory().unwrap();
        let persona = default_persona();
        let fighter = sample_fighter();

        store
            .create_campaign(
                "camp_1",
                "Crypt of Embers",
                Difficulty::Adventurer,
                persona.clone(),
                1234,
                vec![fighter.clone()],
                SceneDescriptor::default(),
                1000,
            )
            .unwrap();

        // Turn 0 rewind fails cleanly.
        assert_eq!(
            store.rewind_last_turn("camp_1", 1001),
            Err(CoreError::NothingToRewind)
        );

        // Turn 1: narrative + gold + XP + item
        let crypt_scene = SceneDescriptor {
            biome: Biome::Crypt,
            time_of_day: TimeOfDay::Night,
            weather: Weather::Dust,
            lighting: Lighting::TorchlightFlicker,
            mood: Mood::Tense,
        };
        store
            .append_event(
                "camp_1",
                1,
                1010,
                GameEventPayload::TurnNarrative {
                    player_intent: "Descend into the crypt".into(),
                    narrative: "Cold air rushes up the stairs.".into(),
                    scene: crypt_scene,
                    audio_cue: AudioCue::DoorCreak,
                    quick_actions: vec!["Light torch".into(), "Listen".into()],
                },
                Some("Cold air rushes up the stairs.".into()),
            )
            .unwrap();
        store
            .append_event(
                "camp_1",
                1,
                1011,
                GameEventPayload::GoldChanged {
                    character_id: "pc_1".into(),
                    delta: 50,
                },
                None,
            )
            .unwrap();
        store
            .append_event(
                "camp_1",
                1,
                1012,
                GameEventPayload::XpAwarded {
                    character_id: "pc_1".into(),
                    amount: 300,
                },
                None,
            )
            .unwrap();

        // Turn 2: combat start + damage + quest update
        let goblin = Combatant::new_enemy(
            "gob_1",
            "Crypt Goblin",
            12,
            14,
            7,
            14,
            30,
            Some(ChallengeRating::Cr1_4),
        );
        let pc_comb = Combatant::from_character(&fighter, 16);
        store
            .append_event(
                "camp_1",
                2,
                1020,
                GameEventPayload::CombatStarted {
                    combatants: vec![pc_comb, goblin],
                },
                None,
            )
            .unwrap();
        store
            .append_event(
                "camp_1",
                2,
                1021,
                GameEventPayload::DamageApplied {
                    target_id: "pc_1".into(),
                    amount: 5,
                },
                None,
            )
            .unwrap();
        store
            .append_event(
                "camp_1",
                2,
                1022,
                GameEventPayload::QuestUpdated {
                    quest: "Clear the Crypt".into(),
                    completed: false,
                },
                None,
            )
            .unwrap();

        let state_t2 = store.load_campaign_state("camp_1").unwrap();
        assert_eq!(state_t2.turn_index, 2);
        assert!(matches!(state_t2.mode, GameMode::Combat(_)));
        assert_eq!(state_t2.party[0].current_hp, 6);
        assert_eq!(state_t2.party[0].gold, 65); // 15 starting + 50
        assert_eq!(state_t2.active_quests, vec!["Clear the Crypt"]);

        // Rewind Turn 2 -> restores exact Turn 1 state while keeping append-only log intact!
        let rewound = store.rewind_last_turn("camp_1", 1030).unwrap();
        assert_eq!(rewound.turn_index, 1);
        assert!(matches!(rewound.mode, GameMode::Exploration));
        assert_eq!(rewound.party[0].current_hp, 11);
        assert_eq!(rewound.party[0].gold, 65);
        assert!(rewound.active_quests.is_empty());

        let raw_events = store.list_events("camp_1").unwrap();
        assert_eq!(raw_events.len(), 8); // 1 created + 3 t1 + 3 t2 + 1 turn_rewound
        assert_eq!(raw_events.last().unwrap().event_type, "turn_rewound");

        // Continue with an alternate Turn 2 after rewind (level up!)
        store
            .append_event(
                "camp_1",
                2,
                1040,
                GameEventPayload::CharacterLeveledUp {
                    character_id: "pc_1".into(),
                    new_level: 2,
                    hp_gained: 7,
                    subclass: None,
                    asi: None,
                },
                None,
            )
            .unwrap();
        let after_alt_t2 = store.load_campaign_state("camp_1").unwrap();
        assert_eq!(after_alt_t2.turn_index, 2);
        assert_eq!(after_alt_t2.party[0].level, 2);
        assert_eq!(after_alt_t2.party[0].max_hp, 18);

        // Ironman campaign permanently locks rewind.
        store
            .create_campaign(
                "camp_iron",
                "Iron Trial",
                Difficulty::Ironman,
                persona,
                999,
                vec![fighter],
                SceneDescriptor::default(),
                2000,
            )
            .unwrap();
        store
            .append_event(
                "camp_iron",
                1,
                2010,
                GameEventPayload::GoldChanged {
                    character_id: "pc_1".into(),
                    delta: 10,
                },
                None,
            )
            .unwrap();
        assert_eq!(
            store.rewind_last_turn("camp_iron", 2020),
            Err(CoreError::IronmanLocked("rewind"))
        );
    }

    #[test]
    fn tiered_memory_codex_and_chronicle_chunking() {
        let mut store = CampaignStore::open_in_memory().unwrap();
        let persona = default_persona();
        store
            .create_campaign(
                "camp_mem",
                "Shattered Crown",
                Difficulty::Adventurer,
                persona,
                42,
                vec![sample_fighter()],
                SceneDescriptor::default(),
                100,
            )
            .unwrap();

        for turn in 1..=5u64 {
            store
                .append_event(
                    "camp_mem",
                    turn,
                    100 + turn as i64,
                    GameEventPayload::TurnNarrative {
                        player_intent: format!("Investigate clue #{turn}"),
                        narrative: format!(
                            "On turn {turn}, the party uncovered ancient markings linked to Baron Vance in the sunken keep."
                        ),
                        scene: SceneDescriptor::default(),
                        audio_cue: AudioCue::None,
                        quick_actions: vec!["Press onward".into()],
                    },
                    Some(format!("Turn {turn} narrative about Baron Vance.")),
                )
                .unwrap();
        }

        // Add Turn 6 and immediately rewind it so we verify neither tiered memory nor chunker leaks rewound turns.
        store
            .append_event(
                "camp_mem",
                6,
                199,
                GameEventPayload::TurnNarrative {
                    player_intent: "Retconned mistake".into(),
                    narrative: "SECRET_REWOUND_TIMELINE_TEXT".into(),
                    scene: SceneDescriptor::default(),
                    audio_cue: AudioCue::None,
                    quick_actions: vec![],
                },
                Some("SECRET_REWOUND_TIMELINE_TEXT".into()),
            )
            .unwrap();
        store.rewind_last_turn("camp_mem", 200).unwrap();

        store
            .save_rolling_summary(&RollingSummary {
                id: "sum_1".into(),
                campaign_id: "camp_mem".into(),
                from_turn: 1,
                to_turn: 3,
                summary_text: "The party entered the sunken keep seeking Baron Vance.".into(),
                token_estimate: 0,
                created_at: 210,
            })
            .unwrap();

        store
            .upsert_codex_entry(&CodexEntry {
                id: "codex_vance".into(),
                campaign_id: "camp_mem".into(),
                category: CodexCategory::Npc,
                name: "Baron Vance".into(),
                summary: "Exiled noble hoarding relics in the sunken keep.".into(),
                tags: vec!["noble".into(), "keep".into()],
                status: "hostile".into(),
                first_seen_turn: 1,
                last_updated_turn: 4,
                metadata: serde_json::json!({"faction": "Iron Court"}),
            })
            .unwrap();
        store
            .upsert_codex_entry(&CodexEntry {
                id: "codex_inn".into(),
                campaign_id: "camp_mem".into(),
                category: CodexCategory::Location,
                name: "Red Lantern Inn".into(),
                summary: "Quiet roadside tavern.".into(),
                tags: vec!["tavern".into()],
                status: "safe".into(),
                first_seen_turn: 1,
                last_updated_turn: 1,
                metadata: serde_json::json!({}),
            })
            .unwrap();

        let mem = store
            .load_tiered_memory("camp_mem", 2, &["vance"])
            .unwrap();
        assert_eq!(mem.hot_events.len(), 2); // turns 4 & 5 only
        assert_eq!(mem.hot_events[0].turn_index, 4);
        assert_eq!(mem.hot_events[1].turn_index, 5);
        assert_eq!(mem.warm_summaries.len(), 1);
        assert_eq!(mem.cold_codex.len(), 1);
        assert_eq!(mem.cold_codex[0].name, "Baron Vance");
        assert!(mem.estimated_tokens > 0);

        let npcs = store
            .list_codex_entries("camp_mem", Some(CodexCategory::Npc))
            .unwrap();
        assert_eq!(npcs.len(), 1);

        // Chronicle chunking obeys token budgets and excludes rewound turn 6.
        let events = store.list_events("camp_mem").unwrap();
        let chunks = chunk_events_for_chronicle(&events, 45).unwrap();
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            for digest in &chunk.events {
                assert!(!digest.text.contains("SECRET_REWOUND_TIMELINE_TEXT"));
                assert!(digest.turn_index <= 5);
            }
        }
    }

    #[test]
    fn custom_entities_pool_chronicle_legacy_and_bundle_roundtrip() {
        let mut src_store = CampaignStore::open_in_memory().unwrap();
        let persona = default_persona();
        let fighter = sample_fighter();

        src_store
            .create_campaign(
                "camp_export",
                "Crown of Ash",
                Difficulty::Heroic,
                persona,
                555,
                vec![fighter.clone()],
                SceneDescriptor::default(),
                500,
            )
            .unwrap();
        src_store
            .append_event(
                "camp_export",
                1,
                510,
                GameEventPayload::WorldFlagSet {
                    key: "bridge_burned".into(),
                    value: serde_json::json!(true),
                },
                None,
            )
            .unwrap();

        // Custom entity with extreme stats must be clamped on creation & storage.
        let (raw_wraith, clamp_report) = CustomEntity::new_clamped(
            "ent_wraith",
            "Ash Wraith",
            EntityKind::Monster,
            ChallengeRating::Cr2,
            ProposedEntityStats {
                ac: 30,
                max_hp: 999,
                attack_bonus: 20,
                dpr: 150,
                save_dc: 25,
            },
            vec!["Incorporeal".into()],
            "Bound to burned bridges.",
            vec![Biome::Crypt, Biome::Ruins],
            vec!["undead".into()],
            Some("spectral_ash".into()),
            true,
            Some("camp_export".into()),
            520,
        );
        assert!(clamp_report.was_clamped);
        let stored_wraith = src_store.upsert_custom_entity(&raw_wraith).unwrap();
        assert_eq!(stored_wraith.ac, 15);
        assert_eq!(stored_wraith.max_hp, 100);

        // Disabled entity should be filtered out when enabled_only = true.
        let (mut dormant_golem, _) = CustomEntity::new_clamped(
            "ent_golem",
            "Moss Golem",
            EntityKind::Boss,
            ChallengeRating::Cr5,
            ProposedEntityStats {
                ac: 16,
                max_hp: 120,
                attack_bonus: 6,
                dpr: 35,
                save_dc: 14,
            },
            vec!["Siege".into()],
            "Slumbering guardian.",
            vec![Biome::Forest],
            vec!["construct".into()],
            None,
            false,
            Some("camp_export".into()),
            525,
        );
        dormant_golem.enabled_for_encounters = false;
        src_store.upsert_custom_entity(&dormant_golem).unwrap();

        let crypt_pool = src_store
            .list_custom_entities(&EncounterPoolFilter {
                biome: Some(Biome::Crypt),
                max_cr: Some(ChallengeRating::Cr3),
                kind: Some(EntityKind::Monster),
                enabled_only: true,
            })
            .unwrap();
        assert_eq!(crypt_pool.len(), 1);
        assert_eq!(crypt_pool[0].id, "ent_wraith");

        src_store
            .save_world_chronicle(&WorldChronicle {
                id: "chron_1".into(),
                campaign_id: "camp_export".into(),
                campaign_title: "Crown of Ash".into(),
                difficulty: Difficulty::Heroic,
                total_turns: 1,
                epilogue_markdown: "# Epilogue\nThe bridge fell to ash.".into(),
                continuity_seed_json: serde_json::json!({
                    "world_state": "ash_bridge_destroyed",
                    "survivors": ["Alden"]
                }),
                created_at: 530,
            })
            .unwrap();

        src_store
            .save_character_legacy(&CharacterLegacy::from_sheet(
                "leg_alden",
                Some("camp_export".into()),
                &fighter,
                LegacyOutcome::Retired,
                "Held the crossing against the Ash Wraith.",
                vec![],
                540,
            ))
            .unwrap();

        // Export to JSON bundle
        let bundle_json = export_campaign_bundle_json(&src_store, "camp_export", 600).unwrap();

        // Import into a brand-new database
        let mut dst_store = CampaignStore::open_in_memory().unwrap();
        let imported_id =
            import_campaign_bundle_json(&mut dst_store, &bundle_json, ImportStrategy::FailIfExists)
                .unwrap();
        assert_eq!(imported_id, "camp_export");

        assert_eq!(
            src_store.load_campaign_state("camp_export").unwrap(),
            dst_store.load_campaign_state("camp_export").unwrap()
        );
        assert_eq!(
            dst_store
                .list_world_chronicles(Some("camp_export"))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            dst_store
                .list_character_legacies(Some("camp_export"))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            dst_store
                .list_custom_entities_for_campaign("camp_export")
                .unwrap()
                .len(),
            2
        );

        // Duplicate import with FailIfExists fails; CloneWithNewId forks cleanly!
        assert!(matches!(
            import_campaign_bundle_json(&mut dst_store, &bundle_json, ImportStrategy::FailIfExists),
            Err(CoreError::CampaignAlreadyExists(_))
        ));
        let cloned_id = import_campaign_bundle_json(
            &mut dst_store,
            &bundle_json,
            ImportStrategy::CloneWithNewId("camp_fork_2".into()),
        )
        .unwrap();
        assert_eq!(cloned_id, "camp_fork_2");
        let forked_state = dst_store.load_campaign_state("camp_fork_2").unwrap();
        assert_eq!(
            forked_state.world_flags.get("bridge_burned"),
            Some(&serde_json::json!(true))
        );

        // Unsupported bundle schema version is rejected cleanly.
        let mut bad_bundle = export_campaign_bundle(&src_store, "camp_export", 600).unwrap();
        bad_bundle.schema_version = 99;
        assert_eq!(
            import_campaign_bundle(
                &mut dst_store,
                bad_bundle,
                ImportStrategy::CloneWithNewId("camp_bad".into())
            ),
            Err(CoreError::UnsupportedBundleVersion {
                found: 99,
                supported: CAMPAIGN_BUNDLE_SCHEMA_VERSION
            })
        );
    }

    #[test]
    fn party_member_joined_replays_rewinds_and_applies_incrementally() {
        let mut store = CampaignStore::open_in_memory().unwrap();
        let fighter = sample_fighter();
        let mut initial_state = store
            .create_campaign(
                "camp_coop",
                "Sunless Citadel",
                Difficulty::Adventurer,
                default_persona(),
                77,
                vec![fighter],
                SceneDescriptor::default(),
                1000,
            )
            .unwrap();
        assert_eq!(initial_state.party.len(), 1);

        let mut rogue_skills = BTreeSet::new();
        rogue_skills.insert(Skill::Stealth);
        rogue_skills.insert(Skill::Perception);
        let guest_sheet = CharacterSheet::new_level_1(
            "pc_guest_1",
            "Lyra",
            Species::Elf,
            Class::Rogue,
            "Criminal",
            AbilityMethod::StandardArray,
            AbilityScores::new(8, 15, 13, 12, 14, 10),
            rogue_skills,
        )
        .unwrap();

        let join_ev = store
            .append_event(
                "camp_coop",
                1,
                1005,
                GameEventPayload::PartyMemberJoined {
                    character: Box::new(guest_sheet.clone()),
                },
                None,
            )
            .unwrap();
        assert_eq!(join_ev.event_type, "party_member_joined");

        // Incremental apply_event matches full replay.
        apply_event(&mut initial_state, &join_ev).unwrap();
        let replayed = store.load_campaign_state("camp_coop").unwrap();
        assert_eq!(initial_state, replayed);
        assert_eq!(replayed.party.len(), 2);
        assert_eq!(replayed.find_character("pc_guest_1").unwrap().name, "Lyra");

        // Duplicate party_member_joined for the same ID is rejected cleanly.
        assert!(matches!(
            apply_event(&mut initial_state, &join_ev),
            Err(CoreError::InvalidEventStream(_))
        ));

        // Tiered memory summarizes the join event.
        let mem = store.load_tiered_memory("camp_coop", 4, &[]).unwrap();
        assert!(mem
            .hot_events
            .iter()
            .any(|e| e.summary.contains("Lyra") && e.summary.contains("joined the party")));

        // Rewinding turn 1 cleanly removes the joined member from active state.
        let rewound = store.rewind_last_turn("camp_coop", 1010).unwrap();
        assert_eq!(rewound.party.len(), 1);
        assert!(rewound.find_character("pc_guest_1").is_none());
    }
}
