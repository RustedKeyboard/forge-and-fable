use std::collections::BTreeSet;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use rpg_core::{
    active_timeline, apply_level_up, apply_long_rest, apply_short_rest, default_persona,
    export_campaign_bundle_json, find_persona, import_campaign_bundle_json, load_default_personas,
    AbilityMethod, AbilityScores, Biome, CampaignRecord, CampaignState, ChallengeRating,
    CharacterLegacy, CharacterSheet, Class, CodexCategory, CodexEntry, CustomEntity, DiceExpr,
    DiceRoller, Difficulty, DmPersona, EncounterPoolFilter, EntityKind, GameEvent,
    GameEventPayload, ImportStrategy, Item, LegacyOutcome, LevelUpReport, LevelUpSpec,
    PersonaSliders, RestKind, RestReport, RollMode, RollOutcome, RolledAbilitySet, SceneDescriptor,
    Skill, Species, TieredMemoryView, WorldChronicle,
};
use rpg_llm::{
    execute_turn_with_status, generate_chronicle, generate_entity, suggest_character_flavor,
    CharacterFlavorConfig, CharacterFlavorRequest, CharacterFlavorResult,
    ChronicleGenerationConfig, ChronicleGenerationRequest, ChronicleProgress,
    ChronicleProgressSink, EntityGenerationConfig, EntityGenerationRequest,
    GeneratedChronicleResult, GeneratedEntityResult, LlmError, LlmProvider, TokenSink,
    TurnParseOutcome, TurnPromptInput, TurnStatePayload, TurnStatusSink, TurnStreamPhase,
    UsageStats,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::State;

use crate::adjudicator::{adjudicate_and_commit_turn, AdjudicationSummary};
use crate::error::AppError;
use crate::hardware_profiler::{
    build_hardware_recommendation_report, build_local_runtime_diagnostics, detect_hardware_profile,
    find_catalog_model, inspect_model_install_status, load_mobile_model_catalog,
    HardwareRecommendationReport, LocalRuntimeDiagnostics, ModelInstallStatus,
};
use crate::local_sd::{
    build_local_image_models_report, find_local_image_model, inspect_image_model_install_status,
    load_local_image_model_catalog, LocalImageModelKind, LocalImageModelsReport,
};
use crate::model_downloader::{
    delete_model_files, download_model_resumable, DownloadOptions, DownloadedModelInfo,
    ModelDownloadEvent,
};
use crate::multiplayer::{
    CompleteOfflineJoinRequest, DirectJoinRequest, GuestCampaignSnapshot, GuestLevelUpRequest,
    GuestManualRollRequest, GuestRestRequest, HostCampaignRequest, HostOverrideCombatRequest,
    HostOverrideCombatResponse, JoinRoomCodeRequest, MultiplayerEvent, MultiplayerStatusSnapshot,
    OfflineJoinInitRequest, OfflineJoinPendingResponse, PartyChatMessage, SendPartyChatRequest,
    SubmitPartyIntentRequest, TriggerPartyTurnRequest,
};
use crate::scene_art::{
    build_scene_art_prompt, compute_prompt_hash, fetch_scene_art_png, CachedSceneArt,
    SceneArtCacheStats, SceneArtResponse,
};
use crate::secret_store::{api_key_slot, image_api_key_slot};
use crate::settings::{AppSettings, ImageProviderKind, LlmProviderKind, PublicSettingsView};
use crate::state::{generate_id, now_epoch_s, AppState};

// ============================================================================
// Streaming Channel Payloads
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum TurnStreamEvent {
    Started {
        campaign_id: String,
        turn_index: u64,
        is_regenerate: bool,
    },
    NarrativeDelta {
        text: String,
    },
    Status {
        phase: String,
        message: String,
    },
    Adjudicated {
        engine_events: Vec<String>,
        rejected_tool_calls: Vec<String>,
    },
    Completed(Box<CommittedTurnResponse>),
    Cancelled {
        partial_narrative: String,
        usage: UsageStats,
    },
    Error {
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum ChronicleStreamEvent {
    Progress(ChronicleProgress),
    Completed(Box<GeneratedChronicleResult>),
    Cancelled {
        usage: UsageStats,
    },
    Error {
        code: String,
        message: String,
    },
}

// ============================================================================
// IPC Request / Response DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCharacterInput {
    pub id: Option<String>,
    pub name: String,
    pub species: Species,
    pub class: Class,
    pub background: String,
    pub ability_method: AbilityMethod,
    pub abilities: AbilityScores,
    pub skill_proficiencies: BTreeSet<Skill>,
    #[serde(default)]
    pub starting_items: Vec<Item>,
    pub equipped_weapon_id: Option<String>,
    pub equipped_armor_id: Option<String>,
    pub equipped_shield_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCampaignRequest {
    pub campaign_id: Option<String>,
    pub title: String,
    pub difficulty: Difficulty,
    pub persona_id: Option<String>,
    pub persona_sliders: Option<PersonaSliders>,
    pub custom_persona: Option<DmPersona>,
    pub rng_seed: Option<u64>,
    pub initial_scene: Option<SceneDescriptor>,
    pub party: Vec<CreateCharacterInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CampaignSnapshotResponse {
    pub state: CampaignState,
    pub events: Vec<GameEvent>,
    pub codex: Vec<CodexEntry>,
    pub tiered_memory: TieredMemoryView,
    pub session_usage: UsageStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitTurnRequest {
    pub campaign_id: String,
    pub player_input: String,
    pub active_character_id: Option<String>,
    pub continuity_chronicle_id: Option<String>,
    pub dynamic_tone_cue: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegenerateTurnRequest {
    pub campaign_id: String,
    pub active_character_id: Option<String>,
    pub continuity_chronicle_id: Option<String>,
    pub dynamic_tone_cue: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnParseStatus {
    Parsed,
    Repaired {
        initial_error: String,
    },
    RawNarrativeFallback {
        initial_error: String,
        repair_error: String,
    },
}

impl From<&TurnParseOutcome> for TurnParseStatus {
    fn from(value: &TurnParseOutcome) -> Self {
        match value {
            TurnParseOutcome::Parsed => Self::Parsed,
            TurnParseOutcome::Repaired { initial_error } => Self::Repaired {
                initial_error: initial_error.clone(),
            },
            TurnParseOutcome::RawNarrativeFallback {
                initial_error,
                repair_error,
            } => Self::RawNarrativeFallback {
                initial_error: initial_error.clone(),
                repair_error: repair_error.clone(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommittedTurnResponse {
    pub campaign_state: CampaignState,
    pub turn_index: u64,
    pub narrative: String,
    pub state_payload: TurnStatePayload,
    pub parse_status: TurnParseStatus,
    pub repair_attempted: bool,
    pub adjudication: AdjudicationSummary,
    pub turn_usage: UsageStats,
    pub session_usage: UsageStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewindResponse {
    pub campaign_state: CampaignState,
    pub reverted_to_turn: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TakeRestRequest {
    pub campaign_id: String,
    pub character_id: Option<String>,
    pub kind: RestKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TakeRestResponse {
    pub campaign_state: CampaignState,
    pub reports: Vec<(String, RestReport)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LevelUpRequest {
    pub campaign_id: String,
    pub character_id: String,
    pub spec: LevelUpSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LevelUpResponse {
    pub campaign_state: CampaignState,
    pub report: LevelUpReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualDiceRollRequest {
    pub campaign_id: Option<String>,
    pub actor_id: Option<String>,
    pub label: Option<String>,
    pub expr: String,
    pub mode: Option<RollMode>,
    pub seed: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateEntityIpcRequest {
    pub id: Option<String>,
    pub concept: String,
    pub kind: EntityKind,
    pub target_cr: ChallengeRating,
    #[serde(default)]
    pub preferred_biomes: Vec<Biome>,
    pub campaign_id: Option<String>,
    #[serde(default = "default_true")]
    pub enabled_for_encounters: bool,
    pub party_levels: Option<Vec<u8>>,
    pub difficulty: Option<Difficulty>,
    #[serde(default = "default_true")]
    pub persist: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateChronicleIpcRequest {
    pub campaign_id: String,
    pub chronicle_id: Option<String>,
    pub config: Option<ChronicleGenerationConfig>,
    #[serde(default = "default_true")]
    pub persist: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveLegacyRequest {
    pub id: Option<String>,
    pub campaign_id: String,
    pub character_id: String,
    pub outcome: LegacyOutcome,
    pub deeds_summary: String,
    #[serde(default)]
    pub signature_items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportBundleRequest {
    pub campaign_id: String,
    /// If `true` and `output_path` is omitted, writes into `<app_data_dir>/exports/<campaign_id>_<ts>.json`.
    #[serde(default)]
    pub write_to_exports_dir: bool,
    /// Optional explicit output file path.
    pub output_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportBundleResponse {
    pub campaign_id: String,
    pub bundle_json: String,
    pub written_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ImportStrategyDto {
    FailIfExists,
    CloneWithNewId { new_campaign_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportBundleRequest {
    pub bundle_json: Option<String>,
    pub file_path: Option<String>,
    pub strategy: ImportStrategyDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportBundleResponse {
    pub imported_campaign_id: String,
    pub campaign_state: CampaignState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneArtRequest {
    pub scene: SceneDescriptor,
    pub custom_prompt: Option<String>,
    #[serde(default)]
    pub force_regenerate: bool,
}

// ============================================================================
// Core Service Functions (Directly Unit-Testable + Used by IPC Wrappers)
// ============================================================================

pub fn build_public_settings(state: &AppState) -> Result<PublicSettingsView, AppError> {
    let settings = state.snapshot_settings()?;
    let slot = api_key_slot(&settings.profile_id)?;
    let has_api_key = match state.secrets.has_secret(&slot) {
        Ok(val) => val,
        Err(AppError::SecretStoreUnavailable(_)) => false,
        Err(err) => return Err(err),
    };
    let img_slot = image_api_key_slot(&settings.image_art.profile_id)?;
    let has_image_api_key = match state.secrets.has_secret(&img_slot) {
        Ok(val) => val,
        Err(AppError::SecretStoreUnavailable(_)) => false,
        Err(err) => return Err(err),
    };
    Ok(PublicSettingsView {
        settings,
        has_api_key,
        has_image_api_key,
        secret_store_backend: state.secrets.backend_name().to_string(),
        db_path: state.paths.db_path.to_string_lossy().to_string(),
        exports_dir: state.paths.exports_dir.to_string_lossy().to_string(),
        models_dir: state.paths.models_dir.to_string_lossy().to_string(),
    })
}

pub fn perform_get_cached_scene_art(
    state: &AppState,
    req: SceneArtRequest,
) -> Result<Option<SceneArtResponse>, AppError> {
    let settings = state.snapshot_settings()?;
    let cfg = &settings.image_art;
    let prompt = build_scene_art_prompt(&req.scene, req.custom_prompt.as_deref());
    let prompt_hash = compute_prompt_hash(
        &prompt,
        &cfg.negative_prompt,
        cfg.provider_kind,
        &cfg.model,
        cfg.width,
        cfg.height,
    );
    let mut cache = state
        .art_cache
        .lock()
        .map_err(|_| AppError::LockPoisoned("art_cache".into()))?;
    Ok(cache
        .get_by_hash(&prompt_hash, now_epoch_s())?
        .map(|cached| SceneArtResponse::from_cached(&cached, true)))
}

pub async fn perform_generate_scene_art(
    state: &AppState,
    req: SceneArtRequest,
) -> Result<SceneArtResponse, AppError> {
    let settings = state.snapshot_settings()?;
    let cfg = settings.image_art.clone();
    let prompt = build_scene_art_prompt(&req.scene, req.custom_prompt.as_deref());
    let prompt_hash = compute_prompt_hash(
        &prompt,
        &cfg.negative_prompt,
        cfg.provider_kind,
        &cfg.model,
        cfg.width,
        cfg.height,
    );

    // 1. Check SQLite prompt-hash PNG cache first unless force_regenerate was requested.
    if !req.force_regenerate {
        let mut cache = state
            .art_cache
            .lock()
            .map_err(|_| AppError::LockPoisoned("art_cache".into()))?;
        if let Some(hit) = cache.get_by_hash(&prompt_hash, now_epoch_s())? {
            return Ok(SceneArtResponse::from_cached(&hit, true));
        }
    }

    // 2. Acquire cancellable stream slot (never holds DB lock across async network/FFI work).
    let (cancel_token, _guard) = state.acquire_stream("scene_art")?;
    let (png_bytes, mime_type) = fetch_scene_art_png(
        &cfg,
        state.secrets.as_ref(),
        &state.paths.models_dir,
        &prompt,
        cancel_token,
    )
    .await?;

    let ts = now_epoch_s();
    let cached = CachedSceneArt {
        prompt_hash,
        prompt,
        negative_prompt: cfg.negative_prompt.clone(),
        provider_kind: cfg.provider_kind.as_str().to_string(),
        model: cfg.model.clone(),
        width: cfg.width,
        height: cfg.height,
        mime_type,
        png_bytes,
        created_at: ts,
        last_accessed_at: ts,
    };

    {
        let mut cache = state
            .art_cache
            .lock()
            .map_err(|_| AppError::LockPoisoned("art_cache".into()))?;
        cache.put(&cached)?;
    }

    // Stream freshly generated SceneArt to connected multiplayer Guests (no-op if offline/guest).
    state.multiplayer.broadcast_host_scene_art(&cached);

    Ok(SceneArtResponse::from_cached(&cached, false))
}

pub fn perform_update_settings(
    state: &AppState,
    new_settings: AppSettings,
) -> Result<PublicSettingsView, AppError> {
    new_settings.validate()?;
    new_settings.save(&state.paths.settings_path)?;
    let accel_changed = {
        let mut guard = state
            .settings
            .write()
            .map_err(|_| AppError::LockPoisoned("settings".into()))?;
        let changed = guard.local_accelerator != new_settings.local_accelerator
            || guard.local_gpu_layers != new_settings.local_gpu_layers
            || guard.local_model_path != new_settings.local_model_path;
        *guard = new_settings;
        changed
    };
    if accel_changed {
        #[cfg(feature = "local-llama")]
        rpg_llm::clear_cached_local_model();
    }
    build_public_settings(state)
}

pub fn perform_create_campaign(
    state: &AppState,
    req: CreateCampaignRequest,
) -> Result<CampaignState, AppError> {
    let title = req.title.trim();
    if title.is_empty() {
        return Err(AppError::InvalidInput(
            "campaign title cannot be empty".into(),
        ));
    }
    if req.party.is_empty() {
        return Err(AppError::InvalidInput(
            "campaign requires at least one character".into(),
        ));
    }

    let mut persona = if let Some(custom) = req.custom_persona {
        custom
    } else if let Some(id) = req.persona_id.as_deref() {
        find_persona(id)?
    } else {
        default_persona()
    };
    if let Some(sliders) = req.persona_sliders {
        persona.apply_sliders(sliders);
    }
    persona.validate()?;

    let mut party = Vec::with_capacity(req.party.len());
    for (idx, pc_in) in req.party.into_iter().enumerate() {
        let pc_id = pc_in
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("pc_{}", idx + 1));
        let mut sheet = CharacterSheet::new_level_1(
            pc_id,
            pc_in.name.trim(),
            pc_in.species,
            pc_in.class,
            pc_in.background.trim(),
            pc_in.ability_method,
            pc_in.abilities,
            pc_in.skill_proficiencies,
        )?;
        sheet.inventory = pc_in.starting_items;
        sheet.equipped_weapon_id = pc_in.equipped_weapon_id;
        sheet.equipped_armor_id = pc_in.equipped_armor_id;
        sheet.equipped_shield_id = pc_in.equipped_shield_id;
        party.push(sheet);
    }

    let campaign_id = req
        .campaign_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| generate_id("camp"));
    let rng_seed = req.rng_seed.unwrap_or_else(|| now_epoch_s() as u64 ^ 0xA5A5_5A5A);
    let initial_scene = req.initial_scene.unwrap_or_default();

    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let created = store.create_campaign(
        campaign_id,
        title,
        req.difficulty,
        persona,
        rng_seed,
        party,
        initial_scene,
        now_epoch_s(),
    )?;
    Ok(created)
}

pub fn perform_load_campaign(
    state: &AppState,
    campaign_id: &str,
) -> Result<CampaignSnapshotResponse, AppError> {
    let settings = state.snapshot_settings()?;
    let store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let campaign_state = store.load_campaign_state(campaign_id)?;
    let events = store.list_events(campaign_id)?;
    let codex = store.list_codex_entries(campaign_id, None)?;
    let tiered_memory = store.load_tiered_memory(campaign_id, settings.hot_window_turns, &[])?;
    let session_usage = state.get_session_usage(campaign_id)?;

    Ok(CampaignSnapshotResponse {
        state: campaign_state,
        events,
        codex,
        tiered_memory,
        session_usage,
    })
}

fn is_local_llm_provider(kind: LlmProviderKind) -> bool {
    matches!(
        kind,
        LlmProviderKind::LocalLlamaCpp | LlmProviderKind::MobileNpu
    )
}

pub async fn run_turn_with_provider(
    state: &AppState,
    provider: &dyn LlmProvider,
    req: SubmitTurnRequest,
    is_regenerate: bool,
    emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync>,
) -> Result<CommittedTurnResponse, AppError> {
    let player_input = req.player_input.trim();
    if player_input.is_empty() {
        return Err(AppError::InvalidInput(
            "player_input cannot be empty".into(),
        ));
    }

    let settings = state.snapshot_settings()?;
    // Preempt any in-flight SceneBackdrop immediately when the player submits an action.
    state.compute_arbiter.cancel_art_job(&state.mobile_bridge);
    let _arbiter_guard = if is_local_llm_provider(settings.provider_kind)
        || provider.provider_id() == "local_llama_cpp"
    {
        Some(
            state
                .compute_arbiter
                .acquire_for_llm_turn(&state.mobile_bridge)
                .await,
        )
    } else {
        None
    };
    let (cancel_token, _guard) = state.acquire_stream(&req.campaign_id)?;

    // Gather immutable snapshot from SQLite before awaiting network I/O (never hold DB mutex across .await).
    let (campaign, memory, encounter_pool, continuity_chronicle, next_turn_index) = {
        let store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        let campaign = store.load_campaign_state(&req.campaign_id)?;
        let keyword_owned: Vec<String> = player_input
            .split_whitespace()
            .filter(|w| w.len() >= 4)
            .take(8)
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
            .filter(|w| !w.is_empty())
            .collect();
        let keyword_refs: Vec<&str> = keyword_owned.iter().map(String::as_str).collect();
        let memory = store.load_tiered_memory(
            &req.campaign_id,
            settings.hot_window_turns,
            &keyword_refs,
        )?;
        let encounter_pool = store.list_custom_entities(&EncounterPoolFilter {
            biome: Some(campaign.current_scene.biome),
            max_cr: None,
            kind: None,
            enabled_only: true,
        })?;
        let continuity_chronicle = if let Some(ref cid) = req.continuity_chronicle_id {
            store
                .list_world_chronicles(None)?
                .into_iter()
                .find(|c| &c.id == cid)
        } else {
            None
        };
        let next_turn = campaign.turn_index.saturating_add(1);
        (
            campaign,
            memory,
            encounter_pool,
            continuity_chronicle,
            next_turn,
        )
    };

    emit(TurnStreamEvent::Started {
        campaign_id: req.campaign_id.clone(),
        turn_index: next_turn_index,
        is_regenerate,
    });

    let last_engine_events = state.get_last_engine_events(&req.campaign_id)?;

    let mut prompt_input = TurnPromptInput::new(&campaign, &memory, player_input);
    prompt_input.active_character_id = req.active_character_id.as_deref();
    prompt_input.continuity_chronicle = continuity_chronicle.as_ref();
    prompt_input.encounter_pool = &encounter_pool;
    prompt_input.last_engine_events = &last_engine_events;
    prompt_input.dynamic_tone_cue = req.dynamic_tone_cue.as_deref();
    prompt_input.graphics_modular = settings.graphics_modular;

    let emit_delta = Arc::clone(&emit);
    let sink: TokenSink = Arc::new(move |delta: &str| {
        emit_delta(TurnStreamEvent::NarrativeDelta {
            text: delta.to_string(),
        });
    });

    let emit_status = Arc::clone(&emit);
    let status_sink: TurnStatusSink = Arc::new(move |phase: TurnStreamPhase| {
        emit_status(TurnStreamEvent::Status {
            phase: phase.as_str().to_string(),
            message: phase.default_message().to_string(),
        });
    });

    let turn_result = match execute_turn_with_status(
        provider,
        &prompt_input,
        settings.turn_execution_config(),
        cancel_token,
        Some(sink),
        Some(status_sink),
    )
    .await
    {
        Ok(res) => res,
        Err(LlmError::Cancelled {
            partial_narrative,
            usage,
        }) => {
            let _ = state.record_usage(&req.campaign_id, &usage);
            emit(TurnStreamEvent::Cancelled {
                partial_narrative: partial_narrative.clone(),
                usage: usage.clone(),
            });
            return Err(AppError::Llm(LlmError::Cancelled {
                partial_narrative,
                usage,
            }));
        }
        Err(err) => {
            let app_err = AppError::Llm(err);
            emit(TurnStreamEvent::Error {
                code: app_err.code().to_string(),
                message: app_err.to_string(),
            });
            return Err(app_err);
        }
    };

    // Commit narrative + adjudicated, clamped tool calls to append-only SQLite event log.
    let (updated_state, adjudication) = {
        let mut store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        adjudicate_and_commit_turn(
            &mut store,
            &campaign,
            next_turn_index,
            now_epoch_s(),
            player_input,
            &turn_result.narrative,
            &turn_result.state,
            &encounter_pool,
        )?
    };

    emit(TurnStreamEvent::Adjudicated {
        engine_events: adjudication.engine_events.clone(),
        rejected_tool_calls: adjudication.rejected_tool_calls.clone(),
    });

    state.set_last_engine_events(&req.campaign_id, adjudication.engine_events.clone())?;
    let session_usage = state.record_usage(&req.campaign_id, &turn_result.usage)?;

    let response = CommittedTurnResponse {
        campaign_state: updated_state,
        turn_index: next_turn_index,
        narrative: turn_result.narrative,
        state_payload: turn_result.state,
        parse_status: TurnParseStatus::from(&turn_result.outcome),
        repair_attempted: turn_result.repair_attempted,
        adjudication,
        turn_usage: turn_result.usage,
        session_usage,
    };

    emit(TurnStreamEvent::Completed(Box::new(response.clone())));
    Ok(response)
}

pub fn perform_rewind_last_turn(
    state: &AppState,
    campaign_id: &str,
) -> Result<RewindResponse, AppError> {
    state.multiplayer.ensure_not_guest("rewind turns")?;
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let rewound = store.rewind_last_turn(campaign_id, now_epoch_s())?;
    let reverted_to_turn = rewound.turn_index;
    drop(store);

    let _ = state.set_last_engine_events(campaign_id, Vec::new());
    state.multiplayer.broadcast_host_rewind(campaign_id, &rewound);

    Ok(RewindResponse {
        campaign_state: rewound,
        reverted_to_turn,
    })
}

pub async fn perform_regenerate_with_provider(
    state: &AppState,
    provider: &dyn LlmProvider,
    req: RegenerateTurnRequest,
    emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync>,
) -> Result<CommittedTurnResponse, AppError> {
    state.multiplayer.ensure_not_guest("regenerate turns")?;
    // 1. Enforce Ironman regenerate lock and recover the last turn's exact player_intent.
    let last_player_intent = {
        let mut store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        let record = store.get_campaign_record(&req.campaign_id)?;
        record.difficulty.ensure_regenerate_allowed()?;

        let events = store.list_events(&req.campaign_id)?;
        let timeline = active_timeline(&events)?;
        let latest_turn = timeline.last().map(|e| e.turn_index).unwrap_or(0);
        if latest_turn == 0 {
            return Err(AppError::NothingToRegenerate);
        }

        let intent = timeline
            .iter()
            .rev()
            .filter(|e| e.turn_index == latest_turn)
            .find_map(|e| match &e.payload {
                GameEventPayload::TurnNarrative { player_intent, .. } => Some(player_intent.clone()),
                _ => None,
            })
            .ok_or(AppError::NothingToRegenerate)?;

        // Append-only rewind of the latest turn before re-streaming.
        let _ = store.rewind_last_turn(&req.campaign_id, now_epoch_s())?;
        intent
    };

    let _ = state.set_last_engine_events(&req.campaign_id, Vec::new());

    run_turn_with_provider(
        state,
        provider,
        SubmitTurnRequest {
            campaign_id: req.campaign_id,
            player_input: last_player_intent,
            active_character_id: req.active_character_id,
            continuity_chronicle_id: req.continuity_chronicle_id,
            dynamic_tone_cue: req.dynamic_tone_cue,
        },
        true,
        emit,
    )
    .await
}

pub fn perform_take_rest(
    state: &AppState,
    req: TakeRestRequest,
) -> Result<TakeRestResponse, AppError> {
    state
        .multiplayer
        .ensure_not_guest("apply rests directly (use guest_request_rest)")?;
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let campaign = store.load_campaign_state(&req.campaign_id)?;

    if matches!(campaign.mode, rpg_core::GameMode::Combat(_)) {
        return Err(AppError::InvalidInput(
            "cannot take a rest while combat is active".into(),
        ));
    }

    let targets: Vec<CharacterSheet> = if let Some(ref cid) = req.character_id {
        let sheet = campaign
            .find_character(cid)
            .ok_or_else(|| AppError::Core(rpg_core::CoreError::CombatantNotFound(cid.clone())))?;
        vec![sheet.clone()]
    } else {
        campaign.party.clone()
    };

    let mut roller = DiceRoller::from_seed(
        campaign
            .rng_seed
            .wrapping_add(campaign.last_active_seq.wrapping_mul(31)),
    );
    let ts = now_epoch_s();
    let mut reports = Vec::with_capacity(targets.len());
    let mut appended = Vec::with_capacity(targets.len());

    for mut sheet in targets {
        let report = match req.kind {
            RestKind::ShortRest { hit_dice_to_spend } => {
                apply_short_rest(&mut sheet, hit_dice_to_spend, campaign.difficulty, &mut roller)?
            }
            RestKind::LongRest => apply_long_rest(&mut sheet, campaign.difficulty),
        };
        let ev = store.append_event(
            &req.campaign_id,
            campaign.turn_index,
            ts,
            GameEventPayload::RestTaken {
                character_id: sheet.id.clone(),
                kind: report.kind,
                hp_restored: report.hp_restored,
                hit_dice_spent: report.hit_dice_spent,
                hit_dice_recovered: report.hit_dice_recovered,
                spell_slots_restored: report.spell_slots_restored,
                conditions_cleared: report.conditions_cleared.clone(),
            },
            None,
        )?;
        appended.push(ev);
        reports.push((sheet.id, report));
    }

    let updated = store.load_campaign_state(&req.campaign_id)?;
    drop(store);
    state
        .multiplayer
        .broadcast_host_committed_events(&req.campaign_id, &appended, &updated);
    Ok(TakeRestResponse {
        campaign_state: updated,
        reports,
    })
}

pub fn perform_level_up(
    state: &AppState,
    req: LevelUpRequest,
) -> Result<LevelUpResponse, AppError> {
    state
        .multiplayer
        .ensure_not_guest("level up directly (use guest_request_level_up)")?;
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let campaign = store.load_campaign_state(&req.campaign_id)?;

    let mut sheet = campaign
        .find_character(&req.character_id)
        .ok_or_else(|| {
            AppError::Core(rpg_core::CoreError::CombatantNotFound(
                req.character_id.clone(),
            ))
        })?
        .clone();

    let mut roller = DiceRoller::from_seed(
        campaign
            .rng_seed
            .wrapping_add((sheet.level as u64 + 1).wrapping_mul(7919))
            ^ campaign.last_active_seq,
    );
    let report = apply_level_up(&mut sheet, req.spec, &mut roller)?;

    let ev = store.append_event(
        &req.campaign_id,
        campaign.turn_index,
        now_epoch_s(),
        GameEventPayload::CharacterLeveledUp {
            character_id: req.character_id,
            new_level: report.new_level,
            hp_gained: report.hp_gained,
            subclass: report.subclass_selected,
            asi: report.asi_applied,
        },
        None,
    )?;

    let updated = store.load_campaign_state(&req.campaign_id)?;
    drop(store);
    state
        .multiplayer
        .broadcast_host_committed_events(&req.campaign_id, &[ev], &updated);
    Ok(LevelUpResponse {
        campaign_state: updated,
        report,
    })
}

pub fn perform_export_bundle(
    state: &AppState,
    req: ExportBundleRequest,
) -> Result<ExportBundleResponse, AppError> {
    let ts = now_epoch_s();
    let bundle_json = {
        let store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        export_campaign_bundle_json(&store, &req.campaign_id, ts)?
    };

    let target_path = if let Some(explicit) = req.output_path {
        Some(PathBuf::from(explicit))
    } else if req.write_to_exports_dir {
        let safe_id: String = req
            .campaign_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Some(
            state
                .paths
                .exports_dir
                .join(format!("{safe_id}_{ts}.fable.json")),
        )
    } else {
        None
    };

    let written_path = if let Some(path) = target_path {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(&path, &bundle_json)?;
        Some(path.to_string_lossy().to_string())
    } else {
        None
    };

    Ok(ExportBundleResponse {
        campaign_id: req.campaign_id,
        bundle_json,
        written_path,
    })
}

pub fn perform_import_bundle(
    state: &AppState,
    req: ImportBundleRequest,
) -> Result<ImportBundleResponse, AppError> {
    let raw_json = match (req.bundle_json, req.file_path) {
        (Some(json), _) if !json.trim().is_empty() => json,
        (_, Some(path)) if !path.trim().is_empty() => std::fs::read_to_string(path)?,
        _ => {
            return Err(AppError::InvalidInput(
                "import requires either bundle_json or file_path".into(),
            ));
        }
    };

    let strategy = match req.strategy {
        ImportStrategyDto::FailIfExists => ImportStrategy::FailIfExists,
        ImportStrategyDto::CloneWithNewId { new_campaign_id } => {
            ImportStrategy::CloneWithNewId(new_campaign_id)
        }
    };

    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let imported_campaign_id = import_campaign_bundle_json(&mut store, &raw_json, strategy)?;
    let campaign_state = store.load_campaign_state(&imported_campaign_id)?;

    Ok(ImportBundleResponse {
        imported_campaign_id,
        campaign_state,
    })
}

pub async fn run_chronicle_with_provider(
    state: &AppState,
    provider: &dyn LlmProvider,
    req: GenerateChronicleIpcRequest,
    emit: Arc<dyn Fn(ChronicleStreamEvent) + Send + Sync>,
) -> Result<GeneratedChronicleResult, AppError> {
    let settings = state.snapshot_settings()?;
    state.compute_arbiter.cancel_art_job(&state.mobile_bridge);
    let _arbiter_guard = if is_local_llm_provider(settings.provider_kind)
        || provider.provider_id() == "local_llama_cpp"
    {
        Some(
            state
                .compute_arbiter
                .acquire_for_llm_turn(&state.mobile_bridge)
                .await,
        )
    } else {
        None
    };
    let stream_key = format!("chronicle:{}", req.campaign_id);
    let (cancel_token, _guard) = state.acquire_stream(&stream_key)?;

    let (campaign, events) = {
        let store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        let campaign = store.load_campaign_state(&req.campaign_id)?;
        let events = store.list_events(&req.campaign_id)?;
        (campaign, events)
    };

    let chronicle_id = req
        .chronicle_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| generate_id("chron"));
    let chronicle_req =
        ChronicleGenerationRequest::new(chronicle_id, &campaign, &events, now_epoch_s());
    let config = req.config.unwrap_or_default();

    let emit_progress = Arc::clone(&emit);
    let progress_sink: ChronicleProgressSink = Arc::new(move |progress: ChronicleProgress| {
        emit_progress(ChronicleStreamEvent::Progress(progress));
    });

    let result = match generate_chronicle(
        provider,
        &chronicle_req,
        config,
        cancel_token,
        Some(progress_sink),
    )
    .await
    {
        Ok(res) => res,
        Err(LlmError::Cancelled { usage, .. }) => {
            let _ = state.record_usage(&req.campaign_id, &usage);
            emit(ChronicleStreamEvent::Cancelled {
                usage: usage.clone(),
            });
            return Err(AppError::Llm(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage,
            }));
        }
        Err(err) => {
            let app_err = AppError::Llm(err);
            emit(ChronicleStreamEvent::Error {
                code: app_err.code().to_string(),
                message: app_err.to_string(),
            });
            return Err(app_err);
        }
    };

    if req.persist {
        let mut store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        store.save_world_chronicle(&result.chronicle)?;
    }
    let _ = state.record_usage(&req.campaign_id, &result.usage);

    emit(ChronicleStreamEvent::Completed(Box::new(result.clone())));
    Ok(result)
}

// ============================================================================
// Tauri IPC Commands
// ============================================================================

#[tauri::command]
pub fn get_app_settings(state: State<'_, AppState>) -> Result<PublicSettingsView, AppError> {
    build_public_settings(&state)
}

#[tauri::command]
pub fn update_app_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<PublicSettingsView, AppError> {
    perform_update_settings(&state, settings)
}

#[tauri::command]
pub fn set_provider_api_key(
    state: State<'_, AppState>,
    profile_id: String,
    api_key: String,
) -> Result<bool, AppError> {
    let slot = api_key_slot(&profile_id)?;
    state.secrets.set_secret(&slot, &api_key)?;
    state.secrets.has_secret(&slot)
}

#[tauri::command]
pub fn delete_provider_api_key(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<bool, AppError> {
    let slot = api_key_slot(&profile_id)?;
    state.secrets.delete_secret(&slot)?;
    Ok(true)
}

#[tauri::command]
pub fn has_provider_api_key(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<bool, AppError> {
    let slot = api_key_slot(&profile_id)?;
    state.secrets.has_secret(&slot)
}

#[tauri::command]
pub fn set_image_api_key(
    state: State<'_, AppState>,
    profile_id: String,
    api_key: String,
) -> Result<bool, AppError> {
    let slot = image_api_key_slot(&profile_id)?;
    state.secrets.set_secret(&slot, &api_key)?;
    state.secrets.has_secret(&slot)
}

#[tauri::command]
pub fn delete_image_api_key(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<bool, AppError> {
    let slot = image_api_key_slot(&profile_id)?;
    state.secrets.delete_secret(&slot)?;
    Ok(true)
}

#[tauri::command]
pub fn has_image_api_key(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<bool, AppError> {
    let slot = image_api_key_slot(&profile_id)?;
    state.secrets.has_secret(&slot)
}

#[tauri::command]
pub fn get_cached_scene_art(
    state: State<'_, AppState>,
    request: SceneArtRequest,
) -> Result<Option<SceneArtResponse>, AppError> {
    perform_get_cached_scene_art(&state, request)
}

#[tauri::command]
pub async fn generate_scene_art(
    state: State<'_, AppState>,
    request: SceneArtRequest,
) -> Result<SceneArtResponse, AppError> {
    perform_generate_scene_art(&state, request).await
}

#[tauri::command]
pub fn get_scene_art_cache_stats(state: State<'_, AppState>) -> Result<SceneArtCacheStats, AppError> {
    let cache = state
        .art_cache
        .lock()
        .map_err(|_| AppError::LockPoisoned("art_cache".into()))?;
    cache.stats()
}

#[tauri::command]
pub fn clear_scene_art_cache(state: State<'_, AppState>) -> Result<usize, AppError> {
    let mut cache = state
        .art_cache
        .lock()
        .map_err(|_| AppError::LockPoisoned("art_cache".into()))?;
    cache.clear()
}

#[tauri::command]
pub fn list_dm_personas() -> Result<Vec<DmPersona>, AppError> {
    Ok(load_default_personas()?)
}

#[tauri::command]
pub fn roll_ability_scores(seed: Option<u64>) -> Result<RolledAbilitySet, AppError> {
    let mut roller = match seed {
        Some(s) => DiceRoller::from_seed(s),
        None => DiceRoller::new_random(),
    };
    Ok(roller.roll_4d6_drop_lowest())
}

#[tauri::command]
pub async fn suggest_character_flavor_cmd(
    state: State<'_, AppState>,
    request: CharacterFlavorRequest,
) -> Result<CharacterFlavorResult, AppError> {
    let settings = state.snapshot_settings()?;
    state.compute_arbiter.cancel_art_job(&state.mobile_bridge);
    let _arbiter_guard = if is_local_llm_provider(settings.provider_kind) {
        Some(
            state
                .compute_arbiter
                .acquire_for_llm_turn(&state.mobile_bridge)
                .await,
        )
    } else {
        None
    };
    let provider_opt = settings.build_provider(state.secrets.as_ref()).ok();
    let (cancel_token, _guard) = state.acquire_stream("character_flavor")?;
    let res = suggest_character_flavor(
        provider_opt.as_deref(),
        &request,
        CharacterFlavorConfig::default(),
        cancel_token,
    )
    .await?;
    Ok(res)
}

#[tauri::command]
pub fn create_campaign(
    state: State<'_, AppState>,
    request: CreateCampaignRequest,
) -> Result<CampaignState, AppError> {
    perform_create_campaign(&state, request)
}

#[tauri::command]
pub fn list_campaigns(state: State<'_, AppState>) -> Result<Vec<CampaignRecord>, AppError> {
    let store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    Ok(store.list_campaigns()?)
}

#[tauri::command]
pub fn load_campaign(
    state: State<'_, AppState>,
    campaign_id: String,
) -> Result<CampaignSnapshotResponse, AppError> {
    perform_load_campaign(&state, &campaign_id)
}

#[tauri::command]
pub async fn submit_turn(
    state: State<'_, AppState>,
    request: SubmitTurnRequest,
    on_event: Channel<TurnStreamEvent>,
) -> Result<CommittedTurnResponse, AppError> {
    let settings = state.snapshot_settings()?;
    let provider = settings.build_provider(state.secrets.as_ref())?;
    let emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = on_event.send(ev);
    });
    run_turn_with_provider(&state, provider.as_ref(), request, false, emit).await
}

#[tauri::command]
pub fn cancel_generation(
    state: State<'_, AppState>,
    stream_key: String,
) -> Result<bool, AppError> {
    state.cancel_stream(&stream_key)
}

#[tauri::command]
pub fn rewind_last_turn(
    state: State<'_, AppState>,
    campaign_id: String,
) -> Result<RewindResponse, AppError> {
    perform_rewind_last_turn(&state, &campaign_id)
}

#[tauri::command]
pub async fn regenerate_last_turn(
    state: State<'_, AppState>,
    request: RegenerateTurnRequest,
    on_event: Channel<TurnStreamEvent>,
) -> Result<CommittedTurnResponse, AppError> {
    let settings = state.snapshot_settings()?;
    let provider = settings.build_provider(state.secrets.as_ref())?;
    let emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = on_event.send(ev);
    });
    perform_regenerate_with_provider(&state, provider.as_ref(), request, emit).await
}

#[tauri::command]
pub fn take_rest(
    state: State<'_, AppState>,
    request: TakeRestRequest,
) -> Result<TakeRestResponse, AppError> {
    perform_take_rest(&state, request)
}

#[tauri::command]
pub fn level_up_character(
    state: State<'_, AppState>,
    request: LevelUpRequest,
) -> Result<LevelUpResponse, AppError> {
    perform_level_up(&state, request)
}

#[tauri::command]
pub fn roll_dice(
    state: State<'_, AppState>,
    request: ManualDiceRollRequest,
) -> Result<RollOutcome, AppError> {
    let expr = DiceExpr::from_str(&request.expr)?;
    let mut roller = match request.seed {
        Some(seed) => DiceRoller::from_seed(seed),
        None => DiceRoller::new_random(),
    };
    let outcome = if expr.count == 1 && expr.die == rpg_core::Die::D20 {
        roller.roll_d20(expr.modifier, request.mode.unwrap_or(RollMode::Normal))
    } else {
        roller.roll_expr(expr)
    };

    if let Some(campaign_id) = request.campaign_id {
        state
            .multiplayer
            .ensure_not_guest("commit manual rolls directly (use guest_request_manual_roll)")?;
        let mut store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        let campaign = store.load_campaign_state(&campaign_id)?;
        let actor_id = request
            .actor_id
            .or_else(|| campaign.party.first().map(|p| p.id.clone()))
            .unwrap_or_else(|| "player".to_string());
        let label = request.label.unwrap_or_else(|| request.expr.clone());
        let ev = store.append_event(
            &campaign_id,
            campaign.turn_index,
            now_epoch_s(),
            GameEventPayload::DiceRolled {
                actor_id,
                label,
                outcome: outcome.clone(),
            },
            None,
        )?;
        let updated = store.load_campaign_state(&campaign_id)?;
        drop(store);
        state
            .multiplayer
            .broadcast_host_committed_events(&campaign_id, &[ev], &updated);
    }

    Ok(outcome)
}

#[tauri::command]
pub fn advance_combat_turn(
    state: State<'_, AppState>,
    campaign_id: String,
) -> Result<CampaignState, AppError> {
    state.multiplayer.ensure_not_guest("advance combat turns")?;
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let campaign = store.load_campaign_state(&campaign_id)?;
    if !matches!(campaign.mode, rpg_core::GameMode::Combat(_)) {
        return Err(AppError::Core(rpg_core::CoreError::NotInCombat));
    }
    let ev = store.append_event(
        &campaign_id,
        campaign.turn_index,
        now_epoch_s(),
        GameEventPayload::CombatTurnAdvanced,
        None,
    )?;
    let updated = store.load_campaign_state(&campaign_id)?;
    drop(store);
    state
        .multiplayer
        .broadcast_host_committed_events(&campaign_id, &[ev], &updated);
    Ok(updated)
}

#[tauri::command]
pub fn end_combat(
    state: State<'_, AppState>,
    campaign_id: String,
) -> Result<CampaignState, AppError> {
    state.multiplayer.ensure_not_guest("end combat")?;
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let campaign = store.load_campaign_state(&campaign_id)?;
    if !matches!(campaign.mode, rpg_core::GameMode::Combat(_)) {
        return Err(AppError::Core(rpg_core::CoreError::NotInCombat));
    }
    let ev = store.append_event(
        &campaign_id,
        campaign.turn_index,
        now_epoch_s(),
        GameEventPayload::CombatEnded,
        None,
    )?;
    let updated = store.load_campaign_state(&campaign_id)?;
    drop(store);
    state
        .multiplayer
        .broadcast_host_committed_events(&campaign_id, &[ev], &updated);
    Ok(updated)
}

#[tauri::command]
pub fn list_codex(
    state: State<'_, AppState>,
    campaign_id: String,
    category: Option<CodexCategory>,
) -> Result<Vec<CodexEntry>, AppError> {
    let store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    Ok(store.list_codex_entries(&campaign_id, category)?)
}

#[tauri::command]
pub fn upsert_codex_entry(
    state: State<'_, AppState>,
    entry: CodexEntry,
) -> Result<CodexEntry, AppError> {
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    store.upsert_codex_entry(&entry)?;
    Ok(entry)
}

#[tauri::command]
pub fn list_custom_entities(
    state: State<'_, AppState>,
    filter: Option<EncounterPoolFilter>,
) -> Result<Vec<CustomEntity>, AppError> {
    let store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    Ok(store.list_custom_entities(&filter.unwrap_or_default())?)
}

#[tauri::command]
pub fn upsert_custom_entity(
    state: State<'_, AppState>,
    entity: CustomEntity,
) -> Result<CustomEntity, AppError> {
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    Ok(store.upsert_custom_entity(&entity)?)
}

#[tauri::command]
pub fn set_custom_entity_enabled(
    state: State<'_, AppState>,
    entity_id: String,
    enabled: bool,
) -> Result<bool, AppError> {
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    Ok(store.set_custom_entity_enabled(&entity_id, enabled)?)
}

#[tauri::command]
pub async fn generate_custom_entity(
    state: State<'_, AppState>,
    request: GenerateEntityIpcRequest,
) -> Result<GeneratedEntityResult, AppError> {
    let settings = state.snapshot_settings()?;
    state.compute_arbiter.cancel_art_job(&state.mobile_bridge);
    let _arbiter_guard = if is_local_llm_provider(settings.provider_kind) {
        Some(
            state
                .compute_arbiter
                .acquire_for_llm_turn(&state.mobile_bridge)
                .await,
        )
    } else {
        None
    };
    let provider = settings.build_provider(state.secrets.as_ref())?;
    let (cancel_token, _guard) = state.acquire_stream("entity_generator")?;

    let entity_id = request
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| generate_id("ent"));

    let mut llm_req = EntityGenerationRequest::new(
        entity_id,
        request.concept,
        request.kind,
        request.target_cr,
        now_epoch_s(),
    );
    llm_req.preferred_biomes = request.preferred_biomes;
    llm_req.campaign_id = request.campaign_id.clone();
    llm_req.enabled_for_encounters = request.enabled_for_encounters;
    llm_req.party_levels = request.party_levels;
    llm_req.difficulty = request.difficulty;

    let result = generate_entity(
        provider.as_ref(),
        &llm_req,
        EntityGenerationConfig::default(),
        cancel_token,
    )
    .await?;

    if request.persist {
        let mut store = state
            .store
            .lock()
            .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
        let _ = store.upsert_custom_entity(&result.entity)?;
    }

    if let Some(ref cid) = request.campaign_id {
        let _ = state.record_usage(cid, &result.usage);
    }

    Ok(result)
}

#[tauri::command]
pub async fn generate_world_chronicle(
    state: State<'_, AppState>,
    request: GenerateChronicleIpcRequest,
    on_event: Channel<ChronicleStreamEvent>,
) -> Result<GeneratedChronicleResult, AppError> {
    let settings = state.snapshot_settings()?;
    let provider = settings.build_provider(state.secrets.as_ref())?;
    let emit: Arc<dyn Fn(ChronicleStreamEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = on_event.send(ev);
    });
    run_chronicle_with_provider(&state, provider.as_ref(), request, emit).await
}

#[tauri::command]
pub fn list_world_chronicles(
    state: State<'_, AppState>,
    campaign_id: Option<String>,
) -> Result<Vec<WorldChronicle>, AppError> {
    let store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    Ok(store.list_world_chronicles(campaign_id.as_deref())?)
}

#[tauri::command]
pub fn save_character_legacy(
    state: State<'_, AppState>,
    request: SaveLegacyRequest,
) -> Result<CharacterLegacy, AppError> {
    let mut store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    let campaign = store.load_campaign_state(&request.campaign_id)?;
    let sheet = campaign
        .find_character(&request.character_id)
        .ok_or_else(|| {
            AppError::Core(rpg_core::CoreError::CombatantNotFound(
                request.character_id.clone(),
            ))
        })?;
    let legacy_id = request
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| generate_id("leg"));
    let legacy = CharacterLegacy::from_sheet(
        legacy_id,
        Some(request.campaign_id),
        sheet,
        request.outcome,
        request.deeds_summary,
        request.signature_items,
        now_epoch_s(),
    );
    store.save_character_legacy(&legacy)?;
    Ok(legacy)
}

#[tauri::command]
pub fn list_character_legacies(
    state: State<'_, AppState>,
    campaign_id: Option<String>,
) -> Result<Vec<CharacterLegacy>, AppError> {
    let store = state
        .store
        .lock()
        .map_err(|_| AppError::LockPoisoned("campaign store".into()))?;
    Ok(store.list_character_legacies(campaign_id.as_deref())?)
}

#[tauri::command]
pub fn export_campaign_bundle_cmd(
    state: State<'_, AppState>,
    request: ExportBundleRequest,
) -> Result<ExportBundleResponse, AppError> {
    perform_export_bundle(&state, request)
}

#[tauri::command]
pub fn import_campaign_bundle_cmd(
    state: State<'_, AppState>,
    request: ImportBundleRequest,
) -> Result<ImportBundleResponse, AppError> {
    perform_import_bundle(&state, request)
}

// ============================================================================
// Milestone 5: Hardware Profiler & Resumable On-Device Model Downloader
// ============================================================================

pub fn perform_get_hardware_profile_and_models(
    state: &AppState,
    override_ram_gb: Option<u32>,
) -> Result<HardwareRecommendationReport, AppError> {
    let settings = state.snapshot_settings()?;
    let catalog = load_mobile_model_catalog()?;
    let native_override = state.mobile_bridge.probe_native_hardware();
    let hardware = detect_hardware_profile(&state.paths.models_dir, native_override, override_ram_gb);
    build_hardware_recommendation_report(
        hardware,
        &catalog,
        &state.paths.models_dir,
        settings.local_model_path.as_deref(),
    )
}

pub fn perform_get_local_runtime_diagnostics(
    state: &AppState,
) -> Result<LocalRuntimeDiagnostics, AppError> {
    let settings = state.snapshot_settings()?;
    let native_override = state.mobile_bridge.probe_native_hardware();
    let hardware = detect_hardware_profile(&state.paths.models_dir, native_override, None);
    Ok(build_local_runtime_diagnostics(
        hardware,
        settings.local_accelerator,
        settings.local_gpu_layers,
    ))
}

pub async fn perform_download_mobile_model(
    state: &AppState,
    model_id: &str,
    options: DownloadOptions,
    emit: Arc<dyn Fn(ModelDownloadEvent) + Send + Sync>,
) -> Result<DownloadedModelInfo, AppError> {
    let catalog = load_mobile_model_catalog()?;
    let (_tier_id, spec) = find_catalog_model(&catalog, model_id)
        .ok_or_else(|| AppError::ModelNotFound(model_id.to_string()))?;

    let native_override = state.mobile_bridge.probe_native_hardware();
    let hardware = detect_hardware_profile(&state.paths.models_dir, native_override, None);

    let stream_key = format!("download:{}", spec.id);
    let (cancel_token, _guard) = state.acquire_stream(&stream_key)?;

    download_model_resumable(
        &spec,
        &state.paths.models_dir,
        hardware.free_disk_mb,
        &state.mobile_bridge,
        cancel_token,
        options,
        emit,
    )
    .await
}

pub fn perform_cancel_model_download(state: &AppState, model_id: &str) -> Result<bool, AppError> {
    let stream_key = format!("download:{model_id}");
    state.cancel_stream(&stream_key)
}

pub fn perform_delete_mobile_model(state: &AppState, model_id: &str) -> Result<bool, AppError> {
    let catalog = load_mobile_model_catalog()?;
    let (_tier_id, spec) = find_catalog_model(&catalog, model_id)
        .ok_or_else(|| AppError::ModelNotFound(model_id.to_string()))?;

    // Cancel any active transfer first so file handles are released.
    let _ = perform_cancel_model_download(state, &spec.id);
    #[cfg(feature = "local-llama")]
    rpg_llm::clear_cached_local_model();
    let removed = delete_model_files(&state.paths.models_dir, &spec.filename)?;

    // Clear `local_model_path` if it pointed to the deleted model.
    let deleted_path = state.paths.models_dir.join(&spec.filename);
    let mut settings = state.snapshot_settings()?;
    if settings
        .local_model_path
        .as_deref()
        .is_some_and(|p| std::path::Path::new(p) == deleted_path)
    {
        settings.local_model_path = None;
        let _ = perform_update_settings(state, settings);
    }

    Ok(removed)
}

pub fn perform_activate_local_model(
    state: &AppState,
    model_id: &str,
    provider_kind: Option<LlmProviderKind>,
) -> Result<PublicSettingsView, AppError> {
    let catalog = load_mobile_model_catalog()?;
    let (_tier_id, spec) = find_catalog_model(&catalog, model_id)
        .ok_or_else(|| AppError::ModelNotFound(model_id.to_string()))?;

    let status = inspect_model_install_status(&state.paths.models_dir, &spec);
    let ModelInstallStatus::Installed { file_path, .. } = status else {
        return Err(AppError::Config(format!(
            "Model '{}' is not downloaded yet. Complete the download before activating it.",
            spec.name
        )));
    };

    let mut settings = state.snapshot_settings()?;
    if settings.local_model_path.as_deref() != Some(file_path.as_str()) {
        #[cfg(feature = "local-llama")]
        rpg_llm::clear_cached_local_model();
    }
    settings.local_model_path = Some(file_path);
    settings.model = spec.id;
    settings.provider_kind = provider_kind.unwrap_or(LlmProviderKind::LocalLlamaCpp);
    perform_update_settings(state, settings)
}

#[tauri::command]
pub fn get_hardware_profile_and_models(
    state: State<'_, AppState>,
    override_ram_gb: Option<u32>,
) -> Result<HardwareRecommendationReport, AppError> {
    perform_get_hardware_profile_and_models(&state, override_ram_gb)
}

#[tauri::command]
pub fn get_local_runtime_diagnostics(
    state: State<'_, AppState>,
) -> Result<LocalRuntimeDiagnostics, AppError> {
    perform_get_local_runtime_diagnostics(&state)
}

#[tauri::command]
pub async fn download_mobile_model(
    state: State<'_, AppState>,
    model_id: String,
    on_event: Channel<ModelDownloadEvent>,
) -> Result<DownloadedModelInfo, AppError> {
    let emit: Arc<dyn Fn(ModelDownloadEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = on_event.send(ev);
    });
    perform_download_mobile_model(&state, &model_id, DownloadOptions::default(), emit).await
}

#[tauri::command]
pub fn cancel_model_download(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<bool, AppError> {
    perform_cancel_model_download(&state, &model_id)
}

#[tauri::command]
pub fn delete_mobile_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<bool, AppError> {
    perform_delete_mobile_model(&state, &model_id)
}

#[tauri::command]
pub fn activate_local_model(
    state: State<'_, AppState>,
    model_id: String,
    provider_kind: Option<LlmProviderKind>,
) -> Result<PublicSettingsView, AppError> {
    perform_activate_local_model(&state, &model_id, provider_kind)
}

// ============================================================================
// On-Device Stable Diffusion (`stable-diffusion.cpp`) Model Management
// ============================================================================

pub fn perform_get_local_image_models_status(
    state: &AppState,
    override_ram_gb: Option<u32>,
) -> Result<LocalImageModelsReport, AppError> {
    let settings = state.snapshot_settings()?;
    let native_override = state.mobile_bridge.probe_native_hardware();
    let hardware =
        detect_hardware_profile(&state.paths.models_dir, native_override, override_ram_gb);
    build_local_image_models_report(
        hardware,
        &state.paths.models_dir,
        settings.image_art.local_model_path.as_deref(),
        settings.image_art.local_taesd_path.as_deref(),
    )
}

pub async fn perform_download_local_image_model(
    state: &AppState,
    model_id: &str,
    options: DownloadOptions,
    emit: Arc<dyn Fn(ModelDownloadEvent) + Send + Sync>,
) -> Result<DownloadedModelInfo, AppError> {
    let catalog = load_local_image_model_catalog()?;
    let spec = find_local_image_model(&catalog, model_id)
        .ok_or_else(|| AppError::ModelNotFound(model_id.to_string()))?;

    let native_override = state.mobile_bridge.probe_native_hardware();
    let hardware = detect_hardware_profile(&state.paths.models_dir, native_override, None);

    let stream_key = format!("download_img:{}", spec.id);
    let (cancel_token, _guard) = state.acquire_stream(&stream_key)?;

    if spec.pack_files.is_empty() {
        let dl_spec = spec.to_mobile_download_spec();
        return download_model_resumable(
            &dl_spec,
            &state.paths.models_dir,
            hardware.free_disk_mb,
            &state.mobile_bridge,
            cancel_token,
            options,
            emit,
        )
        .await;
    }

    // Multi-file QNN pack download: fetch each file sequentially into `<models_dir>/qnn/<pack_id>/`
    // using the exact same resumable HTTP Range + SHA-256 pipeline, then write `manifest.json`.
    let pack_dir = spec.resolve_pack_dir(&state.paths.models_dir);
    std::fs::create_dir_all(&pack_dir)?;

    if !options.skip_disk_space_check && hardware.free_disk_mb < spec.min_free_disk_mb {
        let err = AppError::InsufficientStorage(format!(
            "model pack '{}' requires at least {} MB free disk space (only {} MB available)",
            spec.name, spec.min_free_disk_mb, hardware.free_disk_mb
        ));
        emit(ModelDownloadEvent::Error {
            model_id: spec.id.clone(),
            code: err.code().to_string(),
            message: err.to_string(),
        });
        return Err(err);
    }

    let total_files = spec.pack_files.len().max(1);
    let mut total_bytes: u64 = 0;
    let mut all_verified = true;
    let mut file_names = Vec::with_capacity(total_files);

    for (idx, pf) in spec.pack_files.iter().enumerate() {
        if cancel_token.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let child_spec = spec.file_download_spec(pf, idx);
        let parent_id = spec.id.clone();
        let emit_outer = Arc::clone(&emit);
        let child_emit: Arc<dyn Fn(ModelDownloadEvent) + Send + Sync> = Arc::new(move |ev| {
            let mapped = match ev {
                ModelDownloadEvent::Started {
                    filename,
                    resumed_from_bytes,
                    total_bytes,
                    expected_sha256,
                    ..
                } => ModelDownloadEvent::Started {
                    model_id: parent_id.clone(),
                    filename,
                    resumed_from_bytes,
                    total_bytes,
                    expected_sha256,
                },
                ModelDownloadEvent::Progress {
                    downloaded_bytes,
                    total_bytes,
                    speed_bytes_per_sec,
                    fraction,
                    ..
                } => {
                    let combined_frac = fraction
                        .map(|f| ((idx as f64) + f.clamp(0.0, 1.0)) / (total_files as f64));
                    ModelDownloadEvent::Progress {
                        model_id: parent_id.clone(),
                        downloaded_bytes,
                        total_bytes,
                        speed_bytes_per_sec,
                        fraction: combined_frac,
                    }
                }
                ModelDownloadEvent::Verifying { .. } => ModelDownloadEvent::Verifying {
                    model_id: parent_id.clone(),
                },
                ModelDownloadEvent::Paused {
                    downloaded_bytes,
                    total_bytes,
                    ..
                } => ModelDownloadEvent::Paused {
                    model_id: parent_id.clone(),
                    downloaded_bytes,
                    total_bytes,
                },
                ModelDownloadEvent::Error { code, message, .. } => ModelDownloadEvent::Error {
                    model_id: parent_id.clone(),
                    code,
                    message,
                },
                // Suppress intermediate per-file Completed events until the full pack manifest is written.
                ModelDownloadEvent::Completed(_) => return,
            };
            emit_outer(mapped);
        });

        let mut child_opts = options.clone();
        child_opts.skip_disk_space_check = true;
        let info = download_model_resumable(
            &child_spec,
            &pack_dir,
            hardware.free_disk_mb,
            &state.mobile_bridge,
            cancel_token.clone(),
            child_opts,
            child_emit,
        )
        .await?;
        total_bytes = total_bytes.saturating_add(info.file_size_bytes);
        all_verified &= info.verified;
        file_names.push(pf.filename.clone());
    }

    let manifest = serde_json::json!({
        "id": spec.id,
        "name": spec.name,
        "format": spec.format,
        "runtime": spec.runtime,
        "quantization": spec.quantization,
        "recommended_width": spec.recommended_width,
        "recommended_height": spec.recommended_height,
        "recommended_steps": spec.recommended_steps,
        "recommended_cfg_scale": spec.recommended_cfg_scale,
        "recommended_sampler": spec.recommended_sampler,
        "files": file_names,
    });
    let manifest_path = pack_dir.join("manifest.json");
    std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;

    let info = DownloadedModelInfo {
        model_id: spec.id.clone(),
        filename: "manifest.json".to_string(),
        file_path: pack_dir.to_string_lossy().to_string(),
        file_size_bytes: total_bytes,
        sha256: String::new(),
        verified: all_verified,
        resumed_from_bytes: 0,
    };
    emit(ModelDownloadEvent::Completed(info.clone()));
    Ok(info)
}

pub fn perform_cancel_local_image_model_download(
    state: &AppState,
    model_id: &str,
) -> Result<bool, AppError> {
    let stream_key = format!("download_img:{model_id}");
    state.cancel_stream(&stream_key)
}

pub fn perform_delete_local_image_model(
    state: &AppState,
    model_id: &str,
) -> Result<bool, AppError> {
    let catalog = load_local_image_model_catalog()?;
    let spec = find_local_image_model(&catalog, model_id)
        .ok_or_else(|| AppError::ModelNotFound(model_id.to_string()))?;

    let _ = perform_cancel_local_image_model_download(state, &spec.id);
    let (removed, deleted_path) = if spec.pack_files.is_empty() {
        let ok = delete_model_files(&state.paths.models_dir, &spec.filename)?;
        (ok, state.paths.models_dir.join(&spec.filename))
    } else {
        let pack_dir = spec.resolve_pack_dir(&state.paths.models_dir);
        let ok = if pack_dir.exists() {
            std::fs::remove_dir_all(&pack_dir)?;
            true
        } else {
            false
        };
        (ok, pack_dir)
    };

    let mut settings = state.snapshot_settings()?;
    let mut changed = false;
    if settings
        .image_art
        .local_model_path
        .as_deref()
        .is_some_and(|p| std::path::Path::new(p) == deleted_path)
    {
        settings.image_art.local_model_path = None;
        changed = true;
    }
    if settings
        .image_art
        .local_taesd_path
        .as_deref()
        .is_some_and(|p| std::path::Path::new(p) == deleted_path)
    {
        settings.image_art.local_taesd_path = None;
        changed = true;
    }
    if changed {
        let _ = perform_update_settings(state, settings);
    }

    Ok(removed)
}

pub fn perform_activate_local_image_model(
    state: &AppState,
    model_id: &str,
) -> Result<PublicSettingsView, AppError> {
    let catalog = load_local_image_model_catalog()?;
    let spec = find_local_image_model(&catalog, model_id)
        .ok_or_else(|| AppError::ModelNotFound(model_id.to_string()))?;

    let status = inspect_image_model_install_status(&state.paths.models_dir, &spec);
    let ModelInstallStatus::Installed { file_path, .. } = status else {
        return Err(AppError::Config(format!(
            "Local image model '{}' is not downloaded yet. Complete the download before activating it.",
            spec.name
        )));
    };

    let mut settings = state.snapshot_settings()?;
    match spec.kind {
        LocalImageModelKind::Checkpoint => {
            settings.image_art.enabled = true;
            settings.image_art.provider_kind = ImageProviderKind::LocalOnDevice;
            settings.image_art.local_model_path = Some(file_path);
            settings.image_art.model = spec.id;
            settings.image_art.width = spec.recommended_width;
            settings.image_art.height = spec.recommended_height;
            settings.image_art.steps = spec.recommended_steps;
            settings.image_art.cfg_scale = spec.recommended_cfg_scale;

            // Auto-wire TAESD decoder if already downloaded on disk.
            if settings.image_art.local_taesd_path.is_none() {
                if let Some(taesd) = catalog
                    .models
                    .iter()
                    .find(|m| m.kind == LocalImageModelKind::Taesd)
                {
                    if let ModelInstallStatus::Installed {
                        file_path: taesd_path,
                        ..
                    } = inspect_model_install_status(
                        &state.paths.models_dir,
                        &taesd.to_mobile_download_spec(),
                    ) {
                        settings.image_art.local_taesd_path = Some(taesd_path);
                    }
                }
            }
        }
        LocalImageModelKind::Taesd => {
            settings.image_art.local_taesd_path = Some(file_path);
        }
        LocalImageModelKind::BgRemover => {
            // `ormbg.tflite` is resolved automatically by BgRemover from `<models_dir>/ormbg.tflite`.
            settings.image_art.enabled = true;
            if settings.image_art.provider_kind == ImageProviderKind::Disabled {
                settings.image_art.provider_kind = ImageProviderKind::LocalOnDevice;
            }
        }
        LocalImageModelKind::QnnPack => {
            settings.image_art.enabled = true;
            settings.image_art.provider_kind = ImageProviderKind::LocalOnDevice;
            settings.image_art.local_model_path = Some(file_path);
            settings.image_art.model = spec.id;
            settings.image_art.width = spec.recommended_width;
            settings.image_art.height = spec.recommended_height;
            settings.image_art.steps = spec.recommended_steps;
            settings.image_art.cfg_scale = spec.recommended_cfg_scale;
        }
    }
    perform_update_settings(state, settings)
}

#[tauri::command]
pub fn get_local_image_models_status(
    state: State<'_, AppState>,
    override_ram_gb: Option<u32>,
) -> Result<LocalImageModelsReport, AppError> {
    perform_get_local_image_models_status(&state, override_ram_gb)
}

#[tauri::command]
pub async fn download_local_image_model(
    state: State<'_, AppState>,
    model_id: String,
    on_event: Channel<ModelDownloadEvent>,
) -> Result<DownloadedModelInfo, AppError> {
    let emit: Arc<dyn Fn(ModelDownloadEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = on_event.send(ev);
    });
    perform_download_local_image_model(&state, &model_id, DownloadOptions::default(), emit).await
}

#[tauri::command]
pub fn cancel_local_image_model_download(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<bool, AppError> {
    perform_cancel_local_image_model_download(&state, &model_id)
}

#[tauri::command]
pub fn delete_local_image_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<bool, AppError> {
    perform_delete_local_image_model(&state, &model_id)
}

#[tauri::command]
pub fn activate_local_image_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<PublicSettingsView, AppError> {
    perform_activate_local_image_model(&state, &model_id)
}

// ============================================================================
// Milestone 6C: Host-Authoritative Zero-Relay P2P Multiplayer IPC Commands
// ============================================================================

#[tauri::command]
pub fn subscribe_multiplayer_events(
    state: State<'_, AppState>,
    on_event: Channel<MultiplayerEvent>,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    let mut rx = state.multiplayer.subscribe_events();
    let snapshot = state.multiplayer.status_snapshot()?;
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if on_event.send(ev).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(snapshot)
}

#[tauri::command]
pub fn get_multiplayer_status(
    state: State<'_, AppState>,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.status_snapshot()
}

#[tauri::command]
pub fn get_guest_campaign_snapshot(
    state: State<'_, AppState>,
) -> Result<Option<GuestCampaignSnapshot>, AppError> {
    state.multiplayer.guest_campaign_snapshot()
}

#[tauri::command]
pub async fn run_nat_diagnostics(
    state: State<'_, AppState>,
) -> Result<rpg_net::NatDiagnosticReport, AppError> {
    state.multiplayer.run_nat_diagnostics().await
}

#[tauri::command]
pub async fn discover_lan_hosts(
    state: State<'_, AppState>,
    scan_ms: Option<u64>,
) -> Result<Vec<rpg_net::LanDiscoveredHost>, AppError> {
    state.multiplayer.discover_lan_hosts(scan_ms).await
}

#[tauri::command]
pub async fn host_campaign(
    state: State<'_, AppState>,
    request: HostCampaignRequest,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.host_campaign(request).await
}

#[tauri::command]
pub async fn join_campaign_by_room_code(
    state: State<'_, AppState>,
    request: JoinRoomCodeRequest,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.join_campaign_by_room_code(request).await
}

#[tauri::command]
pub async fn create_offline_join_answer(
    state: State<'_, AppState>,
    request: OfflineJoinInitRequest,
) -> Result<OfflineJoinPendingResponse, AppError> {
    state.multiplayer.create_offline_join_answer(request).await
}

#[tauri::command]
pub async fn accept_offline_guest_answer(
    state: State<'_, AppState>,
    answer_token: String,
) -> Result<crate::multiplayer::OfflineGuestAuthorized, AppError> {
    state
        .multiplayer
        .accept_offline_guest_answer(&answer_token)
        .await
}

#[tauri::command]
pub async fn complete_offline_join(
    state: State<'_, AppState>,
    request: CompleteOfflineJoinRequest,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.complete_offline_join(request).await
}

#[tauri::command]
pub async fn join_campaign_direct(
    state: State<'_, AppState>,
    request: DirectJoinRequest,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.join_campaign_direct(request).await
}

#[tauri::command]
pub async fn reconnect_multiplayer_session(
    state: State<'_, AppState>,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.reconnect_session().await
}

#[tauri::command]
pub async fn leave_multiplayer_session(
    state: State<'_, AppState>,
    reason: Option<String>,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.leave_session(reason).await
}

#[tauri::command]
pub fn submit_party_intent(
    state: State<'_, AppState>,
    request: SubmitPartyIntentRequest,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.submit_party_intent(request)
}

#[tauri::command]
pub fn set_party_ready(
    state: State<'_, AppState>,
    ready: bool,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.set_party_ready(ready)
}

#[tauri::command]
pub async fn trigger_party_turn(
    state: State<'_, AppState>,
    request: TriggerPartyTurnRequest,
    on_event: Channel<TurnStreamEvent>,
) -> Result<CommittedTurnResponse, AppError> {
    let settings = state.snapshot_settings()?;
    let provider = settings.build_provider(state.secrets.as_ref())?;
    let emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = on_event.send(ev);
    });
    state
        .multiplayer
        .host_trigger_party_turn_with_provider(&state, provider.as_ref(), request, emit)
        .await
}

#[tauri::command]
pub async fn host_override_combat_turn(
    state: State<'_, AppState>,
    request: HostOverrideCombatRequest,
    on_event: Channel<TurnStreamEvent>,
) -> Result<HostOverrideCombatResponse, AppError> {
    let provider = if request.skip_turn
        || request
            .override_intent
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        None
    } else {
        let settings = state.snapshot_settings()?;
        Some(settings.build_provider(state.secrets.as_ref())?)
    };
    let emit: Arc<dyn Fn(TurnStreamEvent) + Send + Sync> = Arc::new(move |ev| {
        let _ = on_event.send(ev);
    });
    state
        .multiplayer
        .host_override_combat_turn_with_provider(&state, provider.as_deref(), request, emit)
        .await
}

#[tauri::command]
pub fn send_party_chat(
    state: State<'_, AppState>,
    request: SendPartyChatRequest,
) -> Result<PartyChatMessage, AppError> {
    state.multiplayer.send_party_chat(request)
}

#[tauri::command]
pub fn guest_request_manual_roll(
    state: State<'_, AppState>,
    request: GuestManualRollRequest,
) -> Result<bool, AppError> {
    state.multiplayer.guest_request_manual_roll(request)
}

#[tauri::command]
pub fn guest_request_rest(
    state: State<'_, AppState>,
    request: GuestRestRequest,
) -> Result<bool, AppError> {
    state.multiplayer.guest_request_rest(request)
}

#[tauri::command]
pub fn guest_request_level_up(
    state: State<'_, AppState>,
    request: GuestLevelUpRequest,
) -> Result<bool, AppError> {
    state.multiplayer.guest_request_level_up(request)
}

#[tauri::command]
pub fn kick_party_peer(
    state: State<'_, AppState>,
    peer_id: String,
    reason: Option<String>,
) -> Result<MultiplayerStatusSnapshot, AppError> {
    state.multiplayer.kick_peer(&peer_id, reason)
}
