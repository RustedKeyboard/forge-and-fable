import type {
  AppSettings,
  ArtBackendStatus,
  ArtRequest,
  ArtResult,
  CampaignRecord,
  CampaignSnapshotResponse,
  CampaignState,
  CharacterFlavorRequest,
  CharacterFlavorResult,
  CharacterFlavorSuggestion,
  CharacterLegacy,
  ChronicleChunkBeats,
  ChronicleStreamEvent,
  CodexCategory,
  CodexEntry,
  CommittedTurnResponse,
  CompleteOfflineJoinRequest,
  ContinuitySeed,
  CreateCampaignRequest,
  CustomEntity,
  DirectJoinRequest,
  DmPersona,
  DownloadedModelInfo,
  EncounterPoolFilter,
  ExportBundleRequest,
  ExportBundleResponse,
  GameEvent,
  GenerateChronicleIpcRequest,
  GenerateEntityIpcRequest,
  GeneratedChronicleResult,
  GeneratedEntityResult,
  GuestCampaignSnapshot,
  GuestLevelUpRequest,
  GuestManualRollRequest,
  GuestRestRequest,
  HardwareRecommendationReport,
  HostCampaignRequest,
  HostOverrideCombatRequest,
  HostOverrideCombatResponse,
  ImportBundleRequest,
  ImportBundleResponse,
  JoinRoomCodeRequest,
  LanDiscoveredHost,
  LevelUpRequest,
  LevelUpResponse,
  LlmProviderKind,
  LocalImageModelsReport,
  LocalRuntimeDiagnostics,
  ManualDiceRollRequest,
  ModelDownloadEvent,
  MultiplayerEvent,
  MultiplayerStatusSnapshot,
  NatDiagnosticReport,
  OfflineGuestAuthorized,
  OfflineJoinInitRequest,
  OfflineJoinPendingResponse,
  PartyChatMessage,
  PublicSettingsView,
  RegenerateTurnRequest,
  RewindResponse,
  RolledAbilitySet,
  RollOutcome,
  SaveLegacyRequest,
  SceneArtCacheStats,
  SceneArtRequest,
  SceneArtResponse,
  SendPartyChatRequest,
  SubmitPartyIntentRequest,
  SubmitTurnRequest,
  TakeRestRequest,
  TakeRestResponse,
  TriggerPartyTurnRequest,
  TurnParseStatus,
  TurnStatePayload,
  TurnStreamEvent,
  UsageStats,
  WorldChronicle,
} from '../../types/ipc';
import { adjudicateTurn } from './adjudicator';
import { pwaDb, type CampaignBundleData, type PwaDatabase } from './db';
import {
  completeChatJson,
  emptyUsage,
  mergeUsage,
  streamChatCompletion,
} from './llmClient';
import {
  buildCharacterFlavorMessages,
  buildChronicleMapMessages,
  buildChronicleReduceMessages,
  buildEntityGenerationMessages,
  buildJsonRepairMessages,
  buildTurnMessages,
  BUILTIN_DM_PERSONAS,
  offlineCharacterFlavor,
  resolveValidBiomes,
} from './promptBuilder';
import {
  activeTimeline,
  buildCampaignRecordFromState,
  buildCharacterSheet,
  buildTieredMemoryView,
  CAMPAIGN_BUNDLE_SCHEMA_VERSION,
  chunkEventsForChronicle,
  clampEntityStats,
  compareCr,
  computeLevelUp,
  computeLongRest,
  computeShortRest,
  estimateTokens,
  evaluateEncounterBudget,
  parseDiceExpr,
  replayCampaignEvents,
  SeededDiceRoller,
  validateAndPrepareBundleImport,
} from './rulesEngine';
import { generateByokSceneArt, lookupCachedSceneArt } from './sceneArtClient';
import {
  DelimitedStreamParser,
  fallbackTurnStatePayload,
  parseTurnStatePayload,
} from './streamParser';

function nowSec(): number {
  return Math.floor(Date.now() / 1000);
}

function uid(prefix: string): string {
  return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

function nativeOnlyError(feature: string): never {
  throw {
    code: 'not_supported_on_web',
    message: `${feature} requires the native Desktop or Android Tauri app and is not available in the standalone iOS PWA.`,
  };
}

export class WebPwaBackend {
  private readonly db: PwaDatabase;
  private readonly activeControllers = new Map<string, AbortController>();
  private readonly sessionUsage = new Map<string, UsageStats>();
  private readonly lastEngineEventsByCampaign = new Map<string, string[]>();

  constructor(db: PwaDatabase = pwaDb) {
    this.db = db;
  }

  private async buildPublicSettingsView(settings?: AppSettings): Promise<PublicSettingsView> {
    const s = settings ?? (await this.db.getSettings());
    const [apiKey, imageKey] = await Promise.all([
      this.db.getApiKey(s.profile_id),
      this.db.getImageApiKey(s.image_art.profile_id),
    ]);
    return {
      settings: structuredClone(s),
      has_api_key: Boolean(apiKey?.trim()),
      has_image_api_key: Boolean(imageKey?.trim()),
      secret_store_backend: 'browser_indexeddb_local',
      db_path: 'IndexedDB (forge_and_fable_pwa_v1)',
      exports_dir: 'iOS Share Sheet / Browser Downloads',
      models_dir: 'Not used in standalone PWA (BYOK cloud mode)',
    };
  }

  private getSessionUsage(campaignId: string): UsageStats {
    return this.sessionUsage.get(campaignId) ?? emptyUsage();
  }

  private addSessionUsage(campaignId: string, delta: UsageStats): UsageStats {
    const merged = mergeUsage(this.getSessionUsage(campaignId), delta);
    this.sessionUsage.set(campaignId, merged);
    return merged;
  }

  // ---------------- Settings & API Keys ----------------

  async getAppSettings(): Promise<PublicSettingsView> {
    return this.buildPublicSettingsView();
  }

  async updateAppSettings(settings: AppSettings): Promise<PublicSettingsView> {
    await this.db.saveSettings(settings);
    return this.buildPublicSettingsView(settings);
  }

  async setProviderApiKey(profileId: string, apiKey: string): Promise<boolean> {
    await this.db.setApiKey(profileId, apiKey.trim());
    return true;
  }

  async deleteProviderApiKey(profileId: string): Promise<boolean> {
    await this.db.deleteApiKey(profileId);
    return true;
  }

  async hasProviderApiKey(profileId: string): Promise<boolean> {
    const key = await this.db.getApiKey(profileId);
    return Boolean(key?.trim());
  }

  async setImageApiKey(profileId: string, apiKey: string): Promise<boolean> {
    await this.db.setImageApiKey(profileId, apiKey.trim());
    return true;
  }

  async deleteImageApiKey(profileId: string): Promise<boolean> {
    await this.db.deleteImageApiKey(profileId);
    return true;
  }

  async hasImageApiKey(profileId: string): Promise<boolean> {
    const key = await this.db.getImageApiKey(profileId);
    return Boolean(key?.trim());
  }

  // ---------------- Scene Art ----------------

  async getCachedSceneArt(request: SceneArtRequest): Promise<SceneArtResponse | null> {
    const settings = await this.db.getSettings();
    return lookupCachedSceneArt(this.db, settings.image_art, request);
  }

  async generateSceneArt(request: SceneArtRequest): Promise<SceneArtResponse> {
    const settings = await this.db.getSettings();
    const apiKey = await this.db.getImageApiKey(settings.image_art.profile_id);
    const controller = new AbortController();
    this.activeControllers.set('scene_art', controller);
    try {
      return await generateByokSceneArt({
        db: this.db,
        cfg: settings.image_art,
        apiKey,
        request,
        signal: controller.signal,
      });
    } finally {
      this.activeControllers.delete('scene_art');
    }
  }

  async getSceneArtCacheStats(): Promise<SceneArtCacheStats> {
    return this.db.getSceneArtStats();
  }

  async clearSceneArtCache(): Promise<number> {
    return this.db.clearSceneArt();
  }

  // ---------------- Personas, Ability Roll & Character Flavor ----------------

  async listDmPersonas(): Promise<DmPersona[]> {
    return structuredClone(BUILTIN_DM_PERSONAS);
  }

  async rollAbilityScores(seed?: number): Promise<RolledAbilitySet> {
    const roller = new SeededDiceRoller(
      seed !== undefined && seed !== null ? seed : Math.floor(Math.random() * 0xffffffff),
    );
    return roller.roll4d6DropLowestSet();
  }

  async suggestCharacterFlavor(request: CharacterFlavorRequest): Promise<CharacterFlavorResult> {
    const settings = await this.db.getSettings();
    const apiKey = await this.db.getApiKey(settings.profile_id);
    if (!apiKey?.trim() && settings.provider_kind !== 'ollama') {
      return {
        suggestion: offlineCharacterFlavor(request),
        used_offline_fallback: true,
        fallback_reason: 'No BYOK API key configured yet; using offline SRD flavor tables.',
        usage: emptyUsage(),
      };
    }

    const controller = new AbortController();
    const key = 'character_flavor';
    this.activeControllers.set(key, controller);
    try {
      const res = await completeChatJson({
        settings,
        apiKey,
        messages: buildCharacterFlavorMessages(request),
        temperature: 0.85,
        maxTokens: 650,
        signal: controller.signal,
      });
      const parsed = JSON.parse(res.text) as Partial<CharacterFlavorSuggestion>;
      const fallback = offlineCharacterFlavor(request);
      const suggestion: CharacterFlavorSuggestion = {
        names:
          Array.isArray(parsed.names) && parsed.names.length > 0
            ? parsed.names.filter((n): n is string => typeof n === 'string' && n.trim().length > 0).slice(0, 4)
            : fallback.names,
        backstory:
          typeof parsed.backstory === 'string' && parsed.backstory.trim()
            ? parsed.backstory.trim()
            : fallback.backstory,
        personality_traits:
          Array.isArray(parsed.personality_traits) && parsed.personality_traits.length > 0
            ? parsed.personality_traits.filter((t): t is string => typeof t === 'string' && t.trim().length > 0).slice(0, 2)
            : fallback.personality_traits,
        ideal: typeof parsed.ideal === 'string' && parsed.ideal.trim() ? parsed.ideal.trim() : fallback.ideal,
        bond: typeof parsed.bond === 'string' && parsed.bond.trim() ? parsed.bond.trim() : fallback.bond,
        flaw: typeof parsed.flaw === 'string' && parsed.flaw.trim() ? parsed.flaw.trim() : fallback.flaw,
        appearance_hook:
          typeof parsed.appearance_hook === 'string' && parsed.appearance_hook.trim()
            ? parsed.appearance_hook.trim()
            : fallback.appearance_hook,
      };
      return {
        suggestion,
        used_offline_fallback: false,
        fallback_reason: null,
        usage: res.usage,
      };
    } catch (err) {
      return {
        suggestion: offlineCharacterFlavor(request),
        used_offline_fallback: true,
        fallback_reason:
          err && typeof err === 'object' && 'message' in err
            ? String((err as { message: unknown }).message)
            : String(err),
        usage: emptyUsage(),
      };
    } finally {
      this.activeControllers.delete(key);
    }
  }

  // ---------------- Campaigns & Core Play ----------------

  async createCampaign(request: CreateCampaignRequest): Promise<CampaignState> {
    const id = request.campaign_id?.trim() || uid('camp');
    const existing = await this.db.getCampaignRecord(id);
    if (existing) {
      throw { code: 'campaign_already_exists', message: `Campaign '${id}' already exists.` };
    }

    const basePersona =
      request.custom_persona ??
      BUILTIN_DM_PERSONAS.find((p) => p.id === request.persona_id) ??
      BUILTIN_DM_PERSONAS[0];

    const persona: DmPersona = {
      ...structuredClone(basePersona),
      verbosity: request.persona_sliders?.verbosity ?? basePersona.verbosity,
      lethality: request.persona_sliders?.lethality ?? basePersona.lethality,
      humor: request.persona_sliders?.humor ?? basePersona.humor,
      pacing: request.persona_sliders?.pacing ?? basePersona.pacing,
    };

    const party = request.party.map(buildCharacterSheet);
    if (party.length === 0) {
      throw { code: 'invalid_input', message: 'Party must contain at least one character.' };
    }

    const scene = request.initial_scene ?? {
      biome: 'tavern',
      time_of_day: 'night',
      weather: 'clear',
      lighting: 'torchlight_flicker',
      mood: 'calm',
    };
    const rngSeed = request.rng_seed ?? Math.floor(Math.random() * 900_000) + 1000;
    const ts = nowSec();
    const evId = await this.db.nextEventId();

    const createdEvent: GameEvent = {
      id: evId,
      campaign_id: id,
      seq: 1,
      turn_index: 0,
      timestamp_epoch_s: ts,
      event_type: 'campaign_created',
      payload: {
        type: 'campaign_created',
        title: request.title.trim(),
        difficulty: request.difficulty,
        persona,
        rng_seed: rngSeed,
        initial_party: party,
        initial_scene: scene,
      },
      narrative_text: null,
    };

    const state = replayCampaignEvents([createdEvent]);
    const record = buildCampaignRecordFromState(state, ts, ts);
    await this.db.putCampaignRecord(record);
    await this.db.appendEvent(createdEvent);
    return state;
  }

  async listCampaigns(): Promise<CampaignRecord[]> {
    return this.db.listCampaignRecords();
  }

  async loadCampaign(campaignId: string): Promise<CampaignSnapshotResponse> {
    const [record, events, codex, summaries, settings] = await Promise.all([
      this.db.getCampaignRecord(campaignId),
      this.db.listEvents(campaignId),
      this.db.listCodexEntries(campaignId, null),
      this.db.listRollingSummaries(campaignId),
      this.db.getSettings(),
    ]);
    if (!record || events.length === 0) {
      throw { code: 'campaign_not_found', message: `Campaign '${campaignId}' not found.` };
    }
    const state = replayCampaignEvents(events);
    const tieredMemory = buildTieredMemoryView(
      events,
      summaries,
      codex,
      settings.hot_window_turns,
    );
    return {
      state,
      events,
      codex,
      tiered_memory: tieredMemory,
      session_usage: structuredClone(this.getSessionUsage(campaignId)),
    };
  }

  async submitTurn(
    request: SubmitTurnRequest,
    onEvent: (event: TurnStreamEvent) => void,
  ): Promise<CommittedTurnResponse> {
    return this.executeTurn(request, false, onEvent);
  }

  async regenerateLastTurn(
    request: RegenerateTurnRequest,
    onEvent: (event: TurnStreamEvent) => void,
  ): Promise<CommittedTurnResponse> {
    const events = await this.db.listEvents(request.campaign_id);
    if (events.length === 0) {
      throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    }
    const state = replayCampaignEvents(events);
    if (state.difficulty === 'ironman') {
      throw {
        code: 'ironman_locked',
        message: 'Regenerate is permanently disabled in Ironman mode.',
      };
    }
    const active = activeTimeline(events);
    const lastNarrative = [...active]
      .reverse()
      .find((e) => e.payload.type === 'turn_narrative');
    if (!lastNarrative || lastNarrative.payload.type !== 'turn_narrative') {
      throw { code: 'nothing_to_regenerate', message: 'No previous player turn to regenerate.' };
    }
    const intent = lastNarrative.payload.player_intent;
    await this.rewindLastTurn(request.campaign_id);
    return this.executeTurn(
      {
        campaign_id: request.campaign_id,
        player_input: intent,
        active_character_id: request.active_character_id,
        continuity_chronicle_id: request.continuity_chronicle_id,
        dynamic_tone_cue: request.dynamic_tone_cue,
      },
      true,
      onEvent,
    );
  }

  private async executeTurn(
    request: SubmitTurnRequest,
    isRegenerate: boolean,
    onEvent: (event: TurnStreamEvent) => void,
  ): Promise<CommittedTurnResponse> {
    const [events, codex, summaries, settings, encounterPool] = await Promise.all([
      this.db.listEvents(request.campaign_id),
      this.db.listCodexEntries(request.campaign_id, null),
      this.db.listRollingSummaries(request.campaign_id),
      this.db.getSettings(),
      this.db.listCustomEntities(),
    ]);
    if (events.length === 0) {
      throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    }

    const campaign = replayCampaignEvents(events);
    if (campaign.permadeath_triggered) {
      throw {
        code: 'permadeath_locked',
        message: 'Ironman permadeath has ended this campaign. Generate a World Chronicle to preserve its legacy.',
      };
    }

    const nextTurnIndex = campaign.turn_index + 1;
    const continuityChronicle = request.continuity_chronicle_id
      ? await this.db.getWorldChronicle(request.continuity_chronicle_id)
      : null;

    const memory = buildTieredMemoryView(events, summaries, codex, settings.hot_window_turns);
    const messages = buildTurnMessages({
      campaign,
      memory,
      playerInput: request.player_input,
      activeCharacterId: request.active_character_id ?? null,
      continuityChronicle,
      encounterPool,
      lastEngineEvents: this.lastEngineEventsByCampaign.get(request.campaign_id) ?? [],
      dynamicToneCue: request.dynamic_tone_cue ?? null,
      graphicsModular: settings.graphics_modular,
    });

    const apiKey = await this.db.getApiKey(settings.profile_id);
    const streamKey = `turn:${request.campaign_id}`;
    const controller = new AbortController();
    this.activeControllers.set(streamKey, controller);

    const parser = new DelimitedStreamParser();
    let announcedJsonPhase = false;
    let totalTurnUsage = emptyUsage();

    onEvent({
      event: 'started',
      data: {
        campaign_id: request.campaign_id,
        turn_index: nextTurnIndex,
        is_regenerate: isRegenerate,
      },
    });

    try {
      const streamRes = await streamChatCompletion({
        settings,
        apiKey,
        messages,
        signal: controller.signal,
        onToken: (chunk) => {
          const delta = parser.pushChunk(chunk);
          if (delta) {
            onEvent({ event: 'narrativeDelta', data: { text: delta } });
          }
          if (parser.inJsonPhase() && !announcedJsonPhase) {
            announcedJsonPhase = true;
            onEvent({
              event: 'status',
              data: { phase: 'parsing_state', message: 'Parsing DM state payload...' },
            });
          }
        },
      });

      totalTurnUsage = mergeUsage(totalTurnUsage, streamRes.usage);
      const finished = parser.finish();
      if (finished.trailing_narrative) {
        onEvent({ event: 'narrativeDelta', data: { text: finished.trailing_narrative } });
      }

      const narrative =
        finished.full_narrative.trim() ||
        'The chamber holds its breath as your action echoes across the stone.';

      let statePayload: TurnStatePayload;
      let parseStatus: TurnParseStatus = { kind: 'parsed' };
      let repairAttempted = false;

      if (finished.raw_state_json) {
        try {
          statePayload = parseTurnStatePayload(finished.raw_state_json, campaign.current_scene);
        } catch (parseErr) {
          const initialError = parseErr instanceof Error ? parseErr.message : String(parseErr);
          const repaired = await this.attemptStateRepair({
            settings,
            apiKey,
            narrative,
            malformedJson: finished.raw_state_json,
            currentScene: campaign.current_scene,
            initialError,
            signal: controller.signal,
            onEvent,
          });
          statePayload = repaired.payload;
          parseStatus = repaired.parseStatus;
          repairAttempted = repaired.repairAttempted;
          totalTurnUsage = mergeUsage(totalTurnUsage, repaired.usage);
        }
      } else {
        const initialError = 'Model omitted ---STATE_JSON--- payload';
        const repaired = await this.attemptStateRepair({
          settings,
          apiKey,
          narrative,
          malformedJson: null,
          currentScene: campaign.current_scene,
          initialError,
          signal: controller.signal,
          onEvent,
        });
        statePayload = repaired.payload;
        parseStatus = repaired.parseStatus;
        repairAttempted = repaired.repairAttempted;
        totalTurnUsage = mergeUsage(totalTurnUsage, repaired.usage);
      }

      // Prefer explicit <scene_prompt> tag when emitted by the DM LLM.
      if (finished.extracted_scene_prompt) {
        statePayload = { ...statePayload, image_prompt: finished.extracted_scene_prompt };
      }

      // Allocate deterministic event IDs for adjudication
      let baseEventId = await this.db.nextEventId();
      let allocated = 0;
      const adj = adjudicateTurn({
        campaign,
        existingEvents: events,
        existingCodex: codex,
        turnIndex: nextTurnIndex,
        timestampEpochS: nowSec(),
        playerIntent: request.player_input.trim(),
        narrative,
        payload: statePayload,
        encounterPool,
        allocateEventId: () => baseEventId + allocated++,
      });
      if (allocated > 1) {
        await this.db.setKv('event_id_counter', baseEventId + allocated);
      }

      const ts = nowSec();
      for (const ev of adj.newEvents) {
        await this.db.appendEvent(ev, { turn: adj.finalState.turn_index, updatedAt: ts });
      }
      for (const entry of adj.updatedCodex) {
        await this.db.upsertCodexEntry(entry);
      }

      this.lastEngineEventsByCampaign.set(request.campaign_id, adj.summary.engine_events);

      onEvent({
        event: 'adjudicated',
        data: {
          engine_events: adj.summary.engine_events,
          rejected_tool_calls: adj.summary.rejected_tool_calls,
        },
      });

      const sessionUsage = this.addSessionUsage(request.campaign_id, totalTurnUsage);
      const response: CommittedTurnResponse = {
        campaign_state: adj.finalState,
        turn_index: nextTurnIndex,
        narrative,
        state_payload: statePayload,
        parse_status: parseStatus,
        repair_attempted: repairAttempted,
        adjudication: adj.summary,
        turn_usage: totalTurnUsage,
        session_usage: sessionUsage,
      };
      onEvent({ event: 'completed', data: response });
      return response;
    } catch (err) {
      const e =
        err && typeof err === 'object' && 'code' in err && 'message' in err
          ? (err as { code: string; message: string })
          : { code: 'llm_error', message: err instanceof Error ? err.message : String(err) };
      if (e.code === 'cancelled') {
        const finished = parser.finish();
        onEvent({
          event: 'cancelled',
          data: { partial_narrative: finished.full_narrative, usage: totalTurnUsage },
        });
      } else {
        onEvent({ event: 'error', data: e });
      }
      throw e;
    } finally {
      this.activeControllers.delete(streamKey);
    }
  }

  private async attemptStateRepair(params: {
    settings: AppSettings;
    apiKey: string | null;
    narrative: string;
    malformedJson: string | null;
    currentScene: CampaignState['current_scene'];
    initialError: string;
    signal: AbortSignal;
    onEvent: (event: TurnStreamEvent) => void;
  }): Promise<{
    payload: TurnStatePayload;
    parseStatus: TurnParseStatus;
    repairAttempted: boolean;
    usage: UsageStats;
  }> {
    if (!params.settings.enable_json_repair) {
      return {
        payload: fallbackTurnStatePayload(params.currentScene),
        parseStatus: {
          kind: 'raw_narrative_fallback',
          initial_error: params.initialError,
          repair_error: 'JSON repair disabled in Settings.',
        },
        repairAttempted: false,
        usage: emptyUsage(),
      };
    }

    params.onEvent({
      event: 'status',
      data: { phase: 'repairing_json', message: 'Repairing structured DM state JSON...' },
    });

    try {
      const repairMsgs = buildJsonRepairMessages(
        params.narrative,
        params.malformedJson,
        params.currentScene,
        params.settings.graphics_modular,
      );
      const res = await completeChatJson({
        settings: params.settings,
        apiKey: params.apiKey,
        messages: repairMsgs,
        temperature: 0.1,
        maxTokens: params.settings.repair_max_tokens,
        signal: params.signal,
      });
      const payload = parseTurnStatePayload(res.text, params.currentScene);
      return {
        payload,
        parseStatus: { kind: 'repaired', initial_error: params.initialError },
        repairAttempted: true,
        usage: res.usage,
      };
    } catch (repairErr) {
      if (
        repairErr &&
        typeof repairErr === 'object' &&
        'code' in repairErr &&
        (repairErr as { code: string }).code === 'cancelled'
      ) {
        throw repairErr;
      }
      return {
        payload: fallbackTurnStatePayload(params.currentScene),
        parseStatus: {
          kind: 'raw_narrative_fallback',
          initial_error: params.initialError,
          repair_error:
            repairErr && typeof repairErr === 'object' && 'message' in repairErr
              ? String((repairErr as { message: unknown }).message)
              : String(repairErr),
        },
        repairAttempted: true,
        usage: emptyUsage(),
      };
    }
  }

  async cancelGeneration(streamKey: string): Promise<boolean> {
    const controller = this.activeControllers.get(streamKey);
    if (!controller) return false;
    controller.abort();
    this.activeControllers.delete(streamKey);
    return true;
  }

  async rewindLastTurn(campaignId: string): Promise<RewindResponse> {
    const events = await this.db.listEvents(campaignId);
    if (events.length === 0) {
      throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    }
    const state = replayCampaignEvents(events);
    if (state.difficulty === 'ironman') {
      throw { code: 'ironman_locked', message: 'Rewind is permanently disabled in Ironman mode.' };
    }
    if (state.turn_index === 0) {
      throw { code: 'nothing_to_rewind', message: 'No turns to rewind.' };
    }

    const active = activeTimeline(events);
    const currentTurn = state.turn_index;
    const prevEvents = active.filter((e) => e.turn_index < currentTurn);
    const lastPrev = prevEvents[prevEvents.length - 1];
    const restoredSeq = lastPrev?.seq ?? 1;
    const restoredTurn = lastPrev?.turn_index ?? 0;
    const nextSeq = (events[events.length - 1]?.seq ?? 0) + 1;
    const ts = nowSec();
    const evId = await this.db.nextEventId();

    const rewoundEvent: GameEvent = {
      id: evId,
      campaign_id: campaignId,
      seq: nextSeq,
      turn_index: restoredTurn,
      timestamp_epoch_s: ts,
      event_type: 'turn_rewound',
      payload: {
        type: 'turn_rewound',
        reverted_turn_index: currentTurn,
        restored_to_seq: restoredSeq,
        restored_turn_index: restoredTurn,
      },
      narrative_text: null,
    };

    await this.db.appendEvent(rewoundEvent, { turn: restoredTurn, updatedAt: ts });
    const updatedState = replayCampaignEvents([...events, rewoundEvent]);
    return { campaign_state: updatedState, reverted_to_turn: restoredTurn };
  }

  async takeRest(request: TakeRestRequest): Promise<TakeRestResponse> {
    const events = await this.db.listEvents(request.campaign_id);
    if (events.length === 0) {
      throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    }
    const state = replayCampaignEvents(events);
    if (state.mode.mode === 'combat') {
      throw { code: 'invalid_input', message: 'Cannot take a rest while combat is active.' };
    }

    const targets = request.character_id
      ? state.party.filter((p) => p.id === request.character_id)
      : state.party;
    if (targets.length === 0) {
      throw { code: 'invalid_input', message: 'Target character not found.' };
    }

    const roller = new SeededDiceRoller(
      (state.rng_seed + state.last_active_seq * 7919 + Date.now()) >>> 0,
    );
    const reports: TakeRestResponse['reports'] = [];
    let nextSeq = (events[events.length - 1]?.seq ?? 0) + 1;
    const ts = nowSec();
    const appended: GameEvent[] = [];

    for (const pc of targets) {
      const report =
        request.kind.kind === 'long_rest'
          ? computeLongRest(pc)
          : computeShortRest(pc, request.kind.hit_dice_to_spend, state.difficulty, roller);
      const evId = await this.db.nextEventId();
      const ev: GameEvent = {
        id: evId,
        campaign_id: request.campaign_id,
        seq: nextSeq++,
        turn_index: state.turn_index,
        timestamp_epoch_s: ts,
        event_type: 'rest_taken',
        payload: {
          type: 'rest_taken',
          character_id: pc.id,
          kind: report.kind,
          hp_restored: report.hp_restored,
          hit_dice_spent: report.hit_dice_spent,
          hit_dice_recovered: report.hit_dice_recovered,
          spell_slots_restored: report.spell_slots_restored,
          conditions_cleared: report.conditions_cleared,
        },
        narrative_text: null,
      };
      await this.db.appendEvent(ev, { turn: state.turn_index, updatedAt: ts });
      appended.push(ev);
      reports.push([pc.id, report]);
    }

    const finalState = replayCampaignEvents([...events, ...appended]);
    return { campaign_state: finalState, reports };
  }

  async levelUpCharacter(request: LevelUpRequest): Promise<LevelUpResponse> {
    const events = await this.db.listEvents(request.campaign_id);
    if (events.length === 0) {
      throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    }
    const state = replayCampaignEvents(events);
    const pc = state.party.find((p) => p.id === request.character_id);
    if (!pc) {
      throw { code: 'invalid_input', message: `Character '${request.character_id}' not found.` };
    }

    const roller = new SeededDiceRoller((state.rng_seed + pc.level * 1337 + Date.now()) >>> 0);
    const report = computeLevelUp(pc, request.spec, roller);
    const nextSeq = (events[events.length - 1]?.seq ?? 0) + 1;
    const ts = nowSec();
    const evId = await this.db.nextEventId();

    const ev: GameEvent = {
      id: evId,
      campaign_id: request.campaign_id,
      seq: nextSeq,
      turn_index: state.turn_index,
      timestamp_epoch_s: ts,
      event_type: 'character_leveled_up',
      payload: {
        type: 'character_leveled_up',
        character_id: pc.id,
        new_level: report.new_level,
        hp_gained: report.hp_gained,
        subclass: report.subclass_selected,
        asi: report.asi_applied,
      },
      narrative_text: null,
    };

    await this.db.appendEvent(ev, { turn: state.turn_index, updatedAt: ts });
    const finalState = replayCampaignEvents([...events, ev]);
    return { campaign_state: finalState, report };
  }

  async rollDice(request: ManualDiceRollRequest): Promise<RollOutcome> {
    const expr = parseDiceExpr(request.expr);
    const roller = new SeededDiceRoller(
      request.seed ?? Math.floor(Math.random() * 0xffffffff),
    );
    const outcome = roller.rollExpr(expr, request.mode ?? 'normal');

    if (request.campaign_id) {
      const events = await this.db.listEvents(request.campaign_id);
      if (events.length > 0) {
        const state = replayCampaignEvents(events);
        const nextSeq = (events[events.length - 1]?.seq ?? 0) + 1;
        const ts = nowSec();
        const evId = await this.db.nextEventId();
        await this.db.appendEvent(
          {
            id: evId,
            campaign_id: request.campaign_id,
            seq: nextSeq,
            turn_index: state.turn_index,
            timestamp_epoch_s: ts,
            event_type: 'dice_rolled',
            payload: {
              type: 'dice_rolled',
              actor_id: request.actor_id || state.party[0]?.id || 'player',
              label: request.label?.trim() || `Manual roll (${request.expr})`,
              outcome,
            },
            narrative_text: null,
          },
          { turn: state.turn_index, updatedAt: ts },
        );
      }
    }
    return outcome;
  }

  async advanceCombatTurn(campaignId: string): Promise<CampaignState> {
    const events = await this.db.listEvents(campaignId);
    if (events.length === 0) throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    const state = replayCampaignEvents(events);
    if (state.mode.mode !== 'combat') throw { code: 'invalid_input', message: 'Not in combat.' };

    const nextSeq = (events[events.length - 1]?.seq ?? 0) + 1;
    const ts = nowSec();
    const evId = await this.db.nextEventId();
    const ev: GameEvent = {
      id: evId,
      campaign_id: campaignId,
      seq: nextSeq,
      turn_index: state.turn_index,
      timestamp_epoch_s: ts,
      event_type: 'combat_turn_advanced',
      payload: { type: 'combat_turn_advanced' },
      narrative_text: null,
    };
    await this.db.appendEvent(ev, { turn: state.turn_index, updatedAt: ts });
    return replayCampaignEvents([...events, ev]);
  }

  async endCombat(campaignId: string): Promise<CampaignState> {
    const events = await this.db.listEvents(campaignId);
    if (events.length === 0) throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    const state = replayCampaignEvents(events);
    if (state.mode.mode !== 'combat') throw { code: 'invalid_input', message: 'Not in combat.' };

    const nextSeq = (events[events.length - 1]?.seq ?? 0) + 1;
    const ts = nowSec();
    const evId = await this.db.nextEventId();
    const ev: GameEvent = {
      id: evId,
      campaign_id: campaignId,
      seq: nextSeq,
      turn_index: state.turn_index,
      timestamp_epoch_s: ts,
      event_type: 'combat_ended',
      payload: { type: 'combat_ended' },
      narrative_text: null,
    };
    await this.db.appendEvent(ev, { turn: state.turn_index, updatedAt: ts });
    return replayCampaignEvents([...events, ev]);
  }

  // ---------------- Codex & Bestiary Forge ----------------

  async listCodex(campaignId: string, category?: CodexCategory | null): Promise<CodexEntry[]> {
    return this.db.listCodexEntries(campaignId, category ?? null);
  }

  async upsertCodexEntry(entry: CodexEntry): Promise<CodexEntry> {
    return this.db.upsertCodexEntry(entry);
  }

  async listCustomEntities(filter?: EncounterPoolFilter | null): Promise<CustomEntity[]> {
    const all = await this.db.listCustomEntities();
    if (!filter) return all;
    return all.filter((e) => {
      if (filter.enabled_only && !e.enabled_for_encounters) return false;
      if (filter.kind && e.kind !== filter.kind) return false;
      if (filter.biome && !e.biomes.includes(filter.biome)) return false;
      if (filter.max_cr && compareCr(e.cr, filter.max_cr) > 0) return false;
      return true;
    });
  }

  async upsertCustomEntity(entity: CustomEntity): Promise<CustomEntity> {
    const clamped = clampEntityStats(entity.cr, entity);
    const normalized: CustomEntity = {
      ...entity,
      ac: clamped.ac,
      max_hp: clamped.max_hp,
      attack_bonus: clamped.attack_bonus,
      dpr: clamped.dpr,
      save_dc: clamped.save_dc,
    };
    return this.db.upsertCustomEntity(normalized);
  }

  async setCustomEntityEnabled(entityId: string, enabled: boolean): Promise<boolean> {
    return this.db.setCustomEntityEnabled(entityId, enabled);
  }

  async generateCustomEntity(request: GenerateEntityIpcRequest): Promise<GeneratedEntityResult> {
    if (!request.concept.trim()) {
      throw { code: 'invalid_input', message: 'Entity concept cannot be empty.' };
    }
    const settings = await this.db.getSettings();
    const apiKey = await this.db.getApiKey(settings.profile_id);
    const encounterEval =
      request.party_levels && request.party_levels.length > 0 && request.difficulty
        ? evaluateEncounterBudget(request.party_levels, request.difficulty, [request.target_cr])
        : null;

    const controller = new AbortController();
    this.activeControllers.set('entity_gen', controller);
    try {
      const res = await completeChatJson({
        settings,
        apiKey,
        messages: buildEntityGenerationMessages(request),
        temperature: 0.75,
        maxTokens: 750,
        signal: controller.signal,
      });
      const draft = JSON.parse(res.text) as Record<string, unknown>;
      const clamped = clampEntityStats(request.target_cr, {
        ac: Number(draft.ac) || 13,
        max_hp: Number(draft.max_hp) || 24,
        attack_bonus: Number(draft.attack_bonus) || 3,
        dpr: Number(draft.dpr) || 6,
        save_dc: Number(draft.save_dc) || 12,
      });

      const entity: CustomEntity = {
        id: request.id?.trim() || uid('ent'),
        name:
          typeof draft.name === 'string' && draft.name.trim()
            ? draft.name.trim()
            : request.concept.trim().slice(0, 42),
        kind: request.kind,
        cr: request.target_cr,
        ac: clamped.ac,
        max_hp: clamped.max_hp,
        attack_bonus: clamped.attack_bonus,
        dpr: clamped.dpr,
        save_dc: clamped.save_dc,
        traits: Array.isArray(draft.traits)
          ? draft.traits.filter((t): t is string => typeof t === 'string' && t.trim().length > 0).slice(0, 6)
          : ['Keen Senses'],
        lore:
          typeof draft.lore === 'string' && draft.lore.trim()
            ? draft.lore.trim()
            : `Forged from the concept "${request.concept.trim()}".`,
        biomes: resolveValidBiomes(draft.biomes, request.preferred_biomes),
        tags: Array.isArray(draft.tags)
          ? draft.tags.filter((t): t is string => typeof t === 'string' && t.trim().length > 0).slice(0, 8)
          : [request.kind],
        visual_hint:
          typeof draft.visual_hint === 'string' && draft.visual_hint.trim()
            ? draft.visual_hint.trim()
            : null,
        enabled_for_encounters: request.enabled_for_encounters,
        source_campaign_id: request.campaign_id ?? null,
        created_at: nowSec(),
      };

      if (request.persist) {
        await this.db.upsertCustomEntity(entity);
      }

      return {
        entity,
        clamp_report: clamped,
        encounter_evaluation: encounterEval,
        repair_attempted: false,
        usage: res.usage,
      };
    } finally {
      this.activeControllers.delete('entity_gen');
    }
  }

  // ---------------- Chronicle & Character Legacy ----------------

  async generateWorldChronicle(
    request: GenerateChronicleIpcRequest,
    onEvent: (event: ChronicleStreamEvent) => void,
  ): Promise<GeneratedChronicleResult> {
    const [events, settings] = await Promise.all([
      this.db.listEvents(request.campaign_id),
      this.db.getSettings(),
    ]);
    if (events.length === 0) {
      throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    }
    const campaign = replayCampaignEvents(events);
    const apiKey = await this.db.getApiKey(settings.profile_id);
    const streamKey = `chronicle:${request.campaign_id}`;
    const controller = new AbortController();
    this.activeControllers.set(streamKey, controller);

    const chunkBudget = request.config?.chunk_token_budget ?? 1800;
    const seedMaxTokens = request.config?.continuity_seed_max_tokens ?? 300;
    let totalUsage = emptyUsage();

    try {
      onEvent({
        event: 'progress',
        data: {
          stage: { stage: 'chunking' },
          fraction: 0.08,
          message: 'Partitioning active campaign timeline into chronicle chunks...',
        },
      });

      const chunks = chunkEventsForChronicle(events, chunkBudget);
      const mappedChunks: ChronicleChunkBeats[] = [];

      for (let i = 0; i < chunks.length; i++) {
        const ch = chunks[i];
        const frac = 0.12 + (0.58 * (i + 1)) / Math.max(1, chunks.length);
        onEvent({
          event: 'progress',
          data: {
            stage: {
              stage: 'mapping_chunk',
              chunk_index: i,
              total_chunks: chunks.length,
              from_turn: ch.from_turn,
              to_turn: ch.to_turn,
            },
            fraction: frac,
            message: `Extracting beats from chunk ${i + 1}/${chunks.length} (turns ${ch.from_turn}–${ch.to_turn})...`,
          },
        });

        const mapRes = await completeChatJson({
          settings,
          apiKey,
          messages: buildChronicleMapMessages(campaign.title, ch.text, ch.from_turn, ch.to_turn),
          temperature: request.config?.map_temperature ?? 0.3,
          maxTokens: request.config?.map_max_tokens ?? 600,
          signal: controller.signal,
        });
        totalUsage = mergeUsage(totalUsage, mapRes.usage);
        const raw = JSON.parse(mapRes.text) as Partial<ChronicleChunkBeats>;
        mappedChunks.push({
          chunk_index: i,
          from_turn: ch.from_turn,
          to_turn: ch.to_turn,
          key_events: toStringArray(raw.key_events),
          npc_fates: toStringArray(raw.npc_fates),
          world_changes: toStringArray(raw.world_changes),
          unresolved_hooks: toStringArray(raw.unresolved_hooks),
          notable_hero_fates: toStringArray(raw.notable_hero_fates),
        });
      }

      const totalBeats = mappedChunks.reduce(
        (sum, b) =>
          sum +
          b.key_events.length +
          b.npc_fates.length +
          b.world_changes.length +
          b.unresolved_hooks.length +
          b.notable_hero_fates.length,
        0,
      );

      onEvent({
        event: 'progress',
        data: {
          stage: { stage: 'reducing', total_beats: totalBeats },
          fraction: 0.82,
          message: 'Synthesizing campaign epilogue and ~300-token Continuity Seed...',
        },
      });

      const reduceRes = await completeChatJson({
        settings,
        apiKey,
        messages: buildChronicleReduceMessages(campaign, mappedChunks),
        temperature: request.config?.reduce_temperature ?? 0.7,
        maxTokens: request.config?.reduce_max_tokens ?? 1200,
        signal: controller.signal,
      });
      totalUsage = mergeUsage(totalUsage, reduceRes.usage);
      const reduced = JSON.parse(reduceRes.text) as {
        epilogue_markdown?: string;
        continuity_seed?: Partial<ContinuitySeed>;
      };

      let seed: ContinuitySeed = {
        era_summary:
          typeof reduced.continuity_seed?.era_summary === 'string'
            ? reduced.continuity_seed.era_summary.trim()
            : `After the chronicle of ${campaign.title}, the frontier stands forever altered.`,
        major_factions: toStringArray(reduced.continuity_seed?.major_factions),
        world_changes: toStringArray(reduced.continuity_seed?.world_changes),
        notable_npcs: toStringArray(reduced.continuity_seed?.notable_npcs),
        unresolved_hooks: toStringArray(reduced.continuity_seed?.unresolved_hooks),
        fallen_or_retired_heroes: toStringArray(reduced.continuity_seed?.fallen_or_retired_heroes),
      };

      let seedWasTrimmed = false;
      while (estimateTokens(JSON.stringify(seed)) > seedMaxTokens) {
        seedWasTrimmed = true;
        const trimmed = trimSeedOnce(seed);
        if (!trimmed) break;
      }

      const chronicle: WorldChronicle = {
        id: request.chronicle_id?.trim() || uid('chron'),
        campaign_id: campaign.campaign_id,
        campaign_title: campaign.title,
        difficulty: campaign.difficulty,
        total_turns: campaign.turn_index,
        epilogue_markdown:
          typeof reduced.epilogue_markdown === 'string' && reduced.epilogue_markdown.trim()
            ? reduced.epilogue_markdown.trim()
            : `# Chronicle of ${campaign.title}\n\n${seed.era_summary}`,
        continuity_seed_json: seed,
        created_at: nowSec(),
      };

      if (request.persist) {
        await this.db.putWorldChronicle(chronicle);
      }

      const result: GeneratedChronicleResult = {
        chronicle,
        continuity_seed: seed,
        continuity_seed_tokens: estimateTokens(JSON.stringify(seed)),
        seed_was_trimmed: seedWasTrimmed,
        mapped_chunks: mappedChunks,
        usage: totalUsage,
      };

      onEvent({
        event: 'progress',
        data: { stage: { stage: 'completed' }, fraction: 1, message: 'Chronicle completed.' },
      });
      onEvent({ event: 'completed', data: result });
      return result;
    } catch (err) {
      const e =
        err && typeof err === 'object' && 'code' in err && 'message' in err
          ? (err as { code: string; message: string })
          : { code: 'chronicle_error', message: err instanceof Error ? err.message : String(err) };
      if (e.code === 'cancelled') {
        onEvent({ event: 'cancelled', data: { usage: totalUsage } });
      } else {
        onEvent({ event: 'error', data: e });
      }
      throw e;
    } finally {
      this.activeControllers.delete(streamKey);
    }
  }

  async listWorldChronicles(campaignId?: string | null): Promise<WorldChronicle[]> {
    return this.db.listWorldChronicles(campaignId ?? null);
  }

  async saveCharacterLegacy(request: SaveLegacyRequest): Promise<CharacterLegacy> {
    const events = await this.db.listEvents(request.campaign_id);
    if (events.length === 0) {
      throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    }
    const state = replayCampaignEvents(events);
    const pc = state.party.find((p) => p.id === request.character_id);
    if (!pc) {
      throw { code: 'invalid_input', message: 'Character not found.' };
    }
    const legacy: CharacterLegacy = {
      id: request.id?.trim() || uid('leg'),
      source_campaign_id: request.campaign_id,
      character_name: pc.name,
      species: pc.species,
      class: pc.class,
      subclass: pc.subclass,
      final_level: pc.level,
      outcome: request.outcome,
      deeds_summary: request.deeds_summary.trim(),
      signature_items: structuredClone(request.signature_items),
      sheet_snapshot: structuredClone(pc),
      created_at: nowSec(),
    };
    await this.db.putCharacterLegacy(legacy);
    return legacy;
  }

  async listCharacterLegacies(campaignId?: string | null): Promise<CharacterLegacy[]> {
    return this.db.listCharacterLegacies(campaignId ?? null);
  }

  // ---------------- Cross-Platform Bundle Export / Import ----------------

  async exportCampaignBundle(request: ExportBundleRequest): Promise<ExportBundleResponse> {
    const [campaign, events, rollingSummaries, codexEntries, allEntities, chronicles, legacies] =
      await Promise.all([
        this.db.getCampaignRecord(request.campaign_id),
        this.db.listEvents(request.campaign_id),
        this.db.listRollingSummaries(request.campaign_id),
        this.db.listCodexEntries(request.campaign_id, null),
        this.db.listCustomEntities(),
        this.db.listWorldChronicles(request.campaign_id),
        this.db.listCharacterLegacies(request.campaign_id),
      ]);

    if (!campaign || events.length === 0) {
      throw { code: 'campaign_not_found', message: `Campaign '${request.campaign_id}' not found.` };
    }

    const bundle: CampaignBundleData = {
      schema_version: CAMPAIGN_BUNDLE_SCHEMA_VERSION,
      exported_at_epoch_s: nowSec(),
      campaign,
      events,
      rolling_summaries: rollingSummaries,
      codex_entries: codexEntries,
      custom_entities: allEntities.filter((e) => e.source_campaign_id === request.campaign_id),
      world_chronicles: chronicles,
      character_legacies: legacies,
    };

    return {
      campaign_id: request.campaign_id,
      bundle_json: JSON.stringify(bundle, null, 2),
      written_path: null,
    };
  }

  async importCampaignBundle(request: ImportBundleRequest): Promise<ImportBundleResponse> {
    if (!request.bundle_json?.trim()) {
      throw { code: 'invalid_input', message: 'Upload or paste a .fable.json bundle to import.' };
    }
    const existingList = await this.db.listCampaignRecords();
    const existingIds = new Set(existingList.map((c) => c.id));

    const { bundle, targetCampaignId, state } = validateAndPrepareBundleImport(
      request.bundle_json,
      request.strategy,
      (id) => existingIds.has(id),
    );
    await this.db.importBundleAtomic(bundle);
    return { imported_campaign_id: targetCampaignId, campaign_state: state };
  }

  // ---------------- Native-Only Features (Gracefully Gated on Web/iOS PWA) ----------------

  async getHardwareProfileAndModels(
    _overrideRamGb?: number | null,
  ): Promise<HardwareRecommendationReport> {
    return nativeOnlyError('On-device GGUF model profiling & downloads');
  }

  async getLocalRuntimeDiagnostics(): Promise<LocalRuntimeDiagnostics> {
    return nativeOnlyError('On-device NPU/GPU runtime diagnostics');
  }

  async downloadMobileModel(
    _modelId: string,
    _onEvent: (event: ModelDownloadEvent) => void,
  ): Promise<DownloadedModelInfo> {
    return nativeOnlyError('On-device GGUF model downloads');
  }

  async cancelModelDownload(_modelId: string): Promise<boolean> {
    return false;
  }

  async deleteMobileModel(_modelId: string): Promise<boolean> {
    return false;
  }

  async activateLocalModel(
    _modelId: string,
    _providerKind?: LlmProviderKind | null,
  ): Promise<PublicSettingsView> {
    return nativeOnlyError('On-device GGUF inference');
  }

  async getLocalImageModelsStatus(_overrideRamGb?: number | null): Promise<LocalImageModelsReport> {
    return nativeOnlyError('On-device Stable Diffusion');
  }

  async downloadLocalImageModel(
    _modelId: string,
    _onEvent: (event: ModelDownloadEvent) => void,
  ): Promise<DownloadedModelInfo> {
    return nativeOnlyError('On-device Stable Diffusion downloads');
  }

  async cancelLocalImageModelDownload(_modelId: string): Promise<boolean> {
    return false;
  }

  async deleteLocalImageModel(_modelId: string): Promise<boolean> {
    return false;
  }

  async activateLocalImageModel(_modelId: string): Promise<PublicSettingsView> {
    return nativeOnlyError('On-device Stable Diffusion');
  }

  async probeArtBackends(): Promise<ArtBackendStatus> {
    return {
      qnn_htp_ready: false,
      detected_soc: 'Browser / PWA',
      is_flagship_soc: false,
      installed_qnn_packs: [],
      sd_cpp_ready: false,
      bg_remover_ready: false,
      active_backend: null,
      auto_scene_allowed: false,
      notes: 'On-device QNN HTP & stable-diffusion.cpp runtimes require the native Android or Desktop app.',
    };
  }

  async generateArt(_req: ArtRequest): Promise<ArtResult> {
    return nativeOnlyError('On-device art generation');
  }

  async cancelArtJob(): Promise<void> {
    // no-op on PWA
  }

  async persistNpcPortrait(_sourcePath: string, _npcId: string): Promise<string> {
    return nativeOnlyError('On-device portrait persistence');
  }

  private offlineMultiplayerSnapshot(): MultiplayerStatusSnapshot {
    return {
      role: 'offline',
      local_peer_id: 'PWA-OFFLINE',
      local_public_key_hex: '',
      display_name: 'Adventurer',
      campaign_id: null,
      campaign_title: null,
      room_code: null,
      offline_offer_token: null,
      host_peer_id: null,
      host_listen_addr: null,
      assigned_character_id: null,
      turn_input_mode: 'exploration_gather',
      active_combatant_id: null,
      current_turn_index: 0,
      last_synced_seq: 0,
      max_party_size: 4,
      roster: [],
      pending_intents: [],
      party_chat: [],
      nat_report: null,
      relay_url: 'https://ffrelay.rustedkeyboard.com/',
      connected_nostr_relays: [],
      lan_advertising: false,
    };
  }

  async subscribeMultiplayerEvents(
    _onEvent: (event: MultiplayerEvent) => void,
  ): Promise<MultiplayerStatusSnapshot> {
    return this.offlineMultiplayerSnapshot();
  }

  async getMultiplayerStatus(): Promise<MultiplayerStatusSnapshot> {
    return this.offlineMultiplayerSnapshot();
  }

  async getGuestCampaignSnapshot(): Promise<GuestCampaignSnapshot | null> {
    return null;
  }

  async runNatDiagnostics(): Promise<NatDiagnosticReport> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async discoverLanHosts(_scanMs?: number | null): Promise<LanDiscoveredHost[]> {
    return [];
  }

  async hostCampaign(_request: HostCampaignRequest): Promise<MultiplayerStatusSnapshot> {
    return nativeOnlyError('P2P QUIC multiplayer hosting');
  }

  async joinCampaignByRoomCode(_request: JoinRoomCodeRequest): Promise<MultiplayerStatusSnapshot> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async createOfflineJoinAnswer(
    _request: OfflineJoinInitRequest,
  ): Promise<OfflineJoinPendingResponse> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async acceptOfflineGuestAnswer(_answerToken: string): Promise<OfflineGuestAuthorized> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async completeOfflineJoin(
    _request: CompleteOfflineJoinRequest,
  ): Promise<MultiplayerStatusSnapshot> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async joinCampaignDirect(_request: DirectJoinRequest): Promise<MultiplayerStatusSnapshot> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async reconnectMultiplayerSession(): Promise<MultiplayerStatusSnapshot> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async leaveMultiplayerSession(_reason?: string | null): Promise<MultiplayerStatusSnapshot> {
    return this.offlineMultiplayerSnapshot();
  }

  async submitPartyIntent(_request: SubmitPartyIntentRequest): Promise<MultiplayerStatusSnapshot> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async setPartyReady(_ready: boolean): Promise<MultiplayerStatusSnapshot> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async triggerPartyTurn(
    _request: TriggerPartyTurnRequest,
    _onEvent: (event: TurnStreamEvent) => void,
  ): Promise<CommittedTurnResponse> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async hostOverrideCombatTurn(
    _request: HostOverrideCombatRequest,
    _onEvent: (event: TurnStreamEvent) => void,
  ): Promise<HostOverrideCombatResponse> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async sendPartyChat(_request: SendPartyChatRequest): Promise<PartyChatMessage> {
    return nativeOnlyError('P2P QUIC multiplayer');
  }

  async guestRequestManualRoll(_request: GuestManualRollRequest): Promise<boolean> {
    return false;
  }

  async guestRequestRest(_request: GuestRestRequest): Promise<boolean> {
    return false;
  }

  async guestRequestLevelUp(_request: GuestLevelUpRequest): Promise<boolean> {
    return false;
  }

  async kickPartyPeer(
    _peerId: string,
    _reason?: string | null,
  ): Promise<MultiplayerStatusSnapshot> {
    return this.offlineMultiplayerSnapshot();
  }
}

function toStringArray(v: unknown): string[] {
  if (!Array.isArray(v)) return [];
  return v.filter((x): x is string => typeof x === 'string' && x.trim().length > 0).map((x) => x.trim());
}

function trimSeedOnce(seed: ContinuitySeed): boolean {
  const lists: Array<keyof Omit<ContinuitySeed, 'era_summary'>> = [
    'unresolved_hooks',
    'notable_npcs',
    'major_factions',
    'world_changes',
    'fallen_or_retired_heroes',
  ];
  let longestKey: keyof Omit<ContinuitySeed, 'era_summary'> | null = null;
  let maxLen = 0;
  for (const key of lists) {
    if (seed[key].length > maxLen) {
      maxLen = seed[key].length;
      longestKey = key;
    }
  }
  if (longestKey && maxLen > 1) {
    seed[longestKey].pop();
    return true;
  }
  if (seed.era_summary.length > 120) {
    seed.era_summary = `${seed.era_summary.slice(0, seed.era_summary.length - 40).trimEnd()}...`;
    return true;
  }
  return false;
}

export const webBackend = new WebPwaBackend();
