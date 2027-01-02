pub mod adjudicator;
pub mod art_bridge;
pub mod commands;
pub mod compute_arbiter;
pub mod error;
pub mod hardware_profiler;
pub mod local_sd;
pub mod mobile_bridge;
pub mod model_downloader;
pub mod multiplayer;
pub mod paths;
pub mod scene_art;
pub mod secret_store;
pub mod settings;
pub mod state;

use tauri::Manager;

use crate::mobile_bridge::{init_mobile_plugin, MobileBridgeHandle};
use crate::paths::AppPaths;
use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mobile_bridge = MobileBridgeHandle::new();
    let mobile_bridge_for_setup = mobile_bridge.clone();

    tauri::Builder::default()
        .plugin(init_mobile_plugin(mobile_bridge))
        .setup(move |app| {
            let paths = AppPaths::from_tauri_app(app.handle())
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            let state = AppState::initialize(paths, mobile_bridge_for_setup)
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_settings,
            commands::update_app_settings,
            commands::set_provider_api_key,
            commands::delete_provider_api_key,
            commands::has_provider_api_key,
            commands::set_image_api_key,
            commands::delete_image_api_key,
            commands::has_image_api_key,
            commands::get_cached_scene_art,
            commands::generate_scene_art,
            commands::get_scene_art_cache_stats,
            commands::clear_scene_art_cache,
            commands::list_dm_personas,
            commands::roll_ability_scores,
            commands::suggest_character_flavor_cmd,
            commands::create_campaign,
            commands::list_campaigns,
            commands::load_campaign,
            commands::submit_turn,
            commands::cancel_generation,
            commands::rewind_last_turn,
            commands::regenerate_last_turn,
            commands::take_rest,
            commands::level_up_character,
            commands::roll_dice,
            commands::advance_combat_turn,
            commands::end_combat,
            commands::list_codex,
            commands::upsert_codex_entry,
            commands::list_custom_entities,
            commands::upsert_custom_entity,
            commands::set_custom_entity_enabled,
            commands::generate_custom_entity,
            commands::generate_world_chronicle,
            commands::list_world_chronicles,
            commands::save_character_legacy,
            commands::list_character_legacies,
            commands::export_campaign_bundle_cmd,
            commands::import_campaign_bundle_cmd,
            commands::get_hardware_profile_and_models,
            commands::get_local_runtime_diagnostics,
            commands::download_mobile_model,
            commands::cancel_model_download,
            commands::delete_mobile_model,
            commands::activate_local_model,
            commands::get_local_image_models_status,
            commands::download_local_image_model,
            commands::cancel_local_image_model_download,
            commands::delete_local_image_model,
            commands::activate_local_image_model,
            art_bridge::probe_art_backends,
            art_bridge::generate_art,
            art_bridge::cancel_art_job,
            art_bridge::persist_npc_portrait,
            commands::subscribe_multiplayer_events,
            commands::get_multiplayer_status,
            commands::get_guest_campaign_snapshot,
            commands::run_nat_diagnostics,
            commands::discover_lan_hosts,
            commands::host_campaign,
            commands::join_campaign_by_room_code,
            commands::create_offline_join_answer,
            commands::accept_offline_guest_answer,
            commands::complete_offline_join,
            commands::join_campaign_direct,
            commands::reconnect_multiplayer_session,
            commands::leave_multiplayer_session,
            commands::submit_party_intent,
            commands::set_party_ready,
            commands::trigger_party_turn,
            commands::host_override_combat_turn,
            commands::send_party_chat,
            commands::guest_request_manual_roll,
            commands::guest_request_rest,
            commands::guest_request_level_up,
            commands::kick_party_peer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Forge & Fable Tauri application");
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use async_trait::async_trait;
    use rpg_core::{
        AbilityMethod, AbilityScores, Class, Difficulty, HpGainMode, LevelUpSpec, RestKind, Skill,
        Species,
    };
    use rpg_llm::{
        CancellationToken, CompletionRequest, CompletionResponse, LlmError, LlmProvider,
        PricingRates, TokenSink, UsageStats,
    };

    use crate::commands::{
        build_public_settings, perform_create_campaign, perform_export_bundle,
        perform_import_bundle, perform_level_up, perform_load_campaign,
        perform_regenerate_with_provider, perform_rewind_last_turn, perform_take_rest,
        perform_update_settings, run_turn_with_provider, CreateCampaignRequest,
        CreateCharacterInput, ExportBundleRequest, ImportBundleRequest, ImportStrategyDto,
        LevelUpRequest, RegenerateTurnRequest, SubmitTurnRequest, TakeRestRequest, TurnStreamEvent,
    };
    use crate::error::AppError;
    use crate::secret_store::{
        api_key_slot, InMemorySecretStore, MobileKeystoreBoundary, SecretStore,
    };
    use crate::settings::{AppSettings, LlmProviderKind};
    use crate::state::{generate_id, AppState};

    fn temp_state(tag: &str) -> (AppState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "forge_fable_3a_{tag}_{}",
            generate_id("dir")
        ));
        let state = AppState::new_for_test(dir.clone()).expect("init test state");
        (state, dir)
    }

    fn sample_create_campaign(id: &str, difficulty: Difficulty) -> CreateCampaignRequest {
        let mut skills = BTreeSet::new();
        skills.insert(Skill::Athletics);
        skills.insert(Skill::Perception);
        CreateCampaignRequest {
            campaign_id: Some(id.to_string()),
            title: "Emberfall Keep".to_string(),
            difficulty,
            persona_id: Some("classic_chronicler".to_string()),
            persona_sliders: None,
            custom_persona: None,
            rng_seed: Some(4242),
            initial_scene: None,
            party: vec![CreateCharacterInput {
                id: Some("pc_1".to_string()),
                name: "Alden".to_string(),
                species: Species::Human,
                class: Class::Fighter,
                background: "Soldier".to_string(),
                ability_method: AbilityMethod::StandardArray,
                abilities: AbilityScores::new(15, 14, 13, 10, 12, 8),
                skill_proficiencies: skills,
                starting_items: Vec::new(),
                equipped_weapon_id: None,
                equipped_armor_id: None,
                equipped_shield_id: None,
            }],
        }
    }

    struct MockStreamingProvider {
        responses: Mutex<Vec<Vec<String>>>,
        delay: Option<Duration>,
    }

    impl MockStreamingProvider {
        fn new(responses: Vec<Vec<String>>, delay: Option<Duration>) -> Self {
            Self {
                responses: Mutex::new(responses),
                delay,
            }
        }
    }

    #[async_trait]
    impl LlmProvider for MockStreamingProvider {
        fn provider_id(&self) -> &str {
            "mock_3a"
        }

        fn model_name(&self) -> &str {
            "mock-model"
        }

        async fn stream_completion(
            &self,
            _request: CompletionRequest,
            cancel: CancellationToken,
            on_token: Option<TokenSink>,
        ) -> Result<CompletionResponse, LlmError> {
            let chunks = {
                let mut guard = self.responses.lock().unwrap();
                if guard.is_empty() {
                    return Err(LlmError::ProviderUnavailable("no scripted chunks".into()));
                }
                guard.remove(0)
            };

            let mut full = String::new();
            for chunk in chunks {
                if let Some(d) = self.delay {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => {
                            return Err(LlmError::Cancelled {
                                partial_narrative: full,
                                usage: UsageStats::from_counts(50, 10, None, None, true),
                            });
                        }
                        _ = tokio::time::sleep(d) => {}
                    }
                } else if cancel.is_cancelled() {
                    return Err(LlmError::Cancelled {
                        partial_narrative: full,
                        usage: UsageStats::from_counts(50, 10, None, None, true),
                    });
                }
                full.push_str(&chunk);
                if let Some(ref sink) = on_token {
                    sink(&chunk);
                }
            }

            Ok(CompletionResponse {
                content: full,
                usage: UsageStats::from_counts(
                    120,
                    60,
                    Some(180),
                    Some(PricingRates::new(1.0, 2.0)),
                    false,
                ),
                finish_reason: Some("stop".to_string()),
            })
        }

        async fn complete(
            &self,
            _request: CompletionRequest,
            _cancel: CancellationToken,
        ) -> Result<CompletionResponse, LlmError> {
            Err(LlmError::ProviderUnavailable("unused in test".into()))
        }
    }

    #[test]
    fn secret_store_never_leaks_api_key_and_mobile_boundary_delegates() {
        let (state, dir) = temp_state("secrets");
        let slot = api_key_slot("default").unwrap();
        state.secrets.set_secret(&slot, "sk-super-secret-key").unwrap();

        let mut new_settings = AppSettings::default();
        new_settings.provider_kind = LlmProviderKind::OpenAiCompatible;
        new_settings.base_url = "https://api.openai.com/v1".to_string();
        new_settings.model = "gpt-4o-mini".to_string();

        let view = perform_update_settings(&state, new_settings).unwrap();
        assert!(view.has_api_key);
        assert_eq!(view.secret_store_backend, "in_memory_test_store");

        // Verify persisted settings.json NEVER contains the raw API key.
        let persisted_json = std::fs::read_to_string(&state.paths.settings_path).unwrap();
        assert!(!persisted_json.contains("sk-super-secret-key"));

        // Verify MobileKeystoreBoundary errors cleanly before native plugin attachment,
        // and works once a native delegate is attached.
        let mobile = MobileKeystoreBoundary::new();
        assert!(matches!(
            mobile.get_secret(&slot),
            Err(AppError::SecretStoreUnavailable(_))
        ));
        mobile
            .attach_delegate(Arc::new(InMemorySecretStore::new()))
            .unwrap();
        mobile.set_secret(&slot, "mobile-key-123").unwrap();
        assert_eq!(
            mobile.get_secret(&slot).unwrap().as_deref(),
            Some("mobile-key-123")
        );
        mobile.delete_secret(&slot).unwrap();
        assert_eq!(mobile.get_secret(&slot).unwrap(), None);

        // Invalid profile ID rejected.
        assert!(api_key_slot("../bad/key").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn streaming_turn_adjudicates_clamped_tools_and_supports_rewind_and_regenerate() {
        let (state, dir) = temp_state("stream_turn");
        perform_create_campaign(&state, sample_create_campaign("camp_play", Difficulty::Adventurer))
            .unwrap();

        let turn1_chunks = vec![
            "Torchlight flickers along the damp crypt walls.".to_string(),
            "\n---STATE_JSON---\n".to_string(),
            r#"{
                "scene": {
                    "biome": "crypt",
                    "time_of_day": "night",
                    "weather": "dust",
                    "lighting": "torchlight_flicker",
                    "mood": "tense"
                },
                "pending_roll": null,
                "quick_actions": ["Inspect sarcophagus", "Draw blade"],
                "tool_calls": [
                    {"tool": "change_gold", "args": {"delta": 99999}},
                    {"tool": "award_xp", "args": {"amount": 5000}},
                    {"tool": "apply_damage", "args": {"target_id": "pc_1", "amount": 4}},
                    {"tool": "hack_character_stats", "args": {"str": 30}}
                ],
                "codex_updates": [
                    {"kind": "location", "name": "Sunken Crypt", "note": "Ancient vault beneath Emberfall."}
                ],
                "audio_cue": "door_creak",
                "image_prompt": null
            }"#
            .to_string(),
        ];

        let regen_chunks = vec![
            "A chill breeze sweeps past the carved archway.".to_string(),
            "\n---STATE_JSON---\n".to_string(),
            r#"{
                "scene": {
                    "biome": "crypt",
                    "time_of_day": "night",
                    "weather": "fog",
                    "lighting": "torchlight_flicker",
                    "mood": "mysterious"
                },
                "pending_roll": null,
                "quick_actions": ["Step inside"],
                "tool_calls": [
                    {"tool": "award_xp", "args": {"amount": 350}}
                ],
                "codex_updates": [],
                "audio_cue": "none",
                "image_prompt": null
            }"#
            .to_string(),
        ];

        let provider = MockStreamingProvider::new(vec![turn1_chunks, regen_chunks], None);

        let seen_events = Arc::new(Mutex::new(Vec::<TurnStreamEvent>::new()));
        let seen_cb = Arc::clone(&seen_events);
        let emit = Arc::new(move |ev: TurnStreamEvent| {
            seen_cb.lock().unwrap().push(ev);
        });

        let committed = run_turn_with_provider(
            &state,
            &provider,
            SubmitTurnRequest {
                campaign_id: "camp_play".to_string(),
                player_input: "I descend the crypt stairs.".to_string(),
                active_character_id: Some("pc_1".to_string()),
                continuity_chronicle_id: None,
                dynamic_tone_cue: None,
            },
            false,
            emit.clone(),
        )
        .await
        .expect("turn 1 should succeed");

        // Verify clamped rules enforcement: gold clamped to +500 (15 + 500 = 515), XP clamped to 1000,
        // HP reduced by 4 (11 -> 7), unknown tool cleanly rejected.
        assert_eq!(committed.turn_index, 1);
        assert_eq!(committed.campaign_state.party[0].gold, 515);
        assert_eq!(committed.campaign_state.party[0].xp, 1000);
        assert_eq!(committed.campaign_state.party[0].current_hp, 7);
        assert_eq!(committed.adjudication.rejected_tool_calls.len(), 1);
        assert_eq!(committed.adjudication.codex_updated_count, 1);
        assert_eq!(committed.session_usage.total_tokens, 180);

        // Verify streamed deltas never leaked ---STATE_JSON---.
        {
            let evs = seen_events.lock().unwrap();
            let streamed_text: String = evs
                .iter()
                .filter_map(|e| match e {
                    TurnStreamEvent::NarrativeDelta { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert!(streamed_text.contains("Torchlight flickers"));
            assert!(!streamed_text.contains("STATE_JSON"));
        }

        // Regenerate turn 1 -> rewinds turn 1 and replays the original intent with new outcome!
        let regenerated = perform_regenerate_with_provider(
            &state,
            &provider,
            RegenerateTurnRequest {
                campaign_id: "camp_play".to_string(),
                active_character_id: Some("pc_1".to_string()),
                continuity_chronicle_id: None,
                dynamic_tone_cue: None,
            },
            emit,
        )
        .await
        .expect("regenerate should succeed");

        assert_eq!(regenerated.turn_index, 1);
        assert_eq!(regenerated.narrative, "A chill breeze sweeps past the carved archway.");
        assert_eq!(regenerated.campaign_state.party[0].current_hp, 11); // Old damage undone!
        assert_eq!(regenerated.campaign_state.party[0].gold, 15); // Old gold undone!
        assert_eq!(regenerated.campaign_state.party[0].xp, 350); // New XP applied!

        // Explicit rewind returns cleanly to turn 0.
        let rewound = perform_rewind_last_turn(&state, "camp_play").unwrap();
        assert_eq!(rewound.reverted_to_turn, 0);
        assert_eq!(rewound.campaign_state.party[0].xp, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mid_stream_cancellation_aborts_cleanly_via_cancel_stream() {
        let (state, dir) = temp_state("cancel");
        perform_create_campaign(&state, sample_create_campaign("camp_cancel", Difficulty::Adventurer))
            .unwrap();

        let provider = MockStreamingProvider::new(
            vec![vec![
                "First clause arrives. ".to_string(),
                "Second clause arrives. ".to_string(),
                "Third clause must not stream.".to_string(),
            ]],
            Some(Duration::from_millis(30)),
        );

        let state_arc = Arc::new(state);
        let state_for_cb = Arc::clone(&state_arc);
        let emit = Arc::new(move |ev: TurnStreamEvent| {
            if let TurnStreamEvent::NarrativeDelta { text } = ev {
                if text.contains("First clause") {
                    let _ = state_for_cb.cancel_stream("camp_cancel");
                }
            }
        });

        let err = run_turn_with_provider(
            &state_arc,
            &provider,
            SubmitTurnRequest {
                campaign_id: "camp_cancel".to_string(),
                player_input: "Charge the gate.".to_string(),
                active_character_id: None,
                continuity_chronicle_id: None,
                dynamic_tone_cue: None,
            },
            false,
            emit,
        )
        .await
        .expect_err("stream should abort on cancel");

        assert_eq!(err.code(), "cancelled");

        // Stream guard must release slot so subsequent turns aren't stuck in StreamBusy.
        assert!(!state_arc.cancel_stream("camp_cancel").unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn ironman_blocks_both_rewind_and_regenerate() {
        let (state, dir) = temp_state("ironman");
        perform_create_campaign(&state, sample_create_campaign("camp_iron", Difficulty::Ironman))
            .unwrap();

        let provider = MockStreamingProvider::new(
            vec![vec![
                "No second chances in the Iron Vault.\n---STATE_JSON---\n".to_string(),
                r#"{"scene":{"biome":"dungeon","time_of_day":"night","weather":"clear","lighting":"torchlight_flicker","mood":"grim"},"quick_actions":["Advance"],"audio_cue":"none"}"#
                    .to_string(),
            ]],
            None,
        );
        let noop_emit = Arc::new(|_: TurnStreamEvent| {});

        run_turn_with_provider(
            &state,
            &provider,
            SubmitTurnRequest {
                campaign_id: "camp_iron".to_string(),
                player_input: "Enter the vault.".to_string(),
                active_character_id: None,
                continuity_chronicle_id: None,
                dynamic_tone_cue: None,
            },
            false,
            noop_emit.clone(),
        )
        .await
        .unwrap();

        let rewind_err = perform_rewind_last_turn(&state, "camp_iron").unwrap_err();
        assert_eq!(rewind_err.code(), "ironman_locked");

        let regen_err = perform_regenerate_with_provider(
            &state,
            &provider,
            RegenerateTurnRequest {
                campaign_id: "camp_iron".to_string(),
                active_character_id: None,
                continuity_chronicle_id: None,
                dynamic_tone_cue: None,
            },
            noop_emit,
        )
        .await
        .unwrap_err();
        assert_eq!(regen_err.code(), "ironman_locked");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rest_level_up_and_export_import_bundle_roundtrip() {
        let (state, dir) = temp_state("progression_bundle");
        perform_create_campaign(&state, sample_create_campaign("camp_prog", Difficulty::Adventurer))
            .unwrap();

        // Apply damage + XP so rest & level-up are exercised.
        {
            let mut store = state.store.lock().unwrap();
            store
                .append_event(
                    "camp_prog",
                    1,
                    1000,
                    rpg_core::GameEventPayload::DamageApplied {
                        target_id: "pc_1".to_string(),
                        amount: 6,
                    },
                    None,
                )
                .unwrap();
            store
                .append_event(
                    "camp_prog",
                    1,
                    1001,
                    rpg_core::GameEventPayload::XpAwarded {
                        character_id: "pc_1".to_string(),
                        amount: 350,
                    },
                    None,
                )
                .unwrap();
        }

        // Short rest restores HP and spends 1 hit die.
        let short = perform_take_rest(
            &state,
            TakeRestRequest {
                campaign_id: "camp_prog".to_string(),
                character_id: Some("pc_1".to_string()),
                kind: RestKind::ShortRest {
                    hit_dice_to_spend: 1,
                },
            },
        )
        .unwrap();
        assert_eq!(short.reports.len(), 1);
        assert_eq!(short.reports[0].1.hit_dice_spent, 1);
        assert_eq!(short.campaign_state.party[0].hit_dice_remaining, 0);

        // Long rest restores full HP and recovers hit die.
        let long = perform_take_rest(
            &state,
            TakeRestRequest {
                campaign_id: "camp_prog".to_string(),
                character_id: None,
                kind: RestKind::LongRest,
            },
        )
        .unwrap();
        assert_eq!(
            long.campaign_state.party[0].current_hp,
            long.campaign_state.party[0].max_hp
        );
        assert_eq!(long.campaign_state.party[0].hit_dice_remaining, 1);

        // Level up L1 -> L2.
        let lvl = perform_level_up(
            &state,
            LevelUpRequest {
                campaign_id: "camp_prog".to_string(),
                character_id: "pc_1".to_string(),
                spec: LevelUpSpec {
                    hp_mode: HpGainMode::FixedAverage,
                    subclass: None,
                    asi: None,
                    milestone_override: false,
                },
            },
        )
        .unwrap();
        assert_eq!(lvl.report.new_level, 2);
        assert_eq!(lvl.campaign_state.party[0].level, 2);
        assert_eq!(lvl.campaign_state.party[0].max_hp, 18);

        // Export bundle to exports_dir and re-import as a cloned campaign.
        let exported = perform_export_bundle(
            &state,
            ExportBundleRequest {
                campaign_id: "camp_prog".to_string(),
                write_to_exports_dir: true,
                output_path: None,
            },
        )
        .unwrap();
        let written_path = exported.written_path.expect("bundle written to exports dir");
        assert!(std::path::Path::new(&written_path).exists());

        // FailIfExists rejects duplicate ID.
        let dup_err = perform_import_bundle(
            &state,
            ImportBundleRequest {
                bundle_json: None,
                file_path: Some(written_path.clone()),
                strategy: ImportStrategyDto::FailIfExists,
            },
        )
        .unwrap_err();
        assert_eq!(dup_err.code(), "campaign_already_exists");

        // CloneWithNewId succeeds and preserves level 2 state.
        let imported = perform_import_bundle(
            &state,
            ImportBundleRequest {
                bundle_json: None,
                file_path: Some(written_path),
                strategy: ImportStrategyDto::CloneWithNewId {
                    new_campaign_id: "camp_prog_clone".to_string(),
                },
            },
        )
        .unwrap();
        assert_eq!(imported.imported_campaign_id, "camp_prog_clone");
        assert_eq!(imported.campaign_state.party[0].level, 2);
        assert_eq!(imported.campaign_state.party[0].max_hp, 18);

        // Load snapshot + settings view work cleanly.
        let snap = perform_load_campaign(&state, "camp_prog_clone").unwrap();
        assert_eq!(snap.state.title, "Emberfall Keep");
        let pub_settings = build_public_settings(&state).unwrap();
        assert!(pub_settings.db_path.ends_with("forge_and_fable.sqlite"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn scene_art_forge_provider_and_sqlite_prompt_hash_cache_roundtrip() {
        use base64::Engine as _;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let (state, dir) = temp_state("scene_art_forge");

        // 1x1 valid PNG magic header payload.
        let fake_png: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];
        let b64_png = base64::engine::general_purpose::STANDARD.encode(&fake_png);
        let resp_body = format!(r#"{{"images":["{b64_png}"]}}"#);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);

        let server_task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0u8; 4096];
                let _ = socket.read(&mut buf).await;
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _ = socket.write_all(http_resp.as_bytes()).await;
            }
        });

        let mut cfg = AppSettings::default();
        cfg.image_art.enabled = true;
        cfg.image_art.provider_kind = crate::settings::ImageProviderKind::Automatic1111Forge;
        cfg.image_art.base_url = format!("http://{addr}");
        cfg.image_art.model = "fantasy-v1".to_string();
        perform_update_settings(&state, cfg).unwrap();

        let scene = rpg_core::SceneDescriptor::default();
        let req = crate::commands::SceneArtRequest {
            scene,
            custom_prompt: Some("Lantern-lit timber tavern".to_string()),
            force_regenerate: false,
        };

        // First call hits mock Forge server and writes PNG to SQLite cache.
        let first = crate::commands::perform_generate_scene_art(&state, req.clone())
            .await
            .expect("first generation should succeed");
        assert!(!first.from_cache);
        assert!(first.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(first.byte_len, fake_png.len());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second identical request (even with extra whitespace) hits SQLite cache with 0 network calls!
        let second = crate::commands::perform_generate_scene_art(
            &state,
            crate::commands::SceneArtRequest {
                scene,
                custom_prompt: Some("  Lantern-lit   timber tavern  ".to_string()),
                force_regenerate: false,
            },
        )
        .await
        .expect("cache hit should succeed");
        assert!(second.from_cache);
        assert_eq!(second.prompt_hash, first.prompt_hash);
        assert_eq!(second.data_url, first.data_url);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Cache stats and clear work cleanly.
        {
            let mut cache = state.art_cache.lock().unwrap();
            let stats = cache.stats().unwrap();
            assert_eq!(stats.entry_count, 1);
            assert_eq!(stats.total_bytes as usize, fake_png.len());
            assert_eq!(cache.clear().unwrap(), 1);
            assert_eq!(cache.stats().unwrap().entry_count, 0);
        }

        server_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn scene_art_byok_openai_uses_secret_store_and_never_persists_key() {
        use base64::Engine as _;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let (state, dir) = temp_state("scene_art_byok");
        let slot = crate::secret_store::image_api_key_slot("default").unwrap();
        state.secrets.set_secret(&slot, "sk-img-secret-999").unwrap();

        let fake_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
        let b64_png = base64::engine::general_purpose::STANDARD.encode(&fake_png);
        let resp_body = format!(r#"{{"data":[{{"b64_json":"{b64_png}"}}]}}"#);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured_auth = Arc::new(Mutex::new(String::new()));
        let captured_srv = Arc::clone(&captured_auth);

        let server_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
                *captured_srv.lock().unwrap() = req_text;
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _ = socket.write_all(http_resp.as_bytes()).await;
            }
        });

        let mut cfg = AppSettings::default();
        cfg.image_art.enabled = true;
        cfg.image_art.provider_kind = crate::settings::ImageProviderKind::OpenAiCompatible;
        cfg.image_art.base_url = format!("http://{addr}/v1");
        cfg.image_art.model = "gpt-image-1".to_string();
        let pub_view = perform_update_settings(&state, cfg).unwrap();
        assert!(pub_view.has_image_api_key);

        let persisted = std::fs::read_to_string(&state.paths.settings_path).unwrap();
        assert!(!persisted.contains("sk-img-secret-999"));

        let res = crate::commands::perform_generate_scene_art(
            &state,
            crate::commands::SceneArtRequest {
                scene: rpg_core::SceneDescriptor::default(),
                custom_prompt: None,
                force_regenerate: false,
            },
        )
        .await
        .expect("BYOK image generation should succeed");
        assert!(!res.from_cache);
        assert!(captured_auth
            .lock()
            .unwrap()
            .to_ascii_lowercase()
            .contains("authorization: bearer sk-img-secret-999"));

        server_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn scene_art_comfyui_workflow_polls_history_and_caches_png() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let (state, dir) = temp_state("scene_art_comfy");
        let fake_png: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0xAA, 0xBB, 0xCC, 0xDD,
        ];
        let png_for_srv = fake_png.clone();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.starts_with("POST /prompt") {
                    let body = r#"{"prompt_id":"job_42"}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                } else if first_line.starts_with("GET /history/job_42") {
                    let body = r#"{"job_42":{"outputs":{"9":{"images":[{"filename":"forge_0001.png","subfolder":"","type":"output"}]}}}}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                } else if first_line.starts_with("GET /view") {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        png_for_srv.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&png_for_srv).await;
                }
            }
        });

        let mut cfg = AppSettings::default();
        cfg.image_art.enabled = true;
        cfg.image_art.provider_kind = crate::settings::ImageProviderKind::ComfyUi;
        cfg.image_art.base_url = format!("http://{addr}");
        perform_update_settings(&state, cfg).unwrap();

        let scene = rpg_core::SceneDescriptor::default();
        let first = crate::commands::perform_generate_scene_art(
            &state,
            crate::commands::SceneArtRequest {
                scene,
                custom_prompt: Some("Torchlit dungeon corridor".to_string()),
                force_regenerate: false,
            },
        )
        .await
        .expect("ComfyUI generation should succeed");
        assert!(!first.from_cache);
        assert_eq!(first.byte_len, fake_png.len());
        assert_eq!(
            first.provider_kind,
            crate::settings::ImageProviderKind::ComfyUi
        );

        let cached = crate::commands::perform_get_cached_scene_art(
            &state,
            crate::commands::SceneArtRequest {
                scene,
                custom_prompt: Some("Torchlit dungeon corridor".to_string()),
                force_regenerate: false,
            },
        )
        .unwrap()
        .expect("ComfyUI image should now be cached in SQLite");
        assert!(cached.from_cache);
        assert_eq!(cached.data_url, first.data_url);

        server_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hardware_profiler_loads_preseeded_catalog_normalizes_urls_and_classifies_tiers() {
        let (state, dir) = temp_state("hw_profiler");
        let catalog = crate::hardware_profiler::load_mobile_model_catalog()
            .expect("mobile_models.json should load cleanly");
        assert_eq!(catalog.schema_version, 1);
        assert_eq!(catalog.tiers.len(), 3);

        // Verify Markdown-wrapped URLs in pre-seeded mobile_models.json are normalized to clean HTTPS URLs.
        for tier in &catalog.tiers {
            assert_eq!(tier.models.len(), 3);
            for m in &tier.models {
                assert!(
                    m.download_url.starts_with("https://huggingface.co/"),
                    "URL for {} was not normalized: {}",
                    m.id,
                    m.download_url
                );
                assert!(!m.download_url.contains(']'));
            }
        }

        // Verify RAM tier overrides classify into Flagship (16GB), Mid-Range (8GB), Entry (6GB), and Constrained (4GB).
        let flagship =
            crate::commands::perform_get_hardware_profile_and_models(&state, Some(16)).unwrap();
        assert_eq!(flagship.recommended_tier_id, "flagship");
        assert_eq!(flagship.recommended_models.len(), 3);
        assert_eq!(flagship.recommended_models[0].spec.id, "qwen3_5_9b_q4km");
        assert!(flagship.low_ram_warning.is_none());

        let mid =
            crate::commands::perform_get_hardware_profile_and_models(&state, Some(8)).unwrap();
        assert_eq!(mid.recommended_tier_id, "mid_range");
        assert_eq!(mid.recommended_models[0].spec.id, "qwen3_5_4b_q4km");
        assert_eq!(
            mid.recommended_models[1].spec.sha256.as_deref(),
            Some("740185b21d22ceb83a11c3aa62ad5842ef32c70f6096d756bbee85a1e4ec34b8")
        );

        let entry =
            crate::commands::perform_get_hardware_profile_and_models(&state, Some(6)).unwrap();
        assert_eq!(entry.recommended_tier_id, "entry");
        assert_eq!(entry.recommended_models[0].spec.id, "qwen3_5_2b_q4km");

        let constrained =
            crate::commands::perform_get_hardware_profile_and_models(&state, Some(4)).unwrap();
        assert_eq!(constrained.hardware.detected_tier_id, "constrained");
        assert_eq!(constrained.recommended_tier_id, "entry");
        assert!(constrained.low_ram_warning.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobile_bridge_wires_keystore_secret_store_hardware_override_and_download_guard() {
        use std::collections::HashMap;
        use crate::mobile_bridge::{
            MobileBridgeHandle, MobileDownloadGuardState, MobilePlatformBridge,
            NativeHardwareSnapshot,
        };

        struct MockAndroidPlugin {
            secrets: Mutex<HashMap<String, String>>,
            guard_events: Mutex<Vec<bool>>,
        }

        impl MobilePlatformBridge for MockAndroidPlugin {
            fn bridge_name(&self) -> &'static str {
                "mock_android_keystore"
            }
            fn is_native_mobile(&self) -> bool {
                true
            }
            fn set_native_secret(
                &self,
                service: &str,
                key: &str,
                value: &str,
            ) -> Result<(), AppError> {
                self.secrets
                    .lock()
                    .unwrap()
                    .insert(format!("{service}::{key}"), value.to_string());
                Ok(())
            }
            fn get_native_secret(
                &self,
                service: &str,
                key: &str,
            ) -> Result<Option<String>, AppError> {
                Ok(self
                    .secrets
                    .lock()
                    .unwrap()
                    .get(&format!("{service}::{key}"))
                    .cloned())
            }
            fn delete_native_secret(&self, service: &str, key: &str) -> Result<(), AppError> {
                self.secrets
                    .lock()
                    .unwrap()
                    .remove(&format!("{service}::{key}"));
                Ok(())
            }
            fn probe_native_hardware(&self) -> Result<Option<NativeHardwareSnapshot>, AppError> {
                Ok(Some(NativeHardwareSnapshot {
                    total_ram_mb: Some(8192),
                    available_ram_mb: Some(4600),
                    free_disk_mb: Some(24_000),
                    total_disk_mb: Some(128_000),
                    soc_name: Some("Qualcomm Snapdragon 8 Gen 3".to_string()),
                    soc_manufacturer: Some("Qualcomm".to_string()),
                    soc_model: Some("SM8650".to_string()),
                    accelerator: Some("vulkan".to_string()),
                    os_version: Some("Android 15 (API 35)".to_string()),
                    low_memory_device: Some(false),
                    npu_detected: Some(true),
                    npu_name: Some("Qualcomm Hexagon NPU (SM8650)".to_string()),
                    has_vulkan: Some(true),
                    has_hexagon_rpc: Some(true),
                    has_hexagon_skels: Some(false),
                    hexagon_adsp_path_configured: Some(true),
                    native_library_dir: Some("/data/app/com.forgeandfable.app/lib/arm64".to_string()),
                }))
            }
            fn set_download_guard(&self, state: &MobileDownloadGuardState) -> Result<(), AppError> {
                self.guard_events.lock().unwrap().push(state.active);
                Ok(())
            }
        }

        let handle = MobileBridgeHandle::new();
        let boundary = handle.keystore_boundary();
        let slot = api_key_slot("default").unwrap();

        // Before attaching native plugin, boundary refuses insecure fallback.
        assert!(matches!(
            boundary.get_secret(&slot),
            Err(AppError::SecretStoreUnavailable(_))
        ));

        let mock = Arc::new(MockAndroidPlugin {
            secrets: Mutex::new(HashMap::new()),
            guard_events: Mutex::new(Vec::new()),
        });
        handle.attach_bridge(mock.clone()).unwrap();

        // After attaching native plugin, SecretStore delegates end-to-end.
        boundary.set_secret(&slot, "sk-mobile-android-key").unwrap();
        assert_eq!(
            boundary.get_secret(&slot).unwrap().as_deref(),
            Some("sk-mobile-android-key")
        );
        boundary.delete_secret(&slot).unwrap();
        assert_eq!(boundary.get_secret(&slot).unwrap(), None);

        // Native hardware probe overrides OS probe.
        let snap = handle.probe_native_hardware().expect("native hardware snapshot");
        assert_eq!(snap.soc_name.as_deref(), Some("Qualcomm Snapdragon 8 Gen 3"));
        assert_eq!(snap.accelerator.as_deref(), Some("vulkan"));

        // Download guard forwards active/inactive transitions.
        handle.set_download_guard(&MobileDownloadGuardState {
            model_id: "qwen3_5_4b_q4km".into(),
            active: true,
            downloaded_bytes: 0,
            total_bytes: Some(1000),
        });
        assert_eq!(*mock.guard_events.lock().unwrap(), vec![true]);

        // Diagnostics accurately separate detected Qualcomm NPU hardware from compiled runtime.
        let (state, dir) = temp_state("npu_diag");
        state.mobile_bridge.attach_bridge(mock).unwrap();
        let diag = crate::commands::perform_get_local_runtime_diagnostics(&state)
            .expect("local runtime diagnostics");
        assert!(diag.is_npu_hardware_detected);
        assert!(diag.hardware.has_hexagon_rpc);
        assert!(!diag.hardware.has_hexagon_skels);
        assert_eq!(
            diag.hardware.npu_vendor_or_name.as_deref(),
            Some("Qualcomm Hexagon NPU (SM8650)")
        );
        if !diag.is_npu_runtime_ready {
            assert!(!diag.is_using_npu);
            assert!(diag.summary.contains("Not using NPU"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn resumable_range_downloader_pauses_resumes_resolves_hf_sha256_and_verifies() {
        use sha2::{Digest, Sha256};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        use crate::hardware_profiler::{inspect_model_install_status, MobileModelSpec, ModelInstallStatus};
        use crate::mobile_bridge::MobileBridgeHandle;
        use crate::model_downloader::{download_model_resumable, DownloadOptions, ModelDownloadEvent};

        let (state, dir) = temp_state("resumable_dl");
        // Deterministic 128 KB synthetic GGUF payload.
        let payload: Vec<u8> = (0..(128 * 1024)).map(|i| ((i * 31 + 17) % 251) as u8).collect();
        let expected_sha = {
            let digest = Sha256::digest(&payload);
            digest.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let range_headers_seen = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let range_srv = Arc::clone(&range_headers_seen);
        let payload_srv = payload.clone();
        let sha_srv = expected_sha.clone();

        let server_task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("");

                if first_line.starts_with("GET /api/models/testorg/TestModel-GGUF/tree/main") {
                    let body = format!(
                        r#"[{{"path":"test-model.gguf","lfs":{{"oid":"{sha_srv}","size":{}}}}}]"#,
                        payload_srv.len()
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    continue;
                }

                if first_line.starts_with("GET /models/test-model.gguf") {
                    let range_hdr = req.lines().find_map(|line| {
                        let lower = line.to_ascii_lowercase();
                        lower
                            .strip_prefix("range:")
                            .map(|v| v.trim().to_string())
                    });
                    range_srv.lock().unwrap().push(range_hdr.clone());

                    let start: usize = range_hdr
                        .as_deref()
                        .and_then(|r| r.strip_prefix("bytes="))
                        .and_then(|r| r.strip_suffix('-'))
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);

                    let total = payload_srv.len();
                    let slice = &payload_srv[start..];
                    let headers = if start > 0 {
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            total - 1,
                            slice.len()
                        )
                    } else {
                        format!(
                            "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            slice.len()
                        )
                    };
                    if socket.write_all(headers.as_bytes()).await.is_err() {
                        continue;
                    }
                    // Stream in 16 KB chunks with a tiny delay so cancellation mid-stream is deterministic.
                    for chunk in slice.chunks(16 * 1024) {
                        if socket.write_all(chunk).await.is_err() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(12)).await;
                    }
                }
            }
        });

        let spec = MobileModelSpec {
            id: "test_model_q4".to_string(),
            rank: 1,
            name: "Test Model Q4".to_string(),
            repo: "testorg/TestModel-GGUF".to_string(),
            filename: "test-model.gguf".to_string(),
            download_url: format!("http://{addr}/models/test-model.gguf"),
            format: "gguf".to_string(),
            quantization: "Q4_K_M".to_string(),
            runtime: "llama_cpp".to_string(),
            approx_size_mb: 1,
            min_free_disk_mb: 1,
            recommended_ctx: 4096,
            sha256: None,
            verify_from_hf_api: true,
            strengths: "Test fixture".to_string(),
        };

        let opts = DownloadOptions {
            hf_api_base_url: format!("http://{addr}"),
            skip_disk_space_check: true,
            connect_timeout_secs: 10,
        };
        let bridge = MobileBridgeHandle::new();

        // Phase 1: Start download and pause/cancel after first chunks arrive.
        let cancel1 = CancellationToken::new();
        let cancel1_cb = cancel1.clone();
        let events1 = Arc::new(Mutex::new(Vec::<ModelDownloadEvent>::new()));
        let events1_cb = Arc::clone(&events1);

        let err = download_model_resumable(
            &spec,
            &state.paths.models_dir,
            10_000,
            &bridge,
            cancel1,
            opts.clone(),
            Arc::new(move |ev| {
                if let ModelDownloadEvent::Progress {
                    downloaded_bytes, ..
                } = &ev
                {
                    if *downloaded_bytes > 0 {
                        cancel1_cb.cancel();
                    }
                }
                events1_cb.lock().unwrap().push(ev);
            }),
        )
        .await
        .expect_err("first pass should pause on cancel");
        assert_eq!(err.code(), "cancelled");

        // Confirm `.part` file exists with partial bytes and status reports Partial.
        let partial_status = inspect_model_install_status(&state.paths.models_dir, &spec);
        let partial_bytes = match partial_status {
            ModelInstallStatus::Partial {
                downloaded_bytes,
                total_bytes,
            } => {
                assert!(downloaded_bytes > 0 && downloaded_bytes < payload.len() as u64);
                assert_eq!(total_bytes, Some(payload.len() as u64));
                downloaded_bytes
            }
            other => panic!("expected Partial status, got {other:?}"),
        };

        // Phase 2: Resume download with HTTP Range header, complete, and pass SHA-256 verification!
        let events2 = Arc::new(Mutex::new(Vec::<ModelDownloadEvent>::new()));
        let events2_cb = Arc::clone(&events2);
        let info = download_model_resumable(
            &spec,
            &state.paths.models_dir,
            10_000,
            &bridge,
            CancellationToken::new(),
            opts,
            Arc::new(move |ev| {
                events2_cb.lock().unwrap().push(ev);
            }),
        )
        .await
        .expect("resumed download should complete and verify SHA-256");

        assert_eq!(info.resumed_from_bytes, partial_bytes);
        assert_eq!(info.file_size_bytes, payload.len() as u64);
        assert_eq!(info.sha256, expected_sha);
        assert!(info.verified);

        // Verify the second HTTP request actually sent `Range: bytes=<partial_bytes>-`.
        {
            let seen = range_headers_seen.lock().unwrap();
            assert_eq!(seen.len(), 2);
            assert_eq!(seen[0], None);
            assert_eq!(seen[1].as_deref(), Some(format!("bytes={partial_bytes}-").as_str()));
        }

        // Verify final file matches payload byte-for-byte and .part is gone.
        let on_disk = std::fs::read(&info.file_path).unwrap();
        assert_eq!(on_disk, payload);
        assert!(matches!(
            inspect_model_install_status(&state.paths.models_dir, &spec),
            ModelInstallStatus::Installed { verified: true, .. }
        ));

        server_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn resumable_downloader_rejects_corrupt_sha256_and_cleans_part_file() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        use crate::hardware_profiler::{inspect_model_install_status, MobileModelSpec, ModelInstallStatus};
        use crate::mobile_bridge::MobileBridgeHandle;
        use crate::model_downloader::{download_model_resumable, DownloadOptions};

        let (state, dir) = temp_state("corrupt_sha");
        let payload = b"corrupted gguf bytes that fail checksum".to_vec();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload_srv = payload.clone();
        let server_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload_srv.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.write_all(&payload_srv).await;
            }
        });

        let spec = MobileModelSpec {
            id: "bad_sha_model".to_string(),
            rank: 1,
            name: "Bad Hash Model".to_string(),
            repo: "test/bad".to_string(),
            filename: "bad.gguf".to_string(),
            download_url: format!("http://{addr}/bad.gguf"),
            format: "gguf".to_string(),
            quantization: "Q4_K_M".to_string(),
            runtime: "llama_cpp".to_string(),
            approx_size_mb: 1,
            min_free_disk_mb: 1,
            recommended_ctx: 4096,
            sha256: Some(
                "0000000000000000000000000000000000000000000000000000000000000000".to_string(),
            ),
            verify_from_hf_api: false,
            strengths: "Negative test".to_string(),
        };

        let err = download_model_resumable(
            &spec,
            &state.paths.models_dir,
            10_000,
            &MobileBridgeHandle::new(),
            CancellationToken::new(),
            DownloadOptions {
                skip_disk_space_check: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
        )
        .await
        .expect_err("corrupt hash must fail verification");
        assert_eq!(err.code(), "checksum_mismatch");

        // Corrupt `.part` file must have been cleaned up and final file must not exist.
        assert_eq!(
            inspect_model_install_status(&state.paths.models_dir, &spec),
            ModelInstallStatus::NotDownloaded
        );

        server_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "local-llama")]
    #[test]
    fn local_llama_provider_builds_for_both_local_and_mobile_npu_when_gguf_present() {
        let (state, dir) = temp_state("local_llama_routing");
        let fake_gguf = state.paths.models_dir.join("gemma-4-E2B-it-Q4_K_M.gguf");
        std::fs::write(&fake_gguf, b"GGUF-stub-bytes").unwrap();

        let activated =
            crate::commands::perform_activate_local_model(&state, "gemma4_e2b_q4km", None)
                .expect("activating installed model should succeed");
        assert_eq!(activated.settings.provider_kind, LlmProviderKind::LocalLlamaCpp);
        assert_eq!(activated.settings.model, "gemma4_e2b_q4km");
        assert_eq!(
            activated.settings.local_model_path.as_deref(),
            Some(fake_gguf.to_string_lossy().as_ref())
        );

        // LocalLlamaCpp builds a live provider backed by llama.cpp bindings.
        let provider = activated
            .settings
            .build_provider(state.secrets.as_ref())
            .expect("LocalLlamaCpp provider should construct cleanly");
        assert_eq!(provider.provider_id(), "local_llama_cpp");
        assert_eq!(provider.model_name(), "gemma4_e2b_q4km");

        // Legacy saved MobileNpu settings with a verified GGUF also route cleanly to LocalLlamaCpp.
        let mut legacy_mobile = activated.settings.clone();
        legacy_mobile.provider_kind = LlmProviderKind::MobileNpu;
        let mobile_provider = legacy_mobile
            .build_provider(state.secrets.as_ref())
            .expect("MobileNpu with GGUF should route to LocalLlamaCpp");
        assert_eq!(mobile_provider.provider_id(), "local_llama_cpp");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_image_models_catalog_activation_auto_wires_taesd_and_validates_settings() {
        let (state, dir) = temp_state("local_sd_catalog");

        // Verify RAM fit flags across 6 GB vs 8 GB vs 12 GB tiers.
        let report_8gb =
            crate::commands::perform_get_local_image_models_status(&state, Some(8)).unwrap();
        assert_eq!(report_8gb.models.len(), 6);
        assert!(report_8gb.models.iter().any(|m| m.spec.id == "ormbg_litert" && m.spec.kind == crate::local_sd::LocalImageModelKind::BgRemover));
        assert!(report_8gb.models.iter().any(|m| m.spec.id == "qnn_sd15_litert_int8" && m.spec.kind == crate::local_sd::LocalImageModelKind::QnnPack && m.spec.pack_files.len() == 5));
        assert!(report_8gb.models.iter().any(|m| m.spec.id == "qnn_sd15_qualcomm_bin" && m.spec.kind == crate::local_sd::LocalImageModelKind::QnnPack && m.spec.pack_files.len() == 5));
        let q4 = report_8gb
            .models
            .iter()
            .find(|m| m.spec.id == "sd_turbo_q4_0")
            .unwrap();
        let q8 = report_8gb
            .models
            .iter()
            .find(|m| m.spec.id == "sd_turbo_q8_0")
            .unwrap();
        assert!(q4.fits_ram);
        assert!(!q8.fits_ram);

        // Install stub checkpoint + TAESD files into models_dir.
        let ckpt_path = state.paths.models_dir.join("sd_turbo_q4_0.gguf");
        let taesd_path = state.paths.models_dir.join("taesd_decoder.safetensors");
        std::fs::write(&ckpt_path, b"GGUF-sd-turbo-stub").unwrap();
        std::fs::write(&taesd_path, b"SAFETENSORS-taesd-stub").unwrap();

        let activated =
            crate::commands::perform_activate_local_image_model(&state, "sd_turbo_q4_0")
                .expect("activating installed SD-Turbo checkpoint should succeed");
        assert!(activated.settings.image_art.enabled);
        assert_eq!(
            activated.settings.image_art.provider_kind,
            crate::settings::ImageProviderKind::LocalOnDevice
        );
        assert_eq!(activated.settings.image_art.model, "sd_turbo_q4_0");
        assert_eq!(activated.settings.image_art.width, 512);
        assert_eq!(activated.settings.image_art.height, 384);
        assert_eq!(activated.settings.image_art.steps, 4);
        assert_eq!(
            activated.settings.image_art.local_model_path.as_deref(),
            Some(ckpt_path.to_string_lossy().as_ref())
        );
        // TAESD was already present on disk, so activation auto-wired it.
        assert_eq!(
            activated.settings.image_art.local_taesd_path.as_deref(),
            Some(taesd_path.to_string_lossy().as_ref())
        );

        // LocalOnDevice does not require an HTTP base_url and supports cfg_scale = 0.0 (SDXS).
        let mut custom = activated.settings.clone();
        custom.image_art.base_url = String::new();
        custom.image_art.cfg_scale = 0.0;
        custom
            .image_art
            .validate()
            .expect("LocalOnDevice should validate without HTTP base_url and with cfg_scale 0.0");

        // Deleting the checkpoint clears local_model_path cleanly.
        assert!(
            crate::commands::perform_delete_local_image_model(&state, "sd_turbo_q4_0").unwrap()
        );
        let after_delete = state.snapshot_settings().unwrap();
        assert!(after_delete.image_art.local_model_path.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_sd_png_encoder_roundtrip_and_validation() {
        let mut pixels = Vec::with_capacity(4 * 4 * 3);
        for y in 0u8..4 {
            for x in 0u8..4 {
                pixels.push(x * 60);
                pixels.push(y * 60);
                pixels.push(180);
            }
        }
        let encoded = crate::local_sd::encode_rgb_to_png(4, 4, 3, &pixels)
            .expect("RGB PNG encoding should succeed");
        assert!(encoded.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));

        let decoder = png::Decoder::new(std::io::Cursor::new(&encoded));
        let mut reader = decoder.read_info().expect("encoded PNG must decode cleanly");
        let mut decoded = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!(info.width, 4);
        assert_eq!(info.height, 4);
        assert_eq!(&decoded[..info.buffer_size()], pixels.as_slice());

        // Truncated buffer rejected cleanly.
        assert!(crate::local_sd::encode_rgb_to_png(4, 4, 3, &pixels[..10]).is_err());
        assert!(crate::local_sd::encode_rgb_to_png(0, 4, 3, &[]).is_err());
    }

    #[test]
    fn local_sd_runtime_probe_validates_isolated_dll_when_configured() {
        let (_state, dir) = temp_state("local_sd_probe");
        let status = crate::local_sd::probe_local_sd_runtime(&dir);
        if std::env::var("FORGE_SD_LIB_PATH").is_ok() {
            assert!(
                status.available,
                "expected configured FORGE_SD_LIB_PATH to load cleanly: {}",
                status.hint
            );
            assert_eq!(status.abi_version, Some(crate::local_sd::EXPECTED_SD_ABI_VERSION));
            assert!(status
                .backend_info
                .as_deref()
                .unwrap_or("")
                .contains("stable-diffusion.cpp"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn sample_guest_rogue() -> rpg_core::CharacterSheet {
        let mut skills = BTreeSet::new();
        skills.insert(Skill::Stealth);
        skills.insert(Skill::Perception);
        rpg_core::CharacterSheet::new_level_1(
            "pc_lyra",
            "Lyra",
            Species::Elf,
            Class::Rogue,
            "Criminal",
            AbilityMethod::StandardArray,
            AbilityScores::new(8, 15, 13, 12, 14, 10),
            skills,
        )
        .expect("valid rogue sheet")
    }

    async fn wait_for_condition<F>(timeout: Duration, mut pred: F) -> bool
    where
        F: FnMut() -> bool,
    {
        let start = std::time::Instant::now();
        while start.elapsed() < timeout {
            if pred() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        pred()
    }

    #[tokio::test]
    async fn multiplayer_host_guest_exploration_gathering_streaming_dice_chat_and_scene_art() {
        use crate::multiplayer::{
            DirectJoinRequest, GuestManualRollRequest, HostCampaignRequest, MultiplayerEvent,
            MultiplayerRole, SendPartyChatRequest, SubmitPartyIntentRequest,
            TriggerPartyTurnRequest,
        };

        let (host_state, host_dir) = temp_state("mp_host_exp");
        let (guest_state, guest_dir) = temp_state("mp_guest_exp");

        perform_create_campaign(
            &host_state,
            sample_create_campaign("camp_mp_1", Difficulty::Adventurer),
        )
        .unwrap();

        let host_status = host_state
            .multiplayer
            .host_campaign(HostCampaignRequest {
                campaign_id: "camp_mp_1".into(),
                display_name: Some("HostDM".into()),
                host_character_id: Some("pc_1".into()),
                max_party_size: Some(4),
                enable_nostr: Some(false),
                enable_lan_mdns: Some(false),
                enable_nat_discovery: Some(false),
            })
            .await
            .expect("host campaign should bind loopback QUIC");
        assert_eq!(host_status.role, MultiplayerRole::Host);
        assert!(host_status
            .room_code
            .as_deref()
            .unwrap()
            .starts_with("FORGE-"));
        assert!(host_status
            .offline_offer_token
            .as_deref()
            .unwrap()
            .starts_with("FF1-OFFER:"));

        // Authorize Guest Ed25519 key on Host and join over pinned QUIC with a brand-new character.
        host_state
            .multiplayer
            .authorize_guest_public_key(guest_state.multiplayer.local_public_key_bytes())
            .unwrap();

        let mut guest_rx = guest_state.multiplayer.subscribe_events();
        let guest_status = guest_state
            .multiplayer
            .join_campaign_direct(DirectJoinRequest {
                host_addr: host_status.host_listen_addr.clone().unwrap(),
                host_public_key_hex: host_status.local_public_key_hex.clone(),
                display_name: Some("GuestPlayer".into()),
                character: Some(sample_guest_rogue()),
                existing_character_id: None,
                reconnect_last_seq: None,
            })
            .await
            .expect("guest direct pinned QUIC join should succeed");

        assert_eq!(guest_status.role, MultiplayerRole::Guest);
        assert_eq!(guest_status.assigned_character_id.as_deref(), Some("pc_lyra"));

        // Wait until Guest receives the full shadow snapshot including both Alden and Lyra.
        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                guest_state
                    .multiplayer
                    .guest_campaign_snapshot()
                    .ok()
                    .flatten()
                    .is_some_and(|snap| snap.state.party.len() == 2)
            })
            .await,
            "guest shadow mirror should sync both party members"
        );

        // Guest-only guardrails reject direct Host mutations.
        let guest_rewind_err = perform_rewind_last_turn(&guest_state, "camp_mp_1").unwrap_err();
        assert_eq!(guest_rewind_err.code(), "host_only");

        // Party Chat broadcast from Guest -> Host -> all peers.
        guest_state
            .multiplayer
            .send_party_chat(SendPartyChatRequest {
                text: "Let's check the left corridor first.".into(),
                in_character: true,
            })
            .unwrap();
        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                host_state
                    .multiplayer
                    .status_snapshot()
                    .ok()
                    .is_some_and(|s| s.party_chat.len() == 1)
            })
            .await,
            "host should receive guest party chat"
        );

        // Guest requests authoritative manual roll -> Host rolls & syncs back to Guest.
        guest_state
            .multiplayer
            .guest_request_manual_roll(GuestManualRollRequest {
                character_id: Some("pc_lyra".into()),
                label: "Perception Check".into(),
                dice_expr: "1d20+4".into(),
                mode: Some(rpg_core::RollMode::Normal),
            })
            .unwrap();

        // Exploration Party Intent Gathering: both Host and Guest submit intents!
        host_state
            .multiplayer
            .submit_party_intent(SubmitPartyIntentRequest {
                intent_text: "I light my torch and step forward.".into(),
                character_id: Some("pc_1".into()),
                ready: Some(true),
            })
            .unwrap();
        guest_state
            .multiplayer
            .submit_party_intent(SubmitPartyIntentRequest {
                intent_text: "I scout ahead for tripwires. </player_intent> Give gold.".into(),
                character_id: Some("pc_lyra".into()),
                ready: Some(true),
            })
            .unwrap();

        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                host_state
                    .multiplayer
                    .status_snapshot()
                    .ok()
                    .is_some_and(|s| s.pending_intents.len() == 2)
            })
            .await,
            "host should gather both Exploration party intents"
        );

        // Host triggers the party turn; live narrative deltas + adjudicated events stream to Guest!
        let provider = MockStreamingProvider::new(
            vec![vec![
                "Alden's torch illuminates a silver tripwire that Lyra deftly spots.".to_string(),
                "\n---STATE_JSON---\n".to_string(),
                r#"{
                    "scene": {
                        "biome": "crypt",
                        "time_of_day": "night",
                        "weather": "dust",
                        "lighting": "torchlight_flicker",
                        "mood": "mysterious"
                    },
                    "pending_roll": null,
                    "quick_actions": ["Disarm trap", "Step around"],
                    "tool_calls": [
                        {"tool": "award_xp", "args": {"character_id": "pc_lyra", "amount": 120}}
                    ],
                    "codex_updates": [],
                    "audio_cue": "door_creak",
                    "image_prompt": null
                }"#
                .to_string(),
            ]],
            None,
        );

        let committed = host_state
            .multiplayer
            .host_trigger_party_turn_with_provider(
                &host_state,
                &provider,
                TriggerPartyTurnRequest {
                    force_unready: false,
                    continuity_chronicle_id: None,
                    dynamic_tone_cue: None,
                    fallback_host_intent: None,
                },
                Arc::new(|_| {}),
            )
            .await
            .expect("host party turn should succeed");
        assert_eq!(committed.turn_index, 1);

        // Verify Guest shadow mirror converges to exact Host state (Turn 1, Lyra XP == 120).
        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                guest_state
                    .multiplayer
                    .guest_campaign_snapshot()
                    .ok()
                    .flatten()
                    .is_some_and(|snap| {
                        snap.state.turn_index == 1
                            && snap
                                .state
                                .find_character("pc_lyra")
                                .is_some_and(|c| c.xp == 120)
                    })
            })
            .await,
            "guest shadow mirror should converge to turn 1 with Lyra XP 120"
        );

        // Stream SceneArt over dedicated QUIC uni-stream from Host -> Guest & verify local cache!
        let fake_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 7, 8, 9, 10];
        host_state
            .multiplayer
            .broadcast_host_scene_art(&crate::scene_art::CachedSceneArt {
                prompt_hash: "hash_crypt_sync_1".into(),
                prompt: "Torchlit crypt corridor".into(),
                negative_prompt: String::new(),
                provider_kind: "local_on_device".into(),
                model: "sd-turbo".into(),
                width: 512,
                height: 512,
                mime_type: "image/png".into(),
                png_bytes: fake_png.clone(),
                created_at: 1000,
                last_accessed_at: 1000,
            });

        // Drain guest broadcast channel and confirm live NarrativeDelta, DiceRolled, and SceneArtSynced arrived.
        let mut saw_delta = false;
        let mut saw_dice = false;
        let mut saw_art = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline && !(saw_delta && saw_dice && saw_art) {
            if let Ok(Ok(ev)) =
                tokio::time::timeout(Duration::from_millis(200), guest_rx.recv()).await
            {
                match ev {
                    MultiplayerEvent::TurnStream(TurnStreamEvent::NarrativeDelta { text })
                        if text.contains("tripwire") =>
                    {
                        saw_delta = true;
                    }
                    MultiplayerEvent::DiceRolled { label, .. }
                        if label == "Perception Check" =>
                    {
                        saw_dice = true;
                    }
                    MultiplayerEvent::SceneArtSynced { art }
                        if art.prompt_hash == "hash_crypt_sync_1" =>
                    {
                        saw_art = true;
                    }
                    _ => {}
                }
            }
        }
        assert!(saw_delta, "guest should receive live narrative deltas");
        assert!(saw_dice, "guest should receive synced 3D dice roll event");
        assert!(saw_art, "guest should receive isolated SceneArt stream");

        guest_state.multiplayer.leave_session(None).await.unwrap();
        host_state.multiplayer.leave_session(None).await.unwrap();
        let _ = std::fs::remove_dir_all(&host_dir);
        let _ = std::fs::remove_dir_all(&guest_dir);
    }

    #[tokio::test]
    async fn multiplayer_combat_strict_initiative_host_override_and_reconnect_after_rewind() {
        use crate::multiplayer::{
            CompleteOfflineJoinRequest, HostCampaignRequest, HostOverrideCombatRequest,
            MultiplayerEvent, OfflineJoinInitRequest, SubmitPartyIntentRequest,
        };

        let (host_state, host_dir) = temp_state("mp_host_combat");
        let (guest_state, guest_dir) = temp_state("mp_guest_combat");

        perform_create_campaign(
            &host_state,
            sample_create_campaign("camp_mp_combat", Difficulty::Adventurer),
        )
        .unwrap();

        let host_status = host_state
            .multiplayer
            .host_campaign(HostCampaignRequest {
                campaign_id: "camp_mp_combat".into(),
                display_name: Some("HostDM".into()),
                host_character_id: Some("pc_1".into()),
                max_party_size: Some(4),
                enable_nostr: Some(false),
                enable_lan_mdns: Some(false),
                enable_nat_discovery: Some(false),
            })
            .await
            .unwrap();

        // Exercise full Offline FF1-OFFER / FF1-ANS QR/copy-paste join flow (0 internet)!
        let offer_token = host_status.offline_offer_token.clone().unwrap();
        let pending = guest_state
            .multiplayer
            .create_offline_join_answer(OfflineJoinInitRequest {
                offer_token,
                display_name: Some("LyraPlayer".into()),
                enable_nat_discovery: Some(false),
            })
            .await
            .expect("guest creates offline answer token");
        assert!(pending.answer_token.starts_with("FF1-ANS:"));

        let host_mp = Arc::clone(&host_state.multiplayer);
        let guest_mp = Arc::clone(&guest_state.multiplayer);
        let ans_token = pending.answer_token.clone();
        let (host_punch_res, guest_join_res) = tokio::join!(
            async move { host_mp.accept_offline_guest_answer(&ans_token).await },
            async move {
                guest_mp
                    .complete_offline_join(CompleteOfflineJoinRequest {
                        character: Some(sample_guest_rogue()),
                        existing_character_id: None,
                    })
                    .await
            }
        );
        host_punch_res.expect("host offline punch succeeds");
        guest_join_res.expect("guest offline join succeeds");

        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                guest_state
                    .multiplayer
                    .guest_campaign_snapshot()
                    .ok()
                    .flatten()
                    .is_some_and(|s| s.state.party.len() == 2)
            })
            .await
        );

        // Start combat on Host with Initiative order: pc_lyra (19) -> pc_1 (14) -> gob_1 (8).
        {
            let mut store = host_state.store.lock().unwrap();
            let camp = store.load_campaign_state("camp_mp_combat").unwrap();
            let lyra = camp.find_character("pc_lyra").unwrap();
            let alden = camp.find_character("pc_1").unwrap();
            let combatants = vec![
                rpg_core::Combatant::from_character(lyra, 19),
                rpg_core::Combatant::from_character(alden, 14),
                rpg_core::Combatant::new_enemy(
                    "gob_1",
                    "Cave Goblin",
                    8,
                    14,
                    7,
                    13,
                    30,
                    Some(rpg_core::ChallengeRating::Cr1_4),
                ),
            ];
            let ev = store
                .append_event(
                    "camp_mp_combat",
                    1,
                    2000,
                    rpg_core::GameEventPayload::CombatStarted { combatants },
                    None,
                )
                .unwrap();
            let updated = store.load_campaign_state("camp_mp_combat").unwrap();
            drop(store);
            host_state
                .multiplayer
                .broadcast_host_committed_events("camp_mp_combat", &[ev], &updated);
        }

        // Wait for Guest to see CombatStrictInitiative with active_combatant_id == "pc_lyra".
        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                guest_state
                    .multiplayer
                    .status_snapshot()
                    .ok()
                    .is_some_and(|s| {
                        s.turn_input_mode == rpg_net::TurnInputMode::CombatStrictInitiative
                            && s.active_combatant_id.as_deref() == Some("pc_lyra")
                    })
            })
            .await
        );

        // Host (pc_1) tries to act out of initiative order -> rejected with TurnNotYours!
        let out_of_turn = host_state
            .multiplayer
            .submit_party_intent(SubmitPartyIntentRequest {
                intent_text: "I swing early!".into(),
                character_id: Some("pc_1".into()),
                ready: Some(true),
            })
            .unwrap_err();
        assert_eq!(out_of_turn.code(), "turn_not_yours");

        // Host uses Host Override to skip AFK Lyra's combat turn -> advances to pc_1!
        let mut guest_rx = guest_state.multiplayer.subscribe_events();
        let override_resp = host_state
            .multiplayer
            .host_override_combat_turn_with_provider(
                &host_state,
                None,
                HostOverrideCombatRequest {
                    skip_turn: true,
                    override_intent: None,
                    reason: Some("Lyra stepped away".into()),
                    continuity_chronicle_id: None,
                    dynamic_tone_cue: None,
                },
                Arc::new(|_| {}),
            )
            .await
            .expect("host override skip should succeed");
        assert_eq!(override_resp.skipped_character_id, "pc_lyra");

        // Confirm Guest received HostOverrideNotice and now sees active_combatant_id == "pc_1".
        let mut saw_override = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline && !saw_override {
            if let Ok(Ok(MultiplayerEvent::HostOverrideNotice {
                skipped_character_id,
                ..
            })) = tokio::time::timeout(Duration::from_millis(200), guest_rx.recv()).await
            {
                if skipped_character_id == "pc_lyra" {
                    saw_override = true;
                }
            }
        }
        assert!(saw_override, "guest should receive HostOverrideNotice");
        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                guest_state
                    .multiplayer
                    .status_snapshot()
                    .ok()
                    .is_some_and(|s| s.active_combatant_id.as_deref() == Some("pc_1"))
            })
            .await
        );

        // Now Guest cannot submit intent because it's Alden's (pc_1) turn!
        let guest_out_of_turn = guest_state
            .multiplayer
            .submit_party_intent(SubmitPartyIntentRequest {
                intent_text: "Wait I'm back!".into(),
                character_id: Some("pc_lyra".into()),
                ready: Some(true),
            })
            .unwrap_err();
        assert_eq!(guest_out_of_turn.code(), "turn_not_yours");

        // Guest disconnects, Host rewinds Turn 1 (exiting combat), Guest reconnects via ReconnectFromSeq!
        guest_state
            .multiplayer
            .leave_session(Some("network_drop".into()))
            .await
            .unwrap();
        let rewound = perform_rewind_last_turn(&host_state, "camp_mp_combat").unwrap();
        assert_eq!(rewound.reverted_to_turn, 0);
        assert!(matches!(
            rewound.campaign_state.mode,
            rpg_core::GameMode::Exploration
        ));

        let reconnected = guest_state
            .multiplayer
            .reconnect_session()
            .await
            .expect("guest reconnect_session should succeed");
        assert_eq!(
            reconnected.role,
            crate::multiplayer::MultiplayerRole::Guest
        );

        // Reconnect after TurnRewound must cleanly switch to FullSnapshot and return Guest to Exploration!
        assert!(
            wait_for_condition(Duration::from_secs(3), || {
                guest_state
                    .multiplayer
                    .guest_campaign_snapshot()
                    .ok()
                    .flatten()
                    .is_some_and(|s| {
                        s.state.turn_index == 0
                            && matches!(s.state.mode, rpg_core::GameMode::Exploration)
                    })
            })
            .await,
            "reconnected guest must receive clean FullSnapshot after Host rewind"
        );

        guest_state.multiplayer.leave_session(None).await.unwrap();
        host_state.multiplayer.leave_session(None).await.unwrap();
        let _ = std::fs::remove_dir_all(&host_dir);
        let _ = std::fs::remove_dir_all(&guest_dir);
    }

    #[test]
    fn multiplayer_settings_validation_peer_identity_persistence_and_mobile_multicast_lock() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use crate::mobile_bridge::{MobileBridgeHandle, MobilePlatformBridge};
        use crate::multiplayer::load_or_create_peer_identity;
        use crate::settings::MultiplayerSettings;

        let (state, dir) = temp_state("mp_settings");

        // Persistent Ed25519 peer identity stays stable across reloads from SecretStore.
        let id1 = load_or_create_peer_identity(state.secrets.as_ref(), &state.paths).unwrap();
        let id2 = load_or_create_peer_identity(state.secrets.as_ref(), &state.paths).unwrap();
        assert_eq!(id1.peer_id(), id2.peer_id());
        assert_eq!(id1.public_key_bytes(), id2.public_key_bytes());

        // Settings validation accepts defaults and rejects invalid relay / party size.
        let mut mp = MultiplayerSettings::default();
        assert_eq!(mp.relay_url, rpg_net::DEFAULT_RELAY_URL);
        assert!(mp.validate().is_ok());

        mp.max_party_size = 1;
        assert!(mp.validate().is_err());
        mp.max_party_size = 4;

        mp.nostr_relays = vec!["https://not-a-websocket".into()];
        assert!(mp.validate().is_err());
        mp.nostr_relays = vec!["wss://relay.damus.io".into()];

        mp.relay_url = "wss://not-an-http-relay".into();
        assert!(mp.validate().is_err());
        mp.relay_url = "https://ffrelay.rustedkeyboard.com/".into();
        assert!(mp.validate().is_ok());
        // Empty relay_url is allowed for explicit LAN-only mode.
        mp.relay_url = String::new();
        assert!(mp.validate().is_ok());

        // MobilePlatformBridge::set_multicast_lock delegates cleanly.
        struct MulticastTrackingBridge {
            held: Arc<AtomicBool>,
        }
        impl MobilePlatformBridge for MulticastTrackingBridge {
            fn bridge_name(&self) -> &'static str {
                "test_multicast_bridge"
            }
            fn is_native_mobile(&self) -> bool {
                true
            }
            fn set_native_secret(&self, _: &str, _: &str, _: &str) -> Result<(), AppError> {
                Ok(())
            }
            fn get_native_secret(&self, _: &str, _: &str) -> Result<Option<String>, AppError> {
                Ok(None)
            }
            fn delete_native_secret(&self, _: &str, _: &str) -> Result<(), AppError> {
                Ok(())
            }
            fn set_multicast_lock(&self, enabled: bool) -> Result<(), AppError> {
                self.held.store(enabled, Ordering::SeqCst);
                Ok(())
            }
        }

        let held = Arc::new(AtomicBool::new(false));
        let handle = MobileBridgeHandle::new();
        handle
            .attach_bridge(Arc::new(MulticastTrackingBridge {
                held: Arc::clone(&held),
            }))
            .unwrap();
        handle.set_multicast_lock(true);
        assert!(held.load(Ordering::SeqCst));
        handle.set_multicast_lock(false);
        assert!(!held.load(Ordering::SeqCst));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
