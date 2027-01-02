import { Channel, convertFileSrc, invoke } from '@tauri-apps/api/core';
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
  CharacterLegacy,
  ChronicleStreamEvent,
  CodexCategory,
  CodexEntry,
  CommittedTurnResponse,
  CompleteOfflineJoinRequest,
  CreateCampaignRequest,
  CustomEntity,
  DirectJoinRequest,
  DmPersona,
  DownloadedModelInfo,
  EncounterPoolFilter,
  ExportBundleRequest,
  ExportBundleResponse,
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
  TurnStreamEvent,
  WorldChronicle,
} from '../types/ipc';
import { isTauriRuntime } from './pwa/platform';
import { webBackend } from './pwa/webBackend';

export { isTauriRuntime } from './pwa/platform';

/** Converts a local `$APPCACHE` / `$APPDATA` image file path into a safe WebView URL. */
export function resolveArtFileUrl(filePath: string): string {
  if (!filePath) return '';
  if (
    filePath.startsWith('data:') ||
    filePath.startsWith('http://') ||
    filePath.startsWith('https://') ||
    filePath.startsWith('asset://') ||
    filePath.startsWith('blob:')
  ) {
    return filePath;
  }
  return isTauriRuntime() ? convertFileSrc(filePath) : filePath;
}

// ============================================================================
// Public Typed API Surface (1:1 with src-tauri/src/commands.rs)
// Dispatches to Tauri v2 IPC inside native builds, or the persistent IndexedDB
// + TypeScript 5e SRD / BYOK SSE engine in Standalone iOS/Web PWA mode.
// ============================================================================

export const api = {
  async getAppSettings(): Promise<PublicSettingsView> {
    if (isTauriRuntime()) return invoke<PublicSettingsView>('get_app_settings');
    return webBackend.getAppSettings();
  },

  async updateAppSettings(settings: AppSettings): Promise<PublicSettingsView> {
    if (isTauriRuntime()) return invoke<PublicSettingsView>('update_app_settings', { settings });
    return webBackend.updateAppSettings(settings);
  },

  async setProviderApiKey(profileId: string, apiKey: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('set_provider_api_key', { profileId, apiKey });
    return webBackend.setProviderApiKey(profileId, apiKey);
  },

  async deleteProviderApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('delete_provider_api_key', { profileId });
    return webBackend.deleteProviderApiKey(profileId);
  },

  async hasProviderApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('has_provider_api_key', { profileId });
    return webBackend.hasProviderApiKey(profileId);
  },

  async setImageApiKey(profileId: string, apiKey: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('set_image_api_key', { profileId, apiKey });
    return webBackend.setImageApiKey(profileId, apiKey);
  },

  async deleteImageApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('delete_image_api_key', { profileId });
    return webBackend.deleteImageApiKey(profileId);
  },

  async hasImageApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('has_image_api_key', { profileId });
    return webBackend.hasImageApiKey(profileId);
  },

  async getCachedSceneArt(request: SceneArtRequest): Promise<SceneArtResponse | null> {
    if (isTauriRuntime()) return invoke<SceneArtResponse | null>('get_cached_scene_art', { request });
    return webBackend.getCachedSceneArt(request);
  },

  async generateSceneArt(request: SceneArtRequest): Promise<SceneArtResponse> {
    if (isTauriRuntime()) return invoke<SceneArtResponse>('generate_scene_art', { request });
    return webBackend.generateSceneArt(request);
  },

  async getSceneArtCacheStats(): Promise<SceneArtCacheStats> {
    if (isTauriRuntime()) return invoke<SceneArtCacheStats>('get_scene_art_cache_stats');
    return webBackend.getSceneArtCacheStats();
  },

  async clearSceneArtCache(): Promise<number> {
    if (isTauriRuntime()) return invoke<number>('clear_scene_art_cache');
    return webBackend.clearSceneArtCache();
  },

  async listDmPersonas(): Promise<DmPersona[]> {
    if (isTauriRuntime()) return invoke<DmPersona[]>('list_dm_personas');
    return webBackend.listDmPersonas();
  },

  async rollAbilityScores(seed?: number): Promise<RolledAbilitySet> {
    if (isTauriRuntime()) return invoke<RolledAbilitySet>('roll_ability_scores', { seed: seed ?? null });
    return webBackend.rollAbilityScores(seed);
  },

  async suggestCharacterFlavor(request: CharacterFlavorRequest): Promise<CharacterFlavorResult> {
    if (isTauriRuntime()) return invoke<CharacterFlavorResult>('suggest_character_flavor_cmd', { request });
    return webBackend.suggestCharacterFlavor(request);
  },

  async createCampaign(request: CreateCampaignRequest): Promise<CampaignState> {
    if (isTauriRuntime()) return invoke<CampaignState>('create_campaign', { request });
    return webBackend.createCampaign(request);
  },

  async listCampaigns(): Promise<CampaignRecord[]> {
    if (isTauriRuntime()) return invoke<CampaignRecord[]>('list_campaigns');
    return webBackend.listCampaigns();
  },

  async loadCampaign(campaignId: string): Promise<CampaignSnapshotResponse> {
    if (isTauriRuntime()) return invoke<CampaignSnapshotResponse>('load_campaign', { campaignId });
    return webBackend.loadCampaign(campaignId);
  },

  async submitTurn(
    request: SubmitTurnRequest,
    onEvent: (event: TurnStreamEvent) => void,
  ): Promise<CommittedTurnResponse> {
    if (isTauriRuntime()) {
      const channel = new Channel<TurnStreamEvent>();
      channel.onmessage = onEvent;
      return invoke<CommittedTurnResponse>('submit_turn', { request, onEvent: channel });
    }
    return webBackend.submitTurn(request, onEvent);
  },

  async cancelGeneration(streamKey: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('cancel_generation', { streamKey });
    return webBackend.cancelGeneration(streamKey);
  },

  async rewindLastTurn(campaignId: string): Promise<RewindResponse> {
    if (isTauriRuntime()) return invoke<RewindResponse>('rewind_last_turn', { campaignId });
    return webBackend.rewindLastTurn(campaignId);
  },

  async regenerateLastTurn(
    request: RegenerateTurnRequest,
    onEvent: (event: TurnStreamEvent) => void,
  ): Promise<CommittedTurnResponse> {
    if (isTauriRuntime()) {
      const channel = new Channel<TurnStreamEvent>();
      channel.onmessage = onEvent;
      return invoke<CommittedTurnResponse>('regenerate_last_turn', { request, onEvent: channel });
    }
    return webBackend.regenerateLastTurn(request, onEvent);
  },

  async takeRest(request: TakeRestRequest): Promise<TakeRestResponse> {
    if (isTauriRuntime()) return invoke<TakeRestResponse>('take_rest', { request });
    return webBackend.takeRest(request);
  },

  async levelUpCharacter(request: LevelUpRequest): Promise<LevelUpResponse> {
    if (isTauriRuntime()) return invoke<LevelUpResponse>('level_up_character', { request });
    return webBackend.levelUpCharacter(request);
  },

  async rollDice(request: ManualDiceRollRequest): Promise<RollOutcome> {
    if (isTauriRuntime()) return invoke<RollOutcome>('roll_dice', { request });
    return webBackend.rollDice(request);
  },

  async advanceCombatTurn(campaignId: string): Promise<CampaignState> {
    if (isTauriRuntime()) return invoke<CampaignState>('advance_combat_turn', { campaignId });
    return webBackend.advanceCombatTurn(campaignId);
  },

  async endCombat(campaignId: string): Promise<CampaignState> {
    if (isTauriRuntime()) return invoke<CampaignState>('end_combat', { campaignId });
    return webBackend.endCombat(campaignId);
  },

  async listCodex(campaignId: string, category?: CodexCategory | null): Promise<CodexEntry[]> {
    if (isTauriRuntime()) {
      return invoke<CodexEntry[]>('list_codex', { campaignId, category: category ?? null });
    }
    return webBackend.listCodex(campaignId, category);
  },

  async upsertCodexEntry(entry: CodexEntry): Promise<CodexEntry> {
    if (isTauriRuntime()) return invoke<CodexEntry>('upsert_codex_entry', { entry });
    return webBackend.upsertCodexEntry(entry);
  },

  async listCustomEntities(filter?: EncounterPoolFilter | null): Promise<CustomEntity[]> {
    if (isTauriRuntime()) {
      return invoke<CustomEntity[]>('list_custom_entities', { filter: filter ?? null });
    }
    return webBackend.listCustomEntities(filter);
  },

  async upsertCustomEntity(entity: CustomEntity): Promise<CustomEntity> {
    if (isTauriRuntime()) return invoke<CustomEntity>('upsert_custom_entity', { entity });
    return webBackend.upsertCustomEntity(entity);
  },

  async setCustomEntityEnabled(entityId: string, enabled: boolean): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('set_custom_entity_enabled', { entityId, enabled });
    return webBackend.setCustomEntityEnabled(entityId, enabled);
  },

  async generateCustomEntity(request: GenerateEntityIpcRequest): Promise<GeneratedEntityResult> {
    if (isTauriRuntime()) return invoke<GeneratedEntityResult>('generate_custom_entity', { request });
    return webBackend.generateCustomEntity(request);
  },

  async generateWorldChronicle(
    request: GenerateChronicleIpcRequest,
    onEvent: (event: ChronicleStreamEvent) => void,
  ): Promise<GeneratedChronicleResult> {
    if (isTauriRuntime()) {
      const channel = new Channel<ChronicleStreamEvent>();
      channel.onmessage = onEvent;
      return invoke<GeneratedChronicleResult>('generate_world_chronicle', {
        request,
        onEvent: channel,
      });
    }
    return webBackend.generateWorldChronicle(request, onEvent);
  },

  async listWorldChronicles(campaignId?: string | null): Promise<WorldChronicle[]> {
    if (isTauriRuntime()) {
      return invoke<WorldChronicle[]>('list_world_chronicles', { campaignId: campaignId ?? null });
    }
    return webBackend.listWorldChronicles(campaignId);
  },

  async saveCharacterLegacy(request: SaveLegacyRequest): Promise<CharacterLegacy> {
    if (isTauriRuntime()) return invoke<CharacterLegacy>('save_character_legacy', { request });
    return webBackend.saveCharacterLegacy(request);
  },

  async listCharacterLegacies(campaignId?: string | null): Promise<CharacterLegacy[]> {
    if (isTauriRuntime()) {
      return invoke<CharacterLegacy[]>('list_character_legacies', { campaignId: campaignId ?? null });
    }
    return webBackend.listCharacterLegacies(campaignId);
  },

  async exportCampaignBundle(request: ExportBundleRequest): Promise<ExportBundleResponse> {
    if (isTauriRuntime()) return invoke<ExportBundleResponse>('export_campaign_bundle_cmd', { request });
    return webBackend.exportCampaignBundle(request);
  },

  async importCampaignBundle(request: ImportBundleRequest): Promise<ImportBundleResponse> {
    if (isTauriRuntime()) return invoke<ImportBundleResponse>('import_campaign_bundle_cmd', { request });
    return webBackend.importCampaignBundle(request);
  },

  async getHardwareProfileAndModels(
    overrideRamGb?: number | null,
  ): Promise<HardwareRecommendationReport> {
    if (isTauriRuntime()) {
      return invoke<HardwareRecommendationReport>('get_hardware_profile_and_models', {
        overrideRamGb: overrideRamGb ?? null,
      });
    }
    return webBackend.getHardwareProfileAndModels(overrideRamGb);
  },

  async getLocalRuntimeDiagnostics(): Promise<LocalRuntimeDiagnostics> {
    if (isTauriRuntime()) {
      return invoke<LocalRuntimeDiagnostics>('get_local_runtime_diagnostics');
    }
    return webBackend.getLocalRuntimeDiagnostics();
  },

  async downloadMobileModel(
    modelId: string,
    onEvent: (event: ModelDownloadEvent) => void,
  ): Promise<DownloadedModelInfo> {
    if (isTauriRuntime()) {
      const channel = new Channel<ModelDownloadEvent>();
      channel.onmessage = onEvent;
      return invoke<DownloadedModelInfo>('download_mobile_model', { modelId, onEvent: channel });
    }
    return webBackend.downloadMobileModel(modelId, onEvent);
  },

  async cancelModelDownload(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('cancel_model_download', { modelId });
    return webBackend.cancelModelDownload(modelId);
  },

  async deleteMobileModel(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('delete_mobile_model', { modelId });
    return webBackend.deleteMobileModel(modelId);
  },

  async activateLocalModel(
    modelId: string,
    providerKind?: LlmProviderKind | null,
  ): Promise<PublicSettingsView> {
    if (isTauriRuntime()) {
      return invoke<PublicSettingsView>('activate_local_model', {
        modelId,
        providerKind: providerKind ?? null,
      });
    }
    return webBackend.activateLocalModel(modelId, providerKind);
  },

  async getLocalImageModelsStatus(overrideRamGb?: number | null): Promise<LocalImageModelsReport> {
    if (isTauriRuntime()) {
      return invoke<LocalImageModelsReport>('get_local_image_models_status', {
        overrideRamGb: overrideRamGb ?? null,
      });
    }
    return webBackend.getLocalImageModelsStatus(overrideRamGb);
  },

  async downloadLocalImageModel(
    modelId: string,
    onEvent: (event: ModelDownloadEvent) => void,
  ): Promise<DownloadedModelInfo> {
    if (isTauriRuntime()) {
      const channel = new Channel<ModelDownloadEvent>();
      channel.onmessage = onEvent;
      return invoke<DownloadedModelInfo>('download_local_image_model', {
        modelId,
        onEvent: channel,
      });
    }
    return webBackend.downloadLocalImageModel(modelId, onEvent);
  },

  async cancelLocalImageModelDownload(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('cancel_local_image_model_download', { modelId });
    return webBackend.cancelLocalImageModelDownload(modelId);
  },

  async deleteLocalImageModel(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('delete_local_image_model', { modelId });
    return webBackend.deleteLocalImageModel(modelId);
  },

  async activateLocalImageModel(modelId: string): Promise<PublicSettingsView> {
    if (isTauriRuntime()) return invoke<PublicSettingsView>('activate_local_image_model', { modelId });
    return webBackend.activateLocalImageModel(modelId);
  },

  async probeArtBackends(): Promise<ArtBackendStatus> {
    if (isTauriRuntime()) return invoke<ArtBackendStatus>('probe_art_backends');
    return webBackend.probeArtBackends();
  },

  async generateArt(req: ArtRequest): Promise<ArtResult> {
    if (isTauriRuntime()) return invoke<ArtResult>('generate_art', { req });
    return webBackend.generateArt(req);
  },

  async cancelArtJob(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke<void>('cancel_art_job');
      return;
    }
    return webBackend.cancelArtJob();
  },

  async persistNpcPortrait(sourcePath: string, npcId: string): Promise<string> {
    if (isTauriRuntime()) {
      return invoke<string>('persist_npc_portrait', { sourcePath, npcId });
    }
    return webBackend.persistNpcPortrait(sourcePath, npcId);
  },

  async subscribeMultiplayerEvents(
    onEvent: (event: MultiplayerEvent) => void,
  ): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      const channel = new Channel<MultiplayerEvent>();
      channel.onmessage = onEvent;
      return invoke<MultiplayerStatusSnapshot>('subscribe_multiplayer_events', {
        onEvent: channel,
      });
    }
    return webBackend.subscribeMultiplayerEvents(onEvent);
  },

  async getMultiplayerStatus(): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) return invoke<MultiplayerStatusSnapshot>('get_multiplayer_status');
    return webBackend.getMultiplayerStatus();
  },

  async getGuestCampaignSnapshot(): Promise<GuestCampaignSnapshot | null> {
    if (isTauriRuntime()) return invoke<GuestCampaignSnapshot | null>('get_guest_campaign_snapshot');
    return webBackend.getGuestCampaignSnapshot();
  },

  async runNatDiagnostics(): Promise<NatDiagnosticReport> {
    if (isTauriRuntime()) return invoke<NatDiagnosticReport>('run_nat_diagnostics');
    return webBackend.runNatDiagnostics();
  },

  async discoverLanHosts(scanMs?: number | null): Promise<LanDiscoveredHost[]> {
    if (isTauriRuntime()) {
      return invoke<LanDiscoveredHost[]>('discover_lan_hosts', { scanMs: scanMs ?? null });
    }
    return webBackend.discoverLanHosts(scanMs);
  },

  async hostCampaign(request: HostCampaignRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) return invoke<MultiplayerStatusSnapshot>('host_campaign', { request });
    return webBackend.hostCampaign(request);
  },

  async joinCampaignByRoomCode(request: JoinRoomCodeRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('join_campaign_by_room_code', { request });
    }
    return webBackend.joinCampaignByRoomCode(request);
  },

  async createOfflineJoinAnswer(
    request: OfflineJoinInitRequest,
  ): Promise<OfflineJoinPendingResponse> {
    if (isTauriRuntime()) {
      return invoke<OfflineJoinPendingResponse>('create_offline_join_answer', { request });
    }
    return webBackend.createOfflineJoinAnswer(request);
  },

  async acceptOfflineGuestAnswer(answerToken: string): Promise<OfflineGuestAuthorized> {
    if (isTauriRuntime()) {
      return invoke<OfflineGuestAuthorized>('accept_offline_guest_answer', { answerToken });
    }
    return webBackend.acceptOfflineGuestAnswer(answerToken);
  },

  async completeOfflineJoin(
    request: CompleteOfflineJoinRequest,
  ): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('complete_offline_join', { request });
    }
    return webBackend.completeOfflineJoin(request);
  },

  async joinCampaignDirect(request: DirectJoinRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) return invoke<MultiplayerStatusSnapshot>('join_campaign_direct', { request });
    return webBackend.joinCampaignDirect(request);
  },

  async reconnectMultiplayerSession(): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) return invoke<MultiplayerStatusSnapshot>('reconnect_multiplayer_session');
    return webBackend.reconnectMultiplayerSession();
  },

  async leaveMultiplayerSession(reason?: string | null): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('leave_multiplayer_session', {
        reason: reason ?? null,
      });
    }
    return webBackend.leaveMultiplayerSession(reason);
  },

  async submitPartyIntent(request: SubmitPartyIntentRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) return invoke<MultiplayerStatusSnapshot>('submit_party_intent', { request });
    return webBackend.submitPartyIntent(request);
  },

  async setPartyReady(ready: boolean): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) return invoke<MultiplayerStatusSnapshot>('set_party_ready', { ready });
    return webBackend.setPartyReady(ready);
  },

  async triggerPartyTurn(
    request: TriggerPartyTurnRequest,
    onEvent: (event: TurnStreamEvent) => void,
  ): Promise<CommittedTurnResponse> {
    if (isTauriRuntime()) {
      const channel = new Channel<TurnStreamEvent>();
      channel.onmessage = onEvent;
      return invoke<CommittedTurnResponse>('trigger_party_turn', { request, onEvent: channel });
    }
    return webBackend.triggerPartyTurn(request, onEvent);
  },

  async hostOverrideCombatTurn(
    request: HostOverrideCombatRequest,
    onEvent: (event: TurnStreamEvent) => void,
  ): Promise<HostOverrideCombatResponse> {
    if (isTauriRuntime()) {
      const channel = new Channel<TurnStreamEvent>();
      channel.onmessage = onEvent;
      return invoke<HostOverrideCombatResponse>('host_override_combat_turn', {
        request,
        onEvent: channel,
      });
    }
    return webBackend.hostOverrideCombatTurn(request, onEvent);
  },

  async sendPartyChat(request: SendPartyChatRequest): Promise<PartyChatMessage> {
    if (isTauriRuntime()) return invoke<PartyChatMessage>('send_party_chat', { request });
    return webBackend.sendPartyChat(request);
  },

  async guestRequestManualRoll(request: GuestManualRollRequest): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('guest_request_manual_roll', { request });
    return webBackend.guestRequestManualRoll(request);
  },

  async guestRequestRest(request: GuestRestRequest): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('guest_request_rest', { request });
    return webBackend.guestRequestRest(request);
  },

  async guestRequestLevelUp(request: GuestLevelUpRequest): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>('guest_request_level_up', { request });
    return webBackend.guestRequestLevelUp(request);
  },

  async kickPartyPeer(
    peerId: string,
    reason?: string | null,
  ): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('kick_party_peer', {
        peerId,
        reason: reason ?? null,
      });
    }
    return webBackend.kickPartyPeer(peerId, reason);
  },
};
