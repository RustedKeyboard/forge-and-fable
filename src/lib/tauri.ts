import { Channel, invoke } from '@tauri-apps/api/core';
import type {
  AppSettings,
  CampaignRecord,
  CampaignSnapshotResponse,
  CampaignState,
  CharacterFlavorRequest,
  CharacterFlavorResult,
  CharacterLegacy,
  CharacterSheet,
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
  LocalImageModelSpec,
  LocalImageModelsReport,
  ManualDiceRollRequest,
  MobileModelSpec,
  ModelDownloadEvent,
  ModelInstallStatus,
  MultiplayerEvent,
  MultiplayerStatusSnapshot,
  NatDiagnosticReport,
  OfflineJoinInitRequest,
  OfflineJoinPendingResponse,
  PartyChatMessage,
  PublicSettingsView,
  OfflineGuestAuthorized,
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
  UsageStats,
  WorldChronicle,
} from '../types/ipc';
import {
  abilityModifier,
  CR_LIST,
  getClassInfo,
  getSpeciesInfo,
  proficiencyBonus,
  resolveActiveTimeline,
} from './srd';

export function isTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__)
  );
}

// ============================================================================
// Offline Browser Preview Fallback (used ONLY outside Tauri desktop/mobile shell)
// ============================================================================

const PREVIEW_PERSONAS: DmPersona[] = [
  {
    id: 'classic_chronicler',
    name: 'Classic Chronicler',
    style_prompt:
      "Narrate in clear, grounded high-fantasy prose using second person ('you'). Balance vivid sensory detail with crisp action, keeping NPCs believable and stakes fair.",
    verbosity: 'balanced',
    lethality: 'balanced',
    humor: 3,
    pacing: 'plot_driven',
    narration_rules: [
      'Never speak, decide actions, or roll dice for the player character.',
      'Keep imagery grounded in classic 5e SRD fantasy; avoid modern slang.',
    ],
  },
  {
    id: 'grim_and_gritty',
    name: 'Grim & Gritty',
    style_prompt:
      "Narrate in stark, atmospheric dark-fantasy prose using second person ('you'). Emphasize cold stone, scarce light, physical toll, and morally gray NPCs.",
    verbosity: 'concise',
    lethality: 'brutal',
    humor: 1,
    pacing: 'reactive',
    narration_rules: [
      'Never soften wounds, exhaustion, or failed attempts with heroic tropes.',
      'Never speak for the player character or invent unrequested roll outcomes.',
    ],
  },
  {
    id: 'snarky_tactician',
    name: 'Snarky Tactician',
    style_prompt:
      'Narrate in sharp, witty second-person prose with dry humor. Playfully needle reckless plans and reward clever tactics.',
    verbosity: 'concise',
    lethality: 'balanced',
    humor: 8,
    pacing: 'reactive',
    narration_rules: ['Keep jokes and sarcasm strictly inside the narrative prose.'],
  },
  {
    id: 'story_first_bard',
    name: 'Story-First Bard',
    style_prompt:
      'Narrate in warm, cinematic second-person prose focused on character relationships, callbacks to backstory, and atmospheric locations.',
    verbosity: 'detailed',
    lethality: 'forgiving',
    humor: 5,
    pacing: 'plot_driven',
    narration_rules: ['Tie scene details to bonds, flaws, or known Codex NPCs.'],
  },
  {
    id: 'old_school_meatgrinder',
    name: 'Old-School Meatgrinder',
    style_prompt:
      'Narrate in terse, suspenseful dungeon-crawl prose. Spotlight environmental hazards, darkness, noise, and tactical positioning.',
    verbosity: 'concise',
    lethality: 'brutal',
    humor: 1,
    pacing: 'reactive',
    narration_rules: ['Telegraph lethal danger through concrete sensory clues.'],
  },
];

interface PreviewCampaignData {
  state: CampaignState;
  events: GameEvent[];
  codex: CodexEntry[];
  usage: UsageStats;
  createdAt: number;
  updatedAt: number;
}

const previewStore = {
  settings: {
    provider_kind: 'ollama',
    profile_id: 'default',
    base_url: 'http://localhost:11434/v1',
    model: 'llama3.1:8b',
    timeout_secs: 180,
    temperature: 0.7,
    max_tokens: 1024,
    repair_max_tokens: 512,
    enable_json_repair: true,
    pricing: null,
    graphics_modular: true,
    hot_window_turns: 6,
    local_model_path: null,
    image_art: {
      enabled: false,
      provider_kind: 'disabled',
      profile_id: 'default',
      base_url: 'http://127.0.0.1:7860',
      model: '',
      width: 768,
      height: 448,
      steps: 20,
      cfg_scale: 6.5,
      timeout_secs: 90,
      negative_prompt: 'text, watermark, signature, modern UI, blurry, lowres',
      auto_generate_on_turn: false,
      local_model_path: null,
      local_taesd_path: null,
      vae_tiling: true,
      evict_llm_before_generation: true,
    },
    audio: {
      muted: false,
      master_volume: 0.7,
      ambience_volume: 0.45,
      sfx_volume: 0.8,
      dice_3d_enabled: true,
    },
    multiplayer: {
      display_name: 'Adventurer',
      max_party_size: 4,
      enable_lan_mdns: true,
      enable_nostr_signaling: true,
      nostr_relays: [
        'wss://relay.damus.io',
        'wss://nos.lol',
        'wss://relay.primal.net',
      ],
      relay_url: 'https://ffrelay.rustedkeyboard.com/',
      auto_sync_scene_art: true,
    },
  } as AppSettings,
  multiplayerListeners: new Set<(ev: MultiplayerEvent) => void>(),
  multiplayer: {
    role: 'offline',
    local_peer_id: 'PRVW7K9M2X4N8Q1R',
    local_public_key_hex: 'a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90',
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
  } as MultiplayerStatusSnapshot,
  apiKeys: new Map<string, string>(),
  imageApiKeys: new Map<string, string>(),
  artCache: new Map<string, SceneArtResponse>(),
  campaigns: new Map<string, PreviewCampaignData>(),
  entities: [] as CustomEntity[],
  chronicles: [] as WorldChronicle[],
  legacies: [] as CharacterLegacy[],
  activeAbort: new Map<string, { cancelled: boolean }>(),
  modelDownloads: new Map<
    string,
    { status: 'partial' | 'installed'; downloadedBytes: number; totalBytes: number; sha256?: string }
  >(),
  seqCounter: 1,
};

function nowSec(): number {
  return Math.floor(Date.now() / 1000);
}

function uid(prefix: string): string {
  return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function buildPreviewSettings(): PublicSettingsView {
  return {
    settings: structuredClone(previewStore.settings),
    has_api_key: previewStore.apiKeys.has(previewStore.settings.profile_id),
    has_image_api_key: previewStore.imageApiKeys.has(previewStore.settings.image_art.profile_id),
    secret_store_backend: 'browser_preview_memory',
    db_path: '(browser preview — run `tauri dev` for SQLite)',
    exports_dir: '(browser preview downloads)',
    models_dir: '(browser preview virtual models)',
  };
}

function makePreviewSheet(input: CreateCampaignRequest['party'][number], idx: number): CharacterSheet {
  const cls = getClassInfo(input.class);
  const sp = getSpeciesInfo(input.species);
  const conMod = abilityModifier(input.abilities.constitution);
  const maxHp = Math.max(1, cls.hitDie + conMod);
  const spellMax: [number, number, number] =
    cls.spellcasting === 'full' ? [2, 0, 0] : cls.spellcasting === 'pact' ? [1, 0, 0] : [0, 0, 0];

  return {
    id: input.id || `pc_${idx + 1}`,
    name: input.name.trim(),
    species: input.species,
    class: input.class,
    subclass: null,
    background: input.background.trim() || 'Wanderer',
    level: 1,
    xp: 0,
    ability_method: input.ability_method,
    abilities: { ...input.abilities },
    skill_proficiencies: [...input.skill_proficiencies],
    save_proficiencies: [...cls.saves],
    max_hp: maxHp,
    current_hp: maxHp,
    temp_hp: 0,
    hit_dice_total: 1,
    hit_dice_remaining: 1,
    speed_ft: sp.speedFt,
    spell_slots: { max: spellMax, current: [...spellMax] as [number, number, number] },
    death_saves: { successes: 0, failures: 0 },
    conditions: [],
    gold: 15,
    equipped_weapon_id: input.equipped_weapon_id,
    equipped_armor_id: input.equipped_armor_id,
    equipped_shield_id: input.equipped_shield_id,
    inventory: input.starting_items.map((i) => ({ ...i })),
  };
}

function buildSnapshot(data: PreviewCampaignData): CampaignSnapshotResponse {
  const active = resolveActiveTimeline(data.events);
  const estTokens = Math.max(
    180,
    Math.ceil(
      active
        .slice(-previewStore.settings.hot_window_turns)
        .reduce((acc, ev) => acc + (ev.narrative_text?.length ?? 40), 0) / 4,
    ),
  );
  return {
    state: structuredClone(data.state),
    events: structuredClone(data.events),
    codex: structuredClone(data.codex),
    tiered_memory: {
      hot_window_turns: previewStore.settings.hot_window_turns,
      hot_events: active.slice(-previewStore.settings.hot_window_turns).map((e) => ({
        seq: e.seq,
        turn_index: e.turn_index,
        event_type: e.event_type,
        summary: e.event_type,
        narrative_text: e.narrative_text,
      })),
      warm_summaries: [],
      cold_codex: structuredClone(data.codex),
      estimated_tokens: estTokens,
    },
    session_usage: { ...data.usage },
  };
}

// ============================================================================
// Public Typed API Surface (1:1 with src-tauri/src/commands.rs)
// ============================================================================

export const api = {
  async getAppSettings(): Promise<PublicSettingsView> {
    if (isTauriRuntime()) {
      return invoke<PublicSettingsView>('get_app_settings');
    }
    return buildPreviewSettings();
  },

  async updateAppSettings(settings: AppSettings): Promise<PublicSettingsView> {
    if (isTauriRuntime()) {
      return invoke<PublicSettingsView>('update_app_settings', { settings });
    }
    previewStore.settings = structuredClone(settings);
    return buildPreviewSettings();
  },

  async setProviderApiKey(profileId: string, apiKey: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('set_provider_api_key', { profileId, apiKey });
    }
    previewStore.apiKeys.set(profileId, apiKey);
    return true;
  },

  async deleteProviderApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('delete_provider_api_key', { profileId });
    }
    previewStore.apiKeys.delete(profileId);
    return true;
  },

  async hasProviderApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('has_provider_api_key', { profileId });
    }
    return previewStore.apiKeys.has(profileId);
  },

  async setImageApiKey(profileId: string, apiKey: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('set_image_api_key', { profileId, apiKey });
    }
    previewStore.imageApiKeys.set(profileId, apiKey);
    return true;
  },

  async deleteImageApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('delete_image_api_key', { profileId });
    }
    previewStore.imageApiKeys.delete(profileId);
    return true;
  },

  async hasImageApiKey(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('has_image_api_key', { profileId });
    }
    return previewStore.imageApiKeys.has(profileId);
  },

  async getCachedSceneArt(request: SceneArtRequest): Promise<SceneArtResponse | null> {
    if (isTauriRuntime()) {
      return invoke<SceneArtResponse | null>('get_cached_scene_art', { request });
    }
    const key = previewArtKey(request);
    const hit = previewStore.artCache.get(key);
    return hit ? { ...hit, from_cache: true } : null;
  },

  async generateSceneArt(request: SceneArtRequest): Promise<SceneArtResponse> {
    if (isTauriRuntime()) {
      return invoke<SceneArtResponse>('generate_scene_art', { request });
    }
    if (!previewStore.settings.image_art.enabled || previewStore.settings.image_art.provider_kind === 'disabled') {
      throw {
        code: 'image_art_error',
        message: 'AI scene art is disabled in Settings (offline modular visuals active).',
      };
    }
    const key = previewArtKey(request);
    if (!request.force_regenerate) {
      const hit = previewStore.artCache.get(key);
      if (hit) return { ...hit, from_cache: true };
    }
    await delay(450);
    const dataUrl = renderPreviewArtDataUrl(request.scene.biome, request.custom_prompt ?? null);
    const res: SceneArtResponse = {
      prompt_hash: key,
      prompt: request.custom_prompt || `${request.scene.biome} (${request.scene.time_of_day})`,
      data_url: dataUrl,
      from_cache: false,
      provider_kind: previewStore.settings.image_art.provider_kind,
      width: previewStore.settings.image_art.width,
      height: previewStore.settings.image_art.height,
      byte_len: dataUrl.length,
    };
    previewStore.artCache.set(key, res);
    return res;
  },

  async getSceneArtCacheStats(): Promise<SceneArtCacheStats> {
    if (isTauriRuntime()) {
      return invoke<SceneArtCacheStats>('get_scene_art_cache_stats');
    }
    let total = 0;
    for (const v of previewStore.artCache.values()) total += v.byte_len;
    return { entry_count: previewStore.artCache.size, total_bytes: total };
  },

  async clearSceneArtCache(): Promise<number> {
    if (isTauriRuntime()) {
      return invoke<number>('clear_scene_art_cache');
    }
    const count = previewStore.artCache.size;
    previewStore.artCache.clear();
    return count;
  },

  async listDmPersonas(): Promise<DmPersona[]> {
    if (isTauriRuntime()) {
      return invoke<DmPersona[]>('list_dm_personas');
    }
    return structuredClone(PREVIEW_PERSONAS);
  },

  async rollAbilityScores(seed?: number): Promise<RolledAbilitySet> {
    if (isTauriRuntime()) {
      return invoke<RolledAbilitySet>('roll_ability_scores', { seed: seed ?? null });
    }
    const scores: number[] = [];
    const breakdowns: [number, number, number, number][] = [];
    for (let i = 0; i < 6; i++) {
      const dice = [1, 2, 3, 4]
        .map(() => Math.floor(Math.random() * 6) + 1)
        .sort((a, b) => a - b) as [number, number, number, number];
      breakdowns.push(dice);
      scores.push(dice[1] + dice[2] + dice[3]);
    }
    return {
      scores: scores as RolledAbilitySet['scores'],
      breakdowns: breakdowns as RolledAbilitySet['breakdowns'],
    };
  },

  async suggestCharacterFlavor(request: CharacterFlavorRequest): Promise<CharacterFlavorResult> {
    if (isTauriRuntime()) {
      return invoke<CharacterFlavorResult>('suggest_character_flavor_cmd', { request });
    }
    const cls = getClassInfo(request.class);
    const sp = getSpeciesInfo(request.species);
    const pools: Record<string, string[]> = {
      human: ['Alden Voss', 'Maren Hale', 'Garrick Thorne', 'Tamsin Ward'],
      elf: ['Lyraeth Sylvar', 'Caelen Oakhaven', 'Vaelis Starbough', 'Seraia Windmere'],
      dwarf: ['Bram Ironfoot', 'Helga Deepdelver', 'Torin Stonehelm', 'Nora Emberforge'],
      halfling: ['Pip Bramblefoot', 'Rosie Tealeaf', 'Milo Brushgather', 'Lavinia Underhill'],
      dragonborn: ['Rhogar Flamecrest', 'Akra Stormscale', 'Bharash Ashenmaw', 'Sora Goldwing'],
      gnome: ['Boddynock Sparkgear', 'Nissa Cobblewhistle', 'Orryn Glimmergem', 'Tana Copperkettle'],
      half_elf: ['Kaelen Vale', 'Elara Mistbrook', 'Dorian Silverleaf', 'Lirael Fenwick'],
      half_orc: ['Grommash Stonejaw', 'Shautha Redtusk', 'Dench Ironfist', 'Baggi Ashblade'],
      tiefling: ['Mordai Cinder', 'Kallista Vex', 'Damakos Ashveil', 'Orianna Reverie'],
    };
    const names = pools[request.species] ?? pools.human;
    const rotated = names.map((_, i) => names[(i + (request.seed % names.length)) % names.length]);
    return {
      suggestion: {
        names: request.name_hint?.trim() ? [request.name_hint.trim(), ...rotated.slice(0, 3)] : rotated,
        backstory: `Raised as a ${request.background || 'wanderer'} among the ${sp.label} folk, this ${cls.label} set out along the frontier with steel, wits, and an unpaid debt to settle.`,
        personality_traits: [
          'Scans doorways, sightlines, and quiet corners out of reflex.',
          'Measures strangers by deeds rather than gilded promises.',
        ],
        ideal: 'Stewardship: Strength exists to shield those who cannot shield themselves.',
        bond: 'A missing mentor left behind a sealed charter pointing toward a ruined keep.',
        flaw: 'Struggles to ask for aid even when vitality runs dangerously low.',
        appearance_hook: 'Carries a weathered cloak, neat field repairs on every strap, and watchful eyes.',
      },
      used_offline_fallback: true,
      fallback_reason: 'Preview offline flavor tables',
      usage: {
        prompt_tokens: 0,
        completion_tokens: 0,
        total_tokens: 0,
        estimated_cost_usd: null,
        usage_estimated: false,
      },
    };
  },

  async createCampaign(request: CreateCampaignRequest): Promise<CampaignState> {
    if (isTauriRuntime()) {
      return invoke<CampaignState>('create_campaign', { request });
    }
    const id = request.campaign_id || uid('camp');
    const basePersona =
      request.custom_persona ??
      PREVIEW_PERSONAS.find((p) => p.id === request.persona_id) ??
      PREVIEW_PERSONAS[0];
    const persona: DmPersona = {
      ...basePersona,
      verbosity: request.persona_sliders?.verbosity ?? basePersona.verbosity,
      lethality: request.persona_sliders?.lethality ?? basePersona.lethality,
      humor: request.persona_sliders?.humor ?? basePersona.humor,
      pacing: request.persona_sliders?.pacing ?? basePersona.pacing,
    };
    const party = request.party.map(makePreviewSheet);
    const scene = request.initial_scene ?? {
      biome: 'tavern',
      time_of_day: 'night',
      weather: 'clear',
      lighting: 'torchlight_flicker',
      mood: 'calm',
    };
    const ts = nowSec();
    const state: CampaignState = {
      campaign_id: id,
      title: request.title.trim(),
      difficulty: request.difficulty,
      persona,
      rng_seed: request.rng_seed ?? 4242,
      turn_index: 0,
      last_active_seq: 1,
      party,
      mode: { mode: 'exploration' },
      current_scene: scene,
      last_audio_cue: 'none',
      last_quick_actions: [
        'Survey the room and speak with the innkeeper',
        'Check your gear and inspect the notice board',
        'Step outside into the night air',
      ],
      active_quests: ['Investigate the rumors along the frontier road'],
      completed_quests: [],
      world_flags: {},
      permadeath_triggered: false,
    };
    const createdEvent: GameEvent = {
      id: previewStore.seqCounter++,
      campaign_id: id,
      seq: 1,
      turn_index: 0,
      timestamp_epoch_s: ts,
      event_type: 'campaign_created',
      payload: {
        type: 'campaign_created',
        title: state.title,
        difficulty: state.difficulty,
        persona,
        rng_seed: state.rng_seed,
        initial_party: structuredClone(party),
        initial_scene: scene,
      },
      narrative_text: null,
    };
    previewStore.campaigns.set(id, {
      state,
      events: [createdEvent],
      codex: [
        {
          id: uid('codex'),
          campaign_id: id,
          category: 'location',
          name: 'The Hearthstone Taproom',
          summary: 'A timber-framed frontier inn where travelers trade rumors over spiced ale.',
          tags: ['starting_hub'],
          status: 'active',
          first_seen_turn: 0,
          last_updated_turn: 0,
          metadata: {},
        },
      ],
      usage: {
        prompt_tokens: 0,
        completion_tokens: 0,
        total_tokens: 0,
        estimated_cost_usd: 0,
        usage_estimated: false,
      },
      createdAt: ts,
      updatedAt: ts,
    });
    return structuredClone(state);
  },

  async listCampaigns(): Promise<CampaignRecord[]> {
    if (isTauriRuntime()) {
      return invoke<CampaignRecord[]>('list_campaigns');
    }
    return Array.from(previewStore.campaigns.values())
      .sort((a, b) => b.updatedAt - a.updatedAt)
      .map((c) => ({
        id: c.state.campaign_id,
        title: c.state.title,
        difficulty: c.state.difficulty,
        persona: c.state.persona,
        rng_seed: c.state.rng_seed,
        current_turn: c.state.turn_index,
        archived: false,
        created_at: c.createdAt,
        updated_at: c.updatedAt,
      }));
  },

  async loadCampaign(campaignId: string): Promise<CampaignSnapshotResponse> {
    if (isTauriRuntime()) {
      return invoke<CampaignSnapshotResponse>('load_campaign', { campaignId });
    }
    const found = previewStore.campaigns.get(campaignId);
    if (!found) throw { code: 'campaign_not_found', message: `Campaign ${campaignId} not found` };
    return buildSnapshot(found);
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
    return runPreviewTurn(request, false, onEvent);
  },

  async cancelGeneration(streamKey: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('cancel_generation', { streamKey });
    }
    const token = previewStore.activeAbort.get(streamKey);
    if (token) {
      token.cancelled = true;
      return true;
    }
    return false;
  },

  async rewindLastTurn(campaignId: string): Promise<RewindResponse> {
    if (isTauriRuntime()) {
      return invoke<RewindResponse>('rewind_last_turn', { campaignId });
    }
    const data = previewStore.campaigns.get(campaignId);
    if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    if (data.state.difficulty === 'ironman') {
      throw { code: 'ironman_locked', message: 'Rewind is permanently disabled in Ironman mode.' };
    }
    if (data.state.turn_index === 0) {
      throw { code: 'nothing_to_rewind', message: 'No turns to rewind.' };
    }
    const active = resolveActiveTimeline(data.events);
    const currentTurn = data.state.turn_index;
    const prevEvents = active.filter((e) => e.turn_index < currentTurn);
    const restoredSeq = prevEvents[prevEvents.length - 1]?.seq ?? 1;
    const restoredTurn = prevEvents[prevEvents.length - 1]?.turn_index ?? 0;
    const nextSeq = (data.events[data.events.length - 1]?.seq ?? 0) + 1;
    data.events.push({
      id: previewStore.seqCounter++,
      campaign_id: campaignId,
      seq: nextSeq,
      turn_index: restoredTurn,
      timestamp_epoch_s: nowSec(),
      event_type: 'turn_rewound',
      payload: {
        type: 'turn_rewound',
        reverted_turn_index: currentTurn,
        restored_to_seq: restoredSeq,
        restored_turn_index: restoredTurn,
      },
      narrative_text: null,
    });
    data.state.turn_index = restoredTurn;
    data.state.last_active_seq = restoredSeq;
    return { campaign_state: structuredClone(data.state), reverted_to_turn: restoredTurn };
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
    const data = previewStore.campaigns.get(request.campaign_id);
    if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    if (data.state.difficulty === 'ironman') {
      throw {
        code: 'ironman_locked',
        message: 'Regenerate is permanently disabled in Ironman mode.',
      };
    }
    const active = resolveActiveTimeline(data.events);
    const lastNarrative = [...active]
      .reverse()
      .find((e) => e.payload.type === 'turn_narrative');
    if (!lastNarrative || lastNarrative.payload.type !== 'turn_narrative') {
      throw { code: 'nothing_to_regenerate', message: 'No previous player turn to regenerate.' };
    }
    const intent = lastNarrative.payload.player_intent;
    await api.rewindLastTurn(request.campaign_id);
    return runPreviewTurn(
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
  },

  async takeRest(request: TakeRestRequest): Promise<TakeRestResponse> {
    if (isTauriRuntime()) {
      return invoke<TakeRestResponse>('take_rest', { request });
    }
    const data = previewStore.campaigns.get(request.campaign_id);
    if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    if (data.state.mode.mode === 'combat') {
      throw { code: 'invalid_input', message: 'Cannot take a rest while combat is active.' };
    }
    const targets = request.character_id
      ? data.state.party.filter((p) => p.id === request.character_id)
      : data.state.party;
    const reports: TakeRestResponse['reports'] = [];
    for (const pc of targets) {
      if (request.kind.kind === 'long_rest') {
        const healed = pc.max_hp - pc.current_hp;
        pc.current_hp = pc.max_hp;
        pc.temp_hp = 0;
        const hdBefore = pc.hit_dice_remaining;
        pc.hit_dice_remaining = Math.min(
          pc.hit_dice_total,
          pc.hit_dice_remaining + Math.max(1, Math.floor(pc.hit_dice_total / 2)),
        );
        pc.spell_slots.current = [...pc.spell_slots.max] as [number, number, number];
        const cleared = [...pc.conditions];
        pc.conditions = [];
        reports.push([
          pc.id,
          {
            kind: request.kind,
            hp_restored: healed,
            hit_dice_spent: 0,
            hit_dice_recovered: pc.hit_dice_remaining - hdBefore,
            spell_slots_restored: pc.spell_slots.max.some((n) => n > 0),
            conditions_cleared: cleared,
          },
        ]);
      } else {
        const spend = Math.min(request.kind.hit_dice_to_spend, pc.hit_dice_remaining);
        const cls = getClassInfo(pc.class);
        const healAmt = spend * Math.max(1, Math.ceil(cls.hitDie / 2) + abilityModifier(pc.abilities.constitution));
        const before = pc.current_hp;
        pc.hit_dice_remaining -= spend;
        pc.current_hp = Math.min(pc.max_hp, pc.current_hp + healAmt);
        reports.push([
          pc.id,
          {
            kind: request.kind,
            hp_restored: pc.current_hp - before,
            hit_dice_spent: spend,
            hit_dice_recovered: 0,
            spell_slots_restored: cls.spellcasting === 'pact',
            conditions_cleared: [],
          },
        ]);
      }
    }
    return { campaign_state: structuredClone(data.state), reports };
  },

  async levelUpCharacter(request: LevelUpRequest): Promise<LevelUpResponse> {
    if (isTauriRuntime()) {
      return invoke<LevelUpResponse>('level_up_character', { request });
    }
    const data = previewStore.campaigns.get(request.campaign_id);
    if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    const pc = data.state.party.find((p) => p.id === request.character_id);
    if (!pc) throw { code: 'core_error', message: 'Character not found' };
    if (pc.level >= 5) throw { code: 'max_level_reached', message: 'Max level 5 reached.' };
    const oldLevel = pc.level;
    const nextLevel = oldLevel + 1;
    const cls = getClassInfo(pc.class);
    const dieGain =
      request.spec.hp_mode === 'fixed_average'
        ? Math.floor(cls.hitDie / 2) + 1
        : Math.floor(Math.random() * cls.hitDie) + 1;
    const hpGained = Math.max(1, dieGain + abilityModifier(pc.abilities.constitution));
    pc.level = nextLevel;
    pc.max_hp += hpGained;
    pc.current_hp = Math.min(pc.max_hp, pc.current_hp + hpGained);
    pc.hit_dice_total = nextLevel;
    pc.hit_dice_remaining = Math.min(nextLevel, pc.hit_dice_remaining + 1);
    if (nextLevel === 3 && request.spec.subclass) {
      pc.subclass = request.spec.subclass;
    }
    if (nextLevel === 4 && request.spec.asi) {
      if (request.spec.asi.mode === 'single_plus_two') {
        pc.abilities[request.spec.asi.ability] = Math.min(
          20,
          pc.abilities[request.spec.asi.ability] + 2,
        );
      } else {
        pc.abilities[request.spec.asi.first] = Math.min(
          20,
          pc.abilities[request.spec.asi.first] + 1,
        );
        pc.abilities[request.spec.asi.second] = Math.min(
          20,
          pc.abilities[request.spec.asi.second] + 1,
        );
      }
    }
    return {
      campaign_state: structuredClone(data.state),
      report: {
        old_level: oldLevel,
        new_level: nextLevel,
        hp_gained: hpGained,
        new_max_hp: pc.max_hp,
        new_proficiency_bonus: proficiencyBonus(nextLevel),
        subclass_selected: nextLevel === 3 ? pc.subclass : null,
        asi_applied: nextLevel === 4 ? request.spec.asi : null,
      },
    };
  },

  async rollDice(request: ManualDiceRollRequest): Promise<RollOutcome> {
    if (isTauriRuntime()) {
      return invoke<RollOutcome>('roll_dice', { request });
    }
    const cleaned = request.expr.replace(/\s+/g, '').toLowerCase();
    const match = cleaned.match(/^(\d*)d(\d+)([+-]\d+)?$/);
    if (!match) throw { code: 'core_error', message: `Invalid dice expression: ${request.expr}` };
    const count = Math.max(1, Number(match[1] || '1'));
    const sides = Number(match[2]);
    const modifier = Number(match[3] || '0');
    if (count === 1 && sides === 20 && request.mode && request.mode !== 'normal') {
      const a = Math.floor(Math.random() * 20) + 1;
      const b = Math.floor(Math.random() * 20) + 1;
      const kept = request.mode === 'advantage' ? Math.max(a, b) : Math.min(a, b);
      const dropped = kept === a ? b : a;
      return {
        expr: cleaned,
        rolls: [a, b],
        kept: [kept],
        dropped: [dropped],
        modifier,
        total: kept + modifier,
        is_nat_20: kept === 20,
        is_nat_1: kept === 1,
      };
    }
    const rolls = Array.from({ length: count }, () => Math.floor(Math.random() * sides) + 1);
    const sum = rolls.reduce((s, n) => s + n, 0);
    return {
      expr: cleaned,
      rolls,
      kept: rolls,
      dropped: [],
      modifier,
      total: sum + modifier,
      is_nat_20: count === 1 && sides === 20 && sum === 20,
      is_nat_1: count === 1 && sides === 20 && sum === 1,
    };
  },

  async advanceCombatTurn(campaignId: string): Promise<CampaignState> {
    if (isTauriRuntime()) {
      return invoke<CampaignState>('advance_combat_turn', { campaignId });
    }
    const data = previewStore.campaigns.get(campaignId);
    if (!data || data.state.mode.mode !== 'combat') {
      throw { code: 'not_in_combat', message: 'Not currently in combat.' };
    }
    const len = data.state.mode.combatants.length;
    data.state.mode.turn_index = (data.state.mode.turn_index + 1) % len;
    if (data.state.mode.turn_index === 0) data.state.mode.round += 1;
    return structuredClone(data.state);
  },

  async endCombat(campaignId: string): Promise<CampaignState> {
    if (isTauriRuntime()) {
      return invoke<CampaignState>('end_combat', { campaignId });
    }
    const data = previewStore.campaigns.get(campaignId);
    if (!data || data.state.mode.mode !== 'combat') {
      throw { code: 'not_in_combat', message: 'Not currently in combat.' };
    }
    data.state.mode = { mode: 'exploration' };
    return structuredClone(data.state);
  },

  async listCodex(campaignId: string, category?: CodexCategory | null): Promise<CodexEntry[]> {
    if (isTauriRuntime()) {
      return invoke<CodexEntry[]>('list_codex', { campaignId, category: category ?? null });
    }
    const data = previewStore.campaigns.get(campaignId);
    if (!data) return [];
    return category ? data.codex.filter((c) => c.category === category) : [...data.codex];
  },

  async upsertCodexEntry(entry: CodexEntry): Promise<CodexEntry> {
    if (isTauriRuntime()) {
      return invoke<CodexEntry>('upsert_codex_entry', { entry });
    }
    const data = previewStore.campaigns.get(entry.campaign_id);
    if (data) {
      const idx = data.codex.findIndex((c) => c.id === entry.id);
      if (idx >= 0) data.codex[idx] = structuredClone(entry);
      else data.codex.unshift(structuredClone(entry));
    }
    return entry;
  },

  async listCustomEntities(filter?: EncounterPoolFilter | null): Promise<CustomEntity[]> {
    if (isTauriRuntime()) {
      return invoke<CustomEntity[]>('list_custom_entities', { filter: filter ?? null });
    }
    return previewStore.entities.filter((e) => {
      if (!filter) return true;
      if (filter.enabled_only && !e.enabled_for_encounters) return false;
      if (filter.kind && e.kind !== filter.kind) return false;
      if (filter.biome && e.biomes.length > 0 && !e.biomes.includes(filter.biome)) return false;
      return true;
    });
  },

  async upsertCustomEntity(entity: CustomEntity): Promise<CustomEntity> {
    if (isTauriRuntime()) {
      return invoke<CustomEntity>('upsert_custom_entity', { entity });
    }
    const idx = previewStore.entities.findIndex((e) => e.id === entity.id);
    if (idx >= 0) previewStore.entities[idx] = structuredClone(entity);
    else previewStore.entities.unshift(structuredClone(entity));
    return entity;
  },

  async setCustomEntityEnabled(entityId: string, enabled: boolean): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('set_custom_entity_enabled', { entityId, enabled });
    }
    const target = previewStore.entities.find((e) => e.id === entityId);
    if (target) target.enabled_for_encounters = enabled;
    return true;
  },

  async generateCustomEntity(request: GenerateEntityIpcRequest): Promise<GeneratedEntityResult> {
    if (isTauriRuntime()) {
      return invoke<GeneratedEntityResult>('generate_custom_entity', { request });
    }
    await delay(400);
    const band = CR_LIST.find((c) => c.id === request.target_cr) ?? CR_LIST[2];
    const entity: CustomEntity = {
      id: request.id || uid('ent'),
      name: request.concept.trim().slice(0, 40) || 'Ashen Stalker',
      kind: request.kind,
      cr: request.target_cr,
      ac: Math.round((band.ac[0] + band.ac[1]) / 2),
      max_hp: Math.round((band.hp[0] + band.hp[1]) / 2),
      attack_bonus: Math.round((band.atk[0] + band.atk[1]) / 2),
      dpr: Math.round((band.dpr[0] + band.dpr[1]) / 2),
      save_dc: Math.round((band.dc[0] + band.dc[1]) / 2),
      traits: ['Keen Senses', 'Shadow Ambush'],
      lore: `Forged from the concept "${request.concept.trim()}". Bounds strictly clamped to ${band.label} SRD tolerances.`,
      biomes: request.preferred_biomes.length > 0 ? request.preferred_biomes : ['dungeon'],
      tags: [request.kind, 'custom'],
      visual_hint: 'Weathered armor and faint ember glow',
      enabled_for_encounters: request.enabled_for_encounters,
      source_campaign_id: request.campaign_id ?? null,
      created_at: nowSec(),
    };
    if (request.persist) previewStore.entities.unshift(entity);
    return {
      entity,
      clamp_report: {
        ac: entity.ac,
        max_hp: entity.max_hp,
        attack_bonus: entity.attack_bonus,
        dpr: entity.dpr,
        save_dc: entity.save_dc,
        was_clamped: false,
        clamped_fields: [],
      },
      encounter_evaluation: request.party_levels
        ? {
            raw_xp: band.xp,
            count_multiplier: 1,
            adjusted_xp: band.xp,
            tier: 'medium',
            within_budget: true,
          }
        : null,
      repair_attempted: false,
      usage: {
        prompt_tokens: 180,
        completion_tokens: 140,
        total_tokens: 320,
        estimated_cost_usd: 0,
        usage_estimated: true,
      },
    };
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
    const data = previewStore.campaigns.get(request.campaign_id);
    if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    const streamKey = `chronicle:${request.campaign_id}`;
    const token = { cancelled: false };
    previewStore.activeAbort.set(streamKey, token);
    try {
      onEvent({
        event: 'progress',
        data: {
          stage: { stage: 'chunking' },
          fraction: 0.1,
          message: 'Partitioning active campaign timeline into chronicle chunks...',
        },
      });
      await delay(250);
      if (token.cancelled) throw { code: 'cancelled', message: 'Chronicle generation cancelled.' };
      onEvent({
        event: 'progress',
        data: {
          stage: {
            stage: 'mapping_chunk',
            chunk_index: 0,
            total_chunks: 1,
            from_turn: 0,
            to_turn: data.state.turn_index,
          },
          fraction: 0.55,
          message: `Extracting beats from chunk 1/1 (turns 0–${data.state.turn_index})...`,
        },
      });
      await delay(300);
      if (token.cancelled) throw { code: 'cancelled', message: 'Chronicle generation cancelled.' };
      onEvent({
        event: 'progress',
        data: {
          stage: { stage: 'reducing', total_beats: 3 },
          fraction: 0.85,
          message: 'Synthesizing campaign epilogue and ~300-token Continuity Seed...',
        },
      });
      await delay(250);
      const continuitySeed = {
        era_summary: `Following the events of ${data.state.title}, the frontier remembers the deeds of ${data.state.party.map((p) => p.name).join(', ')}.`,
        major_factions: ['Frontier Watch', 'The Ember Syndicate'],
        world_changes: ['The ancient wards beneath the keep were stirred awake.'],
        notable_npcs: data.codex.filter((c) => c.category === 'npc').map((c) => c.name),
        unresolved_hooks: [...data.state.active_quests],
        fallen_or_retired_heroes: data.state.party.map((p) => `${p.name} (L${p.level} ${p.class})`),
      };
      const chronicle: WorldChronicle = {
        id: request.chronicle_id || uid('chron'),
        campaign_id: data.state.campaign_id,
        campaign_title: data.state.title,
        difficulty: data.state.difficulty,
        total_turns: data.state.turn_index,
        epilogue_markdown: `# Chronicle of ${data.state.title}\n\n## Turning Points\nAcross ${data.state.turn_index} turns of perilous travel, the company tested their mettle against shadows on the frontier.\n\n## Fate of the Heroes\n${data.state.party.map((p) => `- **${p.name}** (Level ${p.level} ${p.species} ${p.class}) — ${p.current_hp}/${p.max_hp} HP`).join('\n')}\n\n## Legacy\nRumors of their deeds linger in every hearth along the borderlands.`,
        continuity_seed_json: continuitySeed,
        created_at: nowSec(),
      };
      if (request.persist) previewStore.chronicles.unshift(chronicle);
      const result: GeneratedChronicleResult = {
        chronicle,
        continuity_seed: continuitySeed,
        continuity_seed_tokens: 92,
        seed_was_trimmed: false,
        mapped_chunks: [],
        usage: {
          prompt_tokens: 420,
          completion_tokens: 260,
          total_tokens: 680,
          estimated_cost_usd: 0,
          usage_estimated: true,
        },
      };
      onEvent({
        event: 'progress',
        data: { stage: { stage: 'completed' }, fraction: 1, message: 'Chronicle completed.' },
      });
      onEvent({ event: 'completed', data: result });
      return result;
    } finally {
      previewStore.activeAbort.delete(streamKey);
    }
  },

  async listWorldChronicles(campaignId?: string | null): Promise<WorldChronicle[]> {
    if (isTauriRuntime()) {
      return invoke<WorldChronicle[]>('list_world_chronicles', {
        campaignId: campaignId ?? null,
      });
    }
    return campaignId
      ? previewStore.chronicles.filter((c) => c.campaign_id === campaignId)
      : [...previewStore.chronicles];
  },

  async saveCharacterLegacy(request: SaveLegacyRequest): Promise<CharacterLegacy> {
    if (isTauriRuntime()) {
      return invoke<CharacterLegacy>('save_character_legacy', { request });
    }
    const data = previewStore.campaigns.get(request.campaign_id);
    if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    const pc = data.state.party.find((p) => p.id === request.character_id);
    if (!pc) throw { code: 'core_error', message: 'Character not found' };
    const legacy: CharacterLegacy = {
      id: request.id || uid('leg'),
      source_campaign_id: request.campaign_id,
      character_name: pc.name,
      species: pc.species,
      class: pc.class,
      subclass: pc.subclass,
      final_level: pc.level,
      outcome: request.outcome,
      deeds_summary: request.deeds_summary,
      signature_items: request.signature_items,
      sheet_snapshot: structuredClone(pc),
      created_at: nowSec(),
    };
    previewStore.legacies.unshift(legacy);
    return legacy;
  },

  async listCharacterLegacies(campaignId?: string | null): Promise<CharacterLegacy[]> {
    if (isTauriRuntime()) {
      return invoke<CharacterLegacy[]>('list_character_legacies', {
        campaignId: campaignId ?? null,
      });
    }
    return campaignId
      ? previewStore.legacies.filter((l) => l.source_campaign_id === campaignId)
      : [...previewStore.legacies];
  },

  async exportCampaignBundle(request: ExportBundleRequest): Promise<ExportBundleResponse> {
    if (isTauriRuntime()) {
      return invoke<ExportBundleResponse>('export_campaign_bundle_cmd', { request });
    }
    const data = previewStore.campaigns.get(request.campaign_id);
    if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    const bundleJson = JSON.stringify(
      {
        bundle_version: 1,
        exported_at: nowSec(),
        campaign_id: request.campaign_id,
        events: data.events,
        codex: data.codex,
      },
      null,
      2,
    );
    return { campaign_id: request.campaign_id, bundle_json: bundleJson, written_path: null };
  },

  async importCampaignBundle(request: ImportBundleRequest): Promise<ImportBundleResponse> {
    if (isTauriRuntime()) {
      return invoke<ImportBundleResponse>('import_campaign_bundle_cmd', { request });
    }
    if (!request.bundle_json) {
      throw { code: 'invalid_input', message: 'Paste or upload a bundle JSON in preview mode.' };
    }
    const parsed = JSON.parse(request.bundle_json) as {
      campaign_id?: string;
      events?: GameEvent[];
      codex?: CodexEntry[];
    };
    const origId = parsed.campaign_id || uid('camp');
    const targetId =
      request.strategy.mode === 'clone_with_new_id'
        ? request.strategy.new_campaign_id.trim() || uid('camp')
        : origId;
    if (request.strategy.mode === 'fail_if_exists' && previewStore.campaigns.has(targetId)) {
      throw { code: 'campaign_already_exists', message: `Campaign '${targetId}' already exists.` };
    }
    const first = parsed.events?.[0];
    if (!first || first.payload.type !== 'campaign_created') {
      throw { code: 'core_error', message: 'Invalid bundle: missing campaign_created event.' };
    }
    const created = await api.createCampaign({
      campaign_id: targetId,
      title: first.payload.title,
      difficulty: first.payload.difficulty,
      custom_persona: first.payload.persona,
      rng_seed: first.payload.rng_seed,
      initial_scene: first.payload.initial_scene,
      party: first.payload.initial_party.map((p) => ({
        id: p.id,
        name: p.name,
        species: p.species,
        class: p.class,
        background: p.background,
        ability_method: p.ability_method,
        abilities: p.abilities,
        skill_proficiencies: p.skill_proficiencies,
        starting_items: p.inventory,
        equipped_weapon_id: p.equipped_weapon_id,
        equipped_armor_id: p.equipped_armor_id,
        equipped_shield_id: p.equipped_shield_id,
      })),
    });
    return { imported_campaign_id: targetId, campaign_state: created };
  },

  async getHardwareProfileAndModels(
    overrideRamGb?: number | null,
  ): Promise<HardwareRecommendationReport> {
    if (isTauriRuntime()) {
      return invoke<HardwareRecommendationReport>('get_hardware_profile_and_models', {
        overrideRamGb: overrideRamGb ?? null,
      });
    }
    return buildPreviewHardwareReport(overrideRamGb ?? null);
  },

  async downloadMobileModel(
    modelId: string,
    onEvent: (event: ModelDownloadEvent) => void,
  ): Promise<DownloadedModelInfo> {
    if (isTauriRuntime()) {
      const channel = new Channel<ModelDownloadEvent>();
      channel.onmessage = onEvent;
      return invoke<DownloadedModelInfo>('download_mobile_model', {
        modelId,
        onEvent: channel,
      });
    }
    return runPreviewModelDownload(modelId, onEvent);
  },

  async cancelModelDownload(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('cancel_model_download', { modelId });
    }
    const token = previewStore.activeAbort.get(`download:${modelId}`);
    if (token) {
      token.cancelled = true;
      return true;
    }
    return false;
  },

  async deleteMobileModel(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('delete_mobile_model', { modelId });
    }
    const existed = previewStore.modelDownloads.delete(modelId);
    if (previewStore.settings.model === modelId && previewStore.settings.local_model_path) {
      previewStore.settings.local_model_path = null;
    }
    return existed;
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
    const spec = findPreviewModel(modelId);
    if (!spec) throw { code: 'model_not_found', message: `Model '${modelId}' not found.` };
    const dl = previewStore.modelDownloads.get(modelId);
    if (!dl || dl.status !== 'installed') {
      throw { code: 'config_error', message: `Download '${spec.name}' before activating it.` };
    }
    previewStore.settings.local_model_path = `virtual://models/${spec.filename}`;
    previewStore.settings.model = spec.id;
    previewStore.settings.provider_kind = providerKind ?? 'local_llama_cpp';
    return buildPreviewSettings();
  },

  async getLocalImageModelsStatus(overrideRamGb?: number | null): Promise<LocalImageModelsReport> {
    if (isTauriRuntime()) {
      return invoke<LocalImageModelsReport>('get_local_image_models_status', {
        overrideRamGb: overrideRamGb ?? null,
      });
    }
    return buildPreviewLocalImageModelsReport(overrideRamGb ?? null);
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
    return runPreviewImageModelDownload(modelId, onEvent);
  },

  async cancelLocalImageModelDownload(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('cancel_local_image_model_download', { modelId });
    }
    const token = previewStore.activeAbort.get(`download_img:${modelId}`);
    if (token) {
      token.cancelled = true;
      return true;
    }
    return false;
  },

  async deleteLocalImageModel(modelId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('delete_local_image_model', { modelId });
    }
    const spec = PREVIEW_IMAGE_MODELS.find((m) => m.id === modelId);
    const existed = previewStore.modelDownloads.delete(`img:${modelId}`);
    if (spec) {
      const virtualPath = `virtual://models/${spec.filename}`;
      if (previewStore.settings.image_art.local_model_path === virtualPath) {
        previewStore.settings.image_art.local_model_path = null;
      }
      if (previewStore.settings.image_art.local_taesd_path === virtualPath) {
        previewStore.settings.image_art.local_taesd_path = null;
      }
    }
    return existed;
  },

  async activateLocalImageModel(modelId: string): Promise<PublicSettingsView> {
    if (isTauriRuntime()) {
      return invoke<PublicSettingsView>('activate_local_image_model', { modelId });
    }
    const spec = PREVIEW_IMAGE_MODELS.find((m) => m.id === modelId);
    if (!spec) throw { code: 'model_not_found', message: `Image model '${modelId}' not found.` };
    const dl = previewStore.modelDownloads.get(`img:${modelId}`);
    if (!dl || dl.status !== 'installed') {
      throw { code: 'config_error', message: `Download '${spec.name}' before activating it.` };
    }
    const virtualPath = `virtual://models/${spec.filename}`;
    if (spec.kind === 'checkpoint') {
      previewStore.settings.image_art.enabled = true;
      previewStore.settings.image_art.provider_kind = 'local_on_device';
      previewStore.settings.image_art.local_model_path = virtualPath;
      previewStore.settings.image_art.model = spec.id;
      previewStore.settings.image_art.width = spec.recommended_width;
      previewStore.settings.image_art.height = spec.recommended_height;
      previewStore.settings.image_art.steps = spec.recommended_steps;
      previewStore.settings.image_art.cfg_scale = spec.recommended_cfg_scale;
    } else {
      previewStore.settings.image_art.local_taesd_path = virtualPath;
    }
    return buildPreviewSettings();
  },

  // ==========================================================================
  // Milestone 6C/6D: Zero-Relay P2P Multiplayer Commands
  // ==========================================================================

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
    previewStore.multiplayerListeners.add(onEvent);
    return structuredClone(previewStore.multiplayer);
  },

  async getMultiplayerStatus(): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('get_multiplayer_status');
    }
    return structuredClone(previewStore.multiplayer);
  },

  async getGuestCampaignSnapshot(): Promise<GuestCampaignSnapshot | null> {
    if (isTauriRuntime()) {
      return invoke<GuestCampaignSnapshot | null>('get_guest_campaign_snapshot');
    }
    if (previewStore.multiplayer.role !== 'guest' || !previewStore.multiplayer.campaign_id) {
      return null;
    }
    const camp = previewStore.campaigns.get(previewStore.multiplayer.campaign_id);
    if (!camp) return null;
    return {
      state: structuredClone(camp.state),
      active_events: resolveActiveTimeline(camp.events),
      last_synced_seq: camp.state.last_active_seq,
    };
  },

  async runNatDiagnostics(): Promise<NatDiagnosticReport> {
    if (isTauriRuntime()) {
      return invoke<NatDiagnosticReport>('run_nat_diagnostics');
    }
    await delay(280);
    const configuredRelay = previewStore.settings.multiplayer.relay_url.trim() || null;
    const report: NatDiagnosticReport = {
      nat_type: { kind: 'endpoint_independent_cone' },
      local_port: 49152,
      has_global_ipv6: true,
      port_mapping: null,
      external_addr: '203.0.113.42:49152',
      stun_observations: ['203.0.113.42:49152'],
      candidates: [
        { addr: '192.168.1.44:49152', kind: 'lan_v4' },
        { addr: '[2001:db8::44]:49152', kind: 'global_v6' },
        { addr: '203.0.113.42:49152', kind: 'stun_reflexive' },
      ],
      relay_url: configuredRelay,
      relay_connected: configuredRelay !== null,
    };
    previewStore.multiplayer.nat_report = report;
    emitPreviewMultiplayer({ event: 'natUpdated', data: { report } });
    return report;
  },

  async discoverLanHosts(scanMs?: number | null): Promise<LanDiscoveredHost[]> {
    if (isTauriRuntime()) {
      return invoke<LanDiscoveredHost[]>('discover_lan_hosts', { scanMs: scanMs ?? null });
    }
    await delay(400);
    return [];
  },

  async hostCampaign(request: HostCampaignRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('host_campaign', { request });
    }
    const camp = previewStore.campaigns.get(request.campaign_id);
    if (!camp) throw { code: 'campaign_not_found', message: 'Campaign not found' };
    const hostChar =
      camp.state.party.find((p) => p.id === request.host_character_id) ?? camp.state.party[0];
    const displayName =
      request.display_name?.trim() || previewStore.settings.multiplayer.display_name || 'Host';
    const natReport = await api.runNatDiagnostics();
    const roomCode = `FORGE-${Math.random().toString(36).slice(2, 6).toUpperCase()}-${Math.random().toString(36).slice(2, 6).toUpperCase()}`;
    previewStore.multiplayer = {
      ...previewStore.multiplayer,
      role: 'host',
      display_name: displayName,
      campaign_id: camp.state.campaign_id,
      campaign_title: camp.state.title,
      room_code: roomCode,
      offline_offer_token: `FF1-OFFER:PREVIEW_${btoa(camp.state.title).replace(/=+$/g, '')}`,
      host_peer_id: previewStore.multiplayer.local_peer_id,
      host_listen_addr: '192.168.1.44:49152',
      assigned_character_id: hostChar?.id ?? null,
      turn_input_mode:
        camp.state.mode.mode === 'combat' ? 'combat_strict_initiative' : 'exploration_gather',
      active_combatant_id:
        camp.state.mode.mode === 'combat'
          ? (camp.state.mode.combatants[camp.state.mode.turn_index]?.id ?? null)
          : null,
      current_turn_index: camp.state.turn_index,
      last_synced_seq: camp.state.last_active_seq,
      max_party_size: request.max_party_size ?? previewStore.settings.multiplayer.max_party_size,
      roster: [
        {
          peer_id: previewStore.multiplayer.local_peer_id,
          display_name: displayName,
          character_id: hostChar?.id ?? null,
          character_name: hostChar?.name ?? null,
          is_host: true,
          connected: true,
          ready: false,
          ping_ms: 0,
        },
      ],
      pending_intents: [],
      party_chat: [],
      nat_report: natReport,
      relay_url: natReport.relay_url ?? null,
      connected_nostr_relays:
        request.enable_nostr === false ? [] : [...previewStore.settings.multiplayer.nostr_relays],
      lan_advertising: request.enable_lan_mdns !== false,
    };
    emitPreviewMultiplayer({
      event: 'sessionStarted',
      data: { status: structuredClone(previewStore.multiplayer) },
    });
    return structuredClone(previewStore.multiplayer);
  },

  async joinCampaignByRoomCode(request: JoinRoomCodeRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('join_campaign_by_room_code', { request });
    }
    throw {
      code: 'multiplayer_error',
      message: `Room Code P2P QUIC join (${request.room_code}) requires the Tauri desktop/mobile runtime.`,
    };
  },

  async createOfflineJoinAnswer(
    request: OfflineJoinInitRequest,
  ): Promise<OfflineJoinPendingResponse> {
    if (isTauriRuntime()) {
      return invoke<OfflineJoinPendingResponse>('create_offline_join_answer', { request });
    }
    const natReport = await api.runNatDiagnostics();
    return {
      answer_token: `FF1-ANS:PREVIEW_${Date.now().toString(36).toUpperCase()}`,
      campaign_title: 'Preview Table',
      host_display_name: 'Host',
      host_peer_id: 'HOST7K9M2X4N8Q1R',
      nat_report: natReport,
    };
  },

  async acceptOfflineGuestAnswer(answerToken: string): Promise<OfflineGuestAuthorized> {
    if (isTauriRuntime()) {
      return invoke<OfflineGuestAuthorized>('accept_offline_guest_answer', { answerToken });
    }
    await delay(200);
    return {
      guest_peer_id: 'PRVW9G4T2K7M1X8P',
      guest_display_name: 'Preview Guest',
      relay_url: previewStore.settings.multiplayer.relay_url.trim() || null,
    };
  },

  async completeOfflineJoin(
    request: CompleteOfflineJoinRequest,
  ): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('complete_offline_join', { request });
    }
    throw {
      code: 'multiplayer_error',
      message: 'Offline P2P QUIC join requires the Tauri desktop/mobile runtime.',
    };
  },

  async joinCampaignDirect(request: DirectJoinRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('join_campaign_direct', { request });
    }
    throw {
      code: 'multiplayer_error',
      message: `Direct QUIC join (${request.host_addr}) requires the Tauri desktop/mobile runtime.`,
    };
  },

  async reconnectMultiplayerSession(): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('reconnect_multiplayer_session');
    }
    throw {
      code: 'multiplayer_error',
      message: 'Session reconnect requires the Tauri desktop/mobile runtime.',
    };
  },

  async leaveMultiplayerSession(reason?: string | null): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('leave_multiplayer_session', {
        reason: reason ?? null,
      });
    }
    previewStore.multiplayer = {
      ...previewStore.multiplayer,
      role: 'offline',
      campaign_id: null,
      campaign_title: null,
      room_code: null,
      offline_offer_token: null,
      host_peer_id: null,
      host_listen_addr: null,
      assigned_character_id: null,
      roster: [],
      pending_intents: [],
      party_chat: [],
      connected_nostr_relays: [],
      lan_advertising: false,
    };
    emitPreviewMultiplayer({
      event: 'sessionClosed',
      data: { reason: reason ?? 'Left session' },
    });
    return structuredClone(previewStore.multiplayer);
  },

  async submitPartyIntent(request: SubmitPartyIntentRequest): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('submit_party_intent', { request });
    }
    const mp = previewStore.multiplayer;
    if (mp.role === 'offline') {
      throw { code: 'not_in_multiplayer_session', message: 'Not in a multiplayer session.' };
    }
    const charId = request.character_id ?? mp.assigned_character_id ?? 'pc_1';
    const me = mp.roster.find((p) => p.peer_id === mp.local_peer_id);
    const entry = {
      peer_id: mp.local_peer_id,
      character_id: charId,
      character_name: me?.character_name ?? 'Hero',
      intent_text: request.intent_text.trim(),
      ready: request.ready ?? true,
      submitted_at_epoch_s: nowSec(),
    };
    mp.pending_intents = [
      ...mp.pending_intents.filter((i) => i.peer_id !== mp.local_peer_id),
      entry,
    ];
    if (me && request.ready !== undefined && request.ready !== null) {
      me.ready = request.ready;
    }
    emitPreviewMultiplayer({
      event: 'intentQueueUpdated',
      data: {
        turn_index: mp.current_turn_index,
        mode: mp.turn_input_mode,
        intents: structuredClone(mp.pending_intents),
        active_combatant_id: mp.active_combatant_id,
      },
    });
    emitPreviewMultiplayer({
      event: 'rosterUpdated',
      data: { roster: structuredClone(mp.roster) },
    });
    return structuredClone(mp);
  },

  async setPartyReady(ready: boolean): Promise<MultiplayerStatusSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MultiplayerStatusSnapshot>('set_party_ready', { ready });
    }
    const mp = previewStore.multiplayer;
    const me = mp.roster.find((p) => p.peer_id === mp.local_peer_id);
    if (me) me.ready = ready;
    for (const intent of mp.pending_intents) {
      if (intent.peer_id === mp.local_peer_id) intent.ready = ready;
    }
    emitPreviewMultiplayer({
      event: 'rosterUpdated',
      data: { roster: structuredClone(mp.roster) },
    });
    emitPreviewMultiplayer({
      event: 'intentQueueUpdated',
      data: {
        turn_index: mp.current_turn_index,
        mode: mp.turn_input_mode,
        intents: structuredClone(mp.pending_intents),
        active_combatant_id: mp.active_combatant_id,
      },
    });
    return structuredClone(mp);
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
    const mp = previewStore.multiplayer;
    if (mp.role !== 'host' || !mp.campaign_id) {
      throw { code: 'host_only', message: 'Only Host can trigger party turns.' };
    }
    const combined =
      mp.pending_intents.length > 0
        ? mp.pending_intents.map((i) => `${i.character_name}: ${i.intent_text}`).join('\n')
        : request.fallback_host_intent?.trim() || 'Continue the adventure.';
    mp.pending_intents = [];
    for (const p of mp.roster) p.ready = false;
    emitPreviewMultiplayer({
      event: 'intentQueueUpdated',
      data: {
        turn_index: mp.current_turn_index,
        mode: mp.turn_input_mode,
        intents: [],
        active_combatant_id: mp.active_combatant_id,
      },
    });
    emitPreviewMultiplayer({
      event: 'rosterUpdated',
      data: { roster: structuredClone(mp.roster) },
    });
    return runPreviewTurn(
      {
        campaign_id: mp.campaign_id,
        player_input: combined,
        active_character_id: mp.assigned_character_id,
        continuity_chronicle_id: request.continuity_chronicle_id,
        dynamic_tone_cue: request.dynamic_tone_cue,
      },
      false,
      onEvent,
    );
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
    const mp = previewStore.multiplayer;
    if (mp.role !== 'host' || !mp.campaign_id) {
      throw { code: 'host_only', message: 'Only Host can override combat turns.' };
    }
    const camp = previewStore.campaigns.get(mp.campaign_id);
    if (!camp) throw { code: 'campaign_not_found', message: 'Campaign not found.' };
    const skipped = mp.active_combatant_id ?? 'active_combatant';
    emitPreviewMultiplayer({
      event: 'hostOverrideNotice',
      data: {
        skipped_character_id: skipped,
        reason: request.reason || 'Host override',
      },
    });
    if (request.skip_turn || !request.override_intent?.trim()) {
      const state = await api.advanceCombatTurn(mp.campaign_id);
      return { skipped_character_id: skipped, campaign_state: state, committed_turn: null };
    }
    const committed = await runPreviewTurn(
      {
        campaign_id: mp.campaign_id,
        player_input: request.override_intent.trim(),
        active_character_id: skipped,
        continuity_chronicle_id: request.continuity_chronicle_id,
        dynamic_tone_cue: request.dynamic_tone_cue,
      },
      false,
      onEvent,
    );
    return {
      skipped_character_id: skipped,
      campaign_state: committed.campaign_state,
      committed_turn: committed,
    };
  },

  async sendPartyChat(request: SendPartyChatRequest): Promise<PartyChatMessage> {
    if (isTauriRuntime()) {
      return invoke<PartyChatMessage>('send_party_chat', { request });
    }
    const mp = previewStore.multiplayer;
    const me = mp.roster.find((p) => p.peer_id === mp.local_peer_id);
    const msg: PartyChatMessage = {
      message_id: uid('chat'),
      sender_peer_id: mp.local_peer_id,
      sender_name: mp.display_name,
      character_name: me?.character_name ?? null,
      text: request.text.trim(),
      in_character: Boolean(request.in_character),
      timestamp_epoch_s: nowSec(),
    };
    mp.party_chat = [...mp.party_chat.slice(-199), msg];
    emitPreviewMultiplayer({ event: 'partyChatReceived', data: { message: msg } });
    return msg;
  },

  async guestRequestManualRoll(request: GuestManualRollRequest): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('guest_request_manual_roll', { request });
    }
    return true;
  },

  async guestRequestRest(request: GuestRestRequest): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('guest_request_rest', { request });
    }
    return true;
  },

  async guestRequestLevelUp(request: GuestLevelUpRequest): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>('guest_request_level_up', { request });
    }
    return true;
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
    previewStore.multiplayer.roster = previewStore.multiplayer.roster.filter(
      (p) => p.peer_id !== peerId,
    );
    emitPreviewMultiplayer({
      event: 'rosterUpdated',
      data: { roster: structuredClone(previewStore.multiplayer.roster) },
    });
    return structuredClone(previewStore.multiplayer);
  },
};

function emitPreviewMultiplayer(ev: MultiplayerEvent): void {
  for (const listener of previewStore.multiplayerListeners) {
    listener(ev);
  }
}

async function runPreviewTurn(
  request: SubmitTurnRequest,
  isRegenerate: boolean,
  onEvent: (event: TurnStreamEvent) => void,
): Promise<CommittedTurnResponse> {
  const data = previewStore.campaigns.get(request.campaign_id);
  if (!data) throw { code: 'campaign_not_found', message: 'Campaign not found' };
  const token = { cancelled: false };
  previewStore.activeAbort.set(request.campaign_id, token);

  const nextTurn = data.state.turn_index + 1;
  onEvent({
    event: 'started',
    data: { campaign_id: request.campaign_id, turn_index: nextTurn, is_regenerate: isRegenerate },
  });

  const chunks = [
    'Lantern light shivers across the rough-hewn timber as you act on your resolve. ',
    `("${request.player_input.trim()}") `,
    'A hushed murmur passes through the shadows—iron scrapes softly against stone just beyond the threshold, and the air smells of rain and old cedar. ',
    'Whatever waits ahead has noticed your approach, leaving you a heartbeat to seize the initiative.',
  ];

  let narrative = '';
  try {
    for (const chunk of chunks) {
      await delay(140);
      if (token.cancelled) {
        const partialUsage: UsageStats = {
          prompt_tokens: 180,
          completion_tokens: Math.ceil(narrative.length / 4),
          total_tokens: 180 + Math.ceil(narrative.length / 4),
          estimated_cost_usd: 0,
          usage_estimated: true,
        };
        onEvent({
          event: 'cancelled',
          data: { partial_narrative: narrative, usage: partialUsage },
        });
        throw { code: 'cancelled', message: 'Generation cancelled.' };
      }
      narrative += chunk;
      onEvent({ event: 'narrativeDelta', data: { text: chunk } });
    }

    const statePayload = {
      scene: data.state.current_scene,
      pending_roll: { stat: 'perception', dc: 12, reason: 'Spot movement in the gloom' },
      quick_actions: [
        'Press forward with weapon ready',
        'Call out into the shadows',
        'Slip into cover and listen closely',
      ],
      tool_calls: [],
      codex_updates: [],
      audio_cue: 'door_creak' as const,
      image_prompt: null,
    };

    const nextSeq = (data.events[data.events.length - 1]?.seq ?? 0) + 1;
    data.events.push({
      id: previewStore.seqCounter++,
      campaign_id: request.campaign_id,
      seq: nextSeq,
      turn_index: nextTurn,
      timestamp_epoch_s: nowSec(),
      event_type: 'turn_narrative',
      payload: {
        type: 'turn_narrative',
        player_intent: request.player_input.trim(),
        narrative,
        scene: statePayload.scene,
        audio_cue: statePayload.audio_cue,
        quick_actions: statePayload.quick_actions,
      },
      narrative_text: narrative,
    });
    data.state.turn_index = nextTurn;
    data.state.last_active_seq = nextSeq;
    data.state.last_quick_actions = statePayload.quick_actions;
    data.updatedAt = nowSec();

    const turnUsage: UsageStats = {
      prompt_tokens: 340,
      completion_tokens: 95,
      total_tokens: 435,
      estimated_cost_usd: previewStore.settings.pricing
        ? (340 / 1_000_000) * previewStore.settings.pricing.input_usd_per_million +
          (95 / 1_000_000) * previewStore.settings.pricing.output_usd_per_million
        : null,
      usage_estimated: true,
    };
    data.usage.prompt_tokens += turnUsage.prompt_tokens;
    data.usage.completion_tokens += turnUsage.completion_tokens;
    data.usage.total_tokens += turnUsage.total_tokens;
    data.usage.usage_estimated = true;
    if (turnUsage.estimated_cost_usd !== null) {
      data.usage.estimated_cost_usd =
        (data.usage.estimated_cost_usd ?? 0) + turnUsage.estimated_cost_usd;
    }

    const response: CommittedTurnResponse = {
      campaign_state: structuredClone(data.state),
      turn_index: nextTurn,
      narrative,
      state_payload: statePayload,
      parse_status: { kind: 'parsed' },
      repair_attempted: false,
      adjudication: {
        engine_events: ['Preview turn committed (connect Tauri backend for live LLM & rules).'],
        rejected_tool_calls: [],
        committed_event_count: 1,
        codex_updated_count: 0,
      },
      turn_usage: turnUsage,
      session_usage: { ...data.usage },
    };

    onEvent({
      event: 'adjudicated',
      data: {
        engine_events: response.adjudication.engine_events,
        rejected_tool_calls: [],
      },
    });
    onEvent({ event: 'completed', data: response });
    return response;
  } finally {
    previewStore.activeAbort.delete(request.campaign_id);
  }
}

function previewArtKey(request: SceneArtRequest): string {
  const s = request.scene;
  const raw = `${s.biome}|${s.time_of_day}|${s.weather}|${s.lighting}|${s.mood}|${(request.custom_prompt ?? '').trim().toLowerCase()}`;
  let h = 2166136261;
  for (let i = 0; i < raw.length; i++) {
    h ^= raw.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return `preview_${(h >>> 0).toString(16).padStart(8, '0')}`;
}

function renderPreviewArtDataUrl(biome: string, customPrompt: string | null): string {
  const label = (customPrompt || biome).slice(0, 44).replace(/[<>&"]/g, '');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="768" height="448" viewBox="0 0 768 448">
    <defs>
      <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#1e1b2e"/>
        <stop offset="50%" stop-color="#3a2335"/>
        <stop offset="100%" stop-color="#14111a"/>
      </linearGradient>
    </defs>
    <rect width="768" height="448" fill="url(#g)"/>
    <circle cx="590" cy="110" r="68" fill="#f59e0b" opacity="0.22"/>
    <path d="M0 320 L180 210 L350 285 L540 185 L768 295 L768 448 L0 448 Z" fill="#120f19" opacity="0.88"/>
    <text x="384" y="390" fill="#f5ebd6" font-family="Georgia,serif" font-size="22" text-anchor="middle" opacity="0.85">Preview AI Plate: ${label}</text>
  </svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

// ============================================================================
// Milestone 5 Browser Preview Fallback (mirrors src-tauri/assets/mobile_models.json)
// ============================================================================

const PREVIEW_MODEL_TIERS: Array<{
  id: string;
  label: string;
  min_ram_gb: number;
  recommended_ram_budget_pct: number;
  complexity_note: string;
  models: MobileModelSpec[];
}> = [
  {
    id: 'flagship',
    label: 'Flagship (12GB+ RAM)',
    min_ram_gb: 12,
    recommended_ram_budget_pct: 48,
    complexity_note:
      'Supports full 5-layer prompts, Codex lookups, and multi-step tool calls smoothly.',
    models: [
      {
        id: 'qwen3_5_9b_q4km',
        rank: 1,
        name: 'Qwen 3.5 9B (Q4_K_M)',
        repo: 'unsloth/Qwen3.5-9B-GGUF',
        filename: 'Qwen3.5-9B-Q4_K_M.gguf',
        download_url: 'https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 5700,
        min_free_disk_mb: 6500,
        recommended_ctx: 8192,
        sha256: null,
        verify_from_hf_api: true,
        strengths:
          'Top structured JSON adherence and long-form RPG storytelling on 12GB–16GB flagships.',
      },
      {
        id: 'qwen3_8b_q4km',
        rank: 2,
        name: 'Qwen 3 8B (Q4_K_M)',
        repo: 'Qwen/Qwen3-8B-GGUF',
        filename: 'Qwen3-8B-Q4_K_M.gguf',
        download_url: 'https://huggingface.co/Qwen/Qwen3-8B-GGUF/resolve/main/Qwen3-8B-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 5030,
        min_free_disk_mb: 5800,
        recommended_ctx: 8192,
        sha256: null,
        verify_from_hf_api: true,
        strengths:
          'Official Qwen release; reliable non-thinking fast mode with strong JSON compliance.',
      },
      {
        id: 'llama3_1_8b_q4km',
        rank: 3,
        name: 'Llama 3.1 8B Instruct (Q4_K_M)',
        repo: 'bartowski/Meta-Llama-3.1-8B-Instruct-GGUF',
        filename: 'Meta-Llama-3.1-8B-Instruct-Q4_K_M.gguf',
        download_url:
          'https://huggingface.co/bartowski/Meta-Llama-3.1-8B-Instruct-GGUF/resolve/main/Meta-Llama-3.1-8B-Instruct-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 4920,
        min_free_disk_mb: 5700,
        recommended_ctx: 8192,
        sha256: null,
        verify_from_hf_api: true,
        strengths: 'Strong classic fantasy prose voice and broad mobile GPU/Metal compatibility.',
      },
    ],
  },
  {
    id: 'mid_range',
    label: 'Mid-Range (8GB RAM)',
    min_ram_gb: 8,
    recommended_ram_budget_pct: 45,
    complexity_note:
      'Best paired with Concise or Balanced DM Personas and a 4K–6K context window.',
    models: [
      {
        id: 'qwen3_5_4b_q4km',
        rank: 1,
        name: 'Qwen 3.5 4B (Q4_K_M)',
        repo: 'unsloth/Qwen3.5-4B-GGUF',
        filename: 'Qwen3.5-4B-Q4_K_M.gguf',
        download_url: 'https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 2650,
        min_free_disk_mb: 3400,
        recommended_ctx: 6144,
        sha256: null,
        verify_from_hf_api: true,
        strengths:
          'Best balance of speed, low RAM footprint, and strict delimiter/JSON reliability.',
      },
      {
        id: 'gemma4_e2b_q4km',
        rank: 2,
        name: 'Gemma 4 E2B IT (Q4_K_M)',
        repo: 'unsloth/gemma-4-E2B-it-GGUF',
        filename: 'gemma-4-E2B-it-Q4_K_M.gguf',
        download_url:
          'https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/main/gemma-4-E2B-it-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 3110,
        min_free_disk_mb: 3900,
        recommended_ctx: 6144,
        sha256: '740185b21d22ceb83a11c3aa62ad5842ef32c70f6096d756bbee85a1e4ec34b8',
        verify_from_hf_api: false,
        strengths:
          'Built for edge devices with expressive narrative prose and fast token generation.',
      },
      {
        id: 'phi4_mini_q4km',
        rank: 3,
        name: 'Phi-4 Mini Instruct 3.8B (Q4_K_M)',
        repo: 'unsloth/Phi-4-mini-instruct-GGUF',
        filename: 'Phi-4-mini-instruct-Q4_K_M.gguf',
        download_url:
          'https://huggingface.co/unsloth/Phi-4-mini-instruct-GGUF/resolve/main/Phi-4-mini-instruct-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 2490,
        min_free_disk_mb: 3200,
        recommended_ctx: 4096,
        sha256: null,
        verify_from_hf_api: true,
        strengths:
          'Strong logic and schema discipline for structured RPG tool calls in a compact footprint.',
      },
    ],
  },
  {
    id: 'entry',
    label: 'Entry (6GB RAM)',
    min_ram_gb: 6,
    recommended_ram_budget_pct: 40,
    complexity_note:
      'Use Concise DM Personas and shorter rolling summaries. Complex multi-NPC scenes may fall back to narrative-only mode.',
    models: [
      {
        id: 'qwen3_5_2b_q4km',
        rank: 1,
        name: 'Qwen 3.5 2B (Q4_K_M)',
        repo: 'unsloth/Qwen3.5-2B-GGUF',
        filename: 'Qwen3.5-2B-Q4_K_M.gguf',
        download_url: 'https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/main/Qwen3.5-2B-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 1280,
        min_free_disk_mb: 1900,
        recommended_ctx: 4096,
        sha256: null,
        verify_from_hf_api: true,
        strengths: 'Strongest tiny model for staying on-rails with ---STATE_JSON--- on 6GB phones.',
      },
      {
        id: 'gemma3_1b_q4km',
        rank: 2,
        name: 'Gemma 3 1B IT (Q4_K_M)',
        repo: 'unsloth/gemma-3-1b-it-GGUF',
        filename: 'gemma-3-1b-it-Q4_K_M.gguf',
        download_url:
          'https://huggingface.co/unsloth/gemma-3-1b-it-GGUF/resolve/main/gemma-3-1b-it-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 806,
        min_free_disk_mb: 1400,
        recommended_ctx: 4096,
        sha256: '8270790f3ab69fdfe860b7b64008d9a19986d8df7e407bb018184caa08798ebd',
        verify_from_hf_api: false,
        strengths:
          'Ultra-lightweight and fast; leaves generous memory headroom on budget Android phones.',
      },
      {
        id: 'llama3_2_1b_q4km',
        rank: 3,
        name: 'Llama 3.2 1B Instruct (Q4_K_M)',
        repo: 'bartowski/Llama-3.2-1B-Instruct-GGUF',
        filename: 'Llama-3.2-1B-Instruct-Q4_K_M.gguf',
        download_url:
          'https://huggingface.co/bartowski/Llama-3.2-1B-Instruct-GGUF/resolve/main/Llama-3.2-1B-Instruct-Q4_K_M.gguf',
        format: 'gguf',
        quantization: 'Q4_K_M',
        runtime: 'llama_cpp',
        approx_size_mb: 808,
        min_free_disk_mb: 1400,
        recommended_ctx: 4096,
        sha256: '6f85a640a97cf2bf5b8e764087b1e83da0fdb51d7c9fab7d0fece9385611df83',
        verify_from_hf_api: false,
        strengths:
          'Proven mobile fallback with fast CPU inference when GPU/NPU acceleration is unavailable.',
      },
    ],
  },
];

function findPreviewModel(modelId: string): MobileModelSpec | null {
  for (const t of PREVIEW_MODEL_TIERS) {
    const found = t.models.find((m) => m.id === modelId);
    if (found) return found;
  }
  return null;
}

function buildPreviewHardwareReport(overrideRamGb: number | null): HardwareRecommendationReport {
  const navMemGb =
    typeof navigator !== 'undefined' && 'deviceMemory' in navigator
      ? Number((navigator as Navigator & { deviceMemory?: number }).deviceMemory || 8)
      : 8;
  const effectiveGb = overrideRamGb && overrideRamGb > 0 ? overrideRamGb : navMemGb;
  const totalRamMb = effectiveGb * 1024;
  const detectedTierId =
    totalRamMb >= 11200
      ? 'flagship'
      : totalRamMb >= 7200
        ? 'mid_range'
        : totalRamMb >= 5300
          ? 'entry'
          : 'constrained';
  const targetTierId = detectedTierId === 'constrained' ? 'entry' : detectedTierId;
  const recTier = PREVIEW_MODEL_TIERS.find((t) => t.id === targetTierId) ?? PREVIEW_MODEL_TIERS[2];
  const freeDiskMb = 32768;

  const allTiers = PREVIEW_MODEL_TIERS.map((tier) => {
    const ramBudgetMb = Math.floor((totalRamMb * tier.recommended_ram_budget_pct) / 100);
    return {
      id: tier.id,
      label: tier.label,
      min_ram_gb: tier.min_ram_gb,
      recommended_ram_budget_pct: tier.recommended_ram_budget_pct,
      complexity_note: tier.complexity_note,
      is_recommended_for_device: tier.id === recTier.id,
      models: tier.models.map((spec) => {
        const dl = previewStore.modelDownloads.get(spec.id);
        let install_status: ModelInstallStatus = { status: 'not_downloaded' };
        if (dl?.status === 'installed') {
          install_status = {
            status: 'installed',
            file_path: `virtual://models/${spec.filename}`,
            file_size_bytes: dl.totalBytes,
            verified_sha256: dl.sha256 ?? spec.sha256,
            verified: true,
          };
        } else if (dl?.status === 'partial') {
          install_status = {
            status: 'partial',
            downloaded_bytes: dl.downloadedBytes,
            total_bytes: dl.totalBytes,
          };
        }
        return {
          spec,
          tier_id: tier.id,
          fits_ram: spec.approx_size_mb <= Math.max(1200, ramBudgetMb),
          fits_disk: freeDiskMb >= spec.min_free_disk_mb,
          install_status,
          is_active_local_model:
            previewStore.settings.local_model_path === `virtual://models/${spec.filename}`,
        };
      }),
    };
  });

  const recView = allTiers.find((t) => t.id === recTier.id) ?? allTiers[0];
  return {
    hardware: {
      platform: 'browser_preview',
      arch: 'wasm/js',
      is_mobile: false,
      soc_or_cpu: 'Browser Preview Sandbox',
      cpu_cores: typeof navigator !== 'undefined' ? navigator.hardwareConcurrency || 4 : 4,
      total_ram_mb: totalRamMb,
      available_ram_mb: Math.floor(totalRamMb * 0.6),
      free_disk_mb: freeDiskMb,
      total_disk_mb: 128000,
      models_dir: '(browser preview virtual models)',
      recommended_accelerator: 'vulkan',
      os_version: 'Browser Preview',
      low_memory_device: detectedTierId === 'constrained',
      detected_tier_id: detectedTierId,
      ram_overridden: Boolean(overrideRamGb && overrideRamGb > 0),
    },
    catalog_version: 1,
    catalog_updated_at: '2026-12-29',
    catalog_notes: 'Curated Top 3 on-device RPG models per RAM tier.',
    recommended_tier_id: recTier.id,
    recommended_tier_label: recTier.label,
    complexity_note: recTier.complexity_note,
    low_ram_warning:
      detectedTierId === 'constrained'
        ? `Detected ${effectiveGb.toFixed(1)} GB RAM (below 6 GB minimum). Showing Entry-tier models — Cloud BYOK or Ollama is recommended.`
        : null,
    recommended_models: recView.models.slice(0, 3),
    all_tiers: allTiers,
  };
}

async function runPreviewModelDownload(
  modelId: string,
  onEvent: (event: ModelDownloadEvent) => void,
): Promise<DownloadedModelInfo> {
  const spec = findPreviewModel(modelId);
  if (!spec) throw { code: 'model_not_found', message: `Model '${modelId}' not found.` };
  const totalBytes = spec.approx_size_mb * 1024 * 1024;
  const existing = previewStore.modelDownloads.get(modelId);
  let downloaded = existing?.status === 'partial' ? existing.downloadedBytes : 0;
  const resumedFrom = downloaded;
  const streamKey = `download:${modelId}`;
  const token = { cancelled: false };
  previewStore.activeAbort.set(streamKey, token);

  try {
    onEvent({
      event: 'started',
      data: {
        model_id: spec.id,
        filename: spec.filename,
        resumed_from_bytes: resumedFrom,
        total_bytes: totalBytes,
        expected_sha256: spec.sha256,
      },
    });
    const stepBytes = Math.ceil(totalBytes / 8);
    while (downloaded < totalBytes) {
      await delay(140);
      if (token.cancelled) {
        previewStore.modelDownloads.set(modelId, {
          status: 'partial',
          downloadedBytes: downloaded,
          totalBytes,
        });
        onEvent({
          event: 'paused',
          data: { model_id: spec.id, downloaded_bytes: downloaded, total_bytes: totalBytes },
        });
        throw { code: 'cancelled', message: 'Download paused by user.' };
      }
      downloaded = Math.min(totalBytes, downloaded + stepBytes);
      previewStore.modelDownloads.set(modelId, {
        status: 'partial',
        downloadedBytes: downloaded,
        totalBytes,
      });
      onEvent({
        event: 'progress',
        data: {
          model_id: spec.id,
          downloaded_bytes: downloaded,
          total_bytes: totalBytes,
          speed_bytes_per_sec: stepBytes * 7,
          fraction: downloaded / totalBytes,
        },
      });
    }

    onEvent({ event: 'verifying', data: { model_id: spec.id } });
    await delay(220);
    const sha256 =
      spec.sha256 ?? 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855';
    previewStore.modelDownloads.set(modelId, {
      status: 'installed',
      downloadedBytes: totalBytes,
      totalBytes,
      sha256,
    });
    const info: DownloadedModelInfo = {
      model_id: spec.id,
      filename: spec.filename,
      file_path: `virtual://models/${spec.filename}`,
      file_size_bytes: totalBytes,
      sha256,
      verified: true,
      resumed_from_bytes: resumedFrom,
    };
    onEvent({ event: 'completed', data: info });
    return info;
  } finally {
    previewStore.activeAbort.delete(streamKey);
  }
}

const PREVIEW_IMAGE_MODELS: LocalImageModelSpec[] = [
  {
    id: 'sd_turbo_q4_0',
    rank: 1,
    kind: 'checkpoint',
    name: 'SD-Turbo (Q4_0 GGUF)',
    repo: 'samoudi/sd-turbo-gguf',
    filename: 'sd_turbo_q4_0.gguf',
    download_url: 'https://huggingface.co/samoudi/sd-turbo-gguf/resolve/main/sd_turbo_q4_0.gguf',
    format: 'gguf',
    quantization: 'Q4_0',
    runtime: 'stable_diffusion_cpp',
    approx_size_mb: 1763,
    min_free_disk_mb: 2300,
    min_ram_gb: 8,
    recommended_width: 512,
    recommended_height: 384,
    recommended_steps: 4,
    recommended_cfg_scale: 1.0,
    recommended_sampler: 'euler_a',
    sha256: null,
    verify_from_hf_api: true,
    strengths:
      'Fast 1-4 step distilled diffusion checkpoint quantized for mobile RAM (8GB+ recommended); great with TAESD.',
  },
  {
    id: 'sd_turbo_q8_0',
    rank: 2,
    kind: 'checkpoint',
    name: 'SD-Turbo (Q8_0 GGUF)',
    repo: 'samoudi/sd-turbo-gguf',
    filename: 'sd_turbo_q8_0.gguf',
    download_url: 'https://huggingface.co/samoudi/sd-turbo-gguf/resolve/main/sd_turbo_q8_0.gguf',
    format: 'gguf',
    quantization: 'Q8_0',
    runtime: 'stable_diffusion_cpp',
    approx_size_mb: 2050,
    min_free_disk_mb: 2600,
    min_ram_gb: 12,
    recommended_width: 512,
    recommended_height: 384,
    recommended_steps: 4,
    recommended_cfg_scale: 1.0,
    recommended_sampler: 'euler_a',
    sha256: null,
    verify_from_hf_api: true,
    strengths:
      'Higher-fidelity 8-bit SD-Turbo checkpoint for 12GB+ Android flagships and desktop CPUs/GPUs.',
  },
  {
    id: 'taesd_decoder',
    rank: 3,
    kind: 'taesd',
    name: 'TAESD Fast Tiny VAE Decoder',
    repo: 'madebyollin/taesd',
    filename: 'taesd_decoder.safetensors',
    download_url: 'https://huggingface.co/madebyollin/taesd/resolve/main/taesd_decoder.safetensors',
    format: 'safetensors',
    quantization: 'F16',
    runtime: 'stable_diffusion_cpp',
    approx_size_mb: 5,
    min_free_disk_mb: 50,
    min_ram_gb: 6,
    recommended_width: 512,
    recommended_height: 384,
    recommended_steps: 4,
    recommended_cfg_scale: 1.0,
    recommended_sampler: 'euler_a',
    sha256: null,
    verify_from_hf_api: true,
    strengths:
      '5 MB Tiny AutoEncoder that cuts VAE decode RAM and latency dramatically on Android phones.',
  },
];

function buildPreviewLocalImageModelsReport(
  overrideRamGb: number | null,
): LocalImageModelsReport {
  const hwReport = buildPreviewHardwareReport(overrideRamGb);
  const { hardware } = hwReport;
  return {
    runtime: {
      available: true,
      library_name: 'libforge_sd.so',
      library_path: '(browser preview mock runtime)',
      backend_info: 'stable-diffusion.cpp [preview]',
      abi_version: 1,
      hint: 'Browser preview uses simulated offline scene painting. Run on Android/Desktop with libforge_sd bundled for real SD-Turbo inference.',
    },
    hardware,
    catalog_version: 1,
    catalog_updated_at: '2026-12-29',
    catalog_notes:
      'Curated on-device Stable Diffusion checkpoints (GGUF) and optional TAESD fast decoder.',
    ram_guidance:
      hardware.total_ram_mb >= 11200
        ? 'Flagship RAM (12GB+): Supports SD-Turbo Q8_0 or Q4_0 + TAESD smoothly.'
        : hardware.total_ram_mb >= 7200
          ? 'Mid-Range RAM (8GB): Recommended SD-Turbo Q4_0 + TAESD (512x384, 4 steps) with LLM eviction enabled.'
          : 'Tight RAM (<8GB): Local diffusion may trigger Android LMK. Keep LLM eviction & VAE tiling enabled.',
    models: PREVIEW_IMAGE_MODELS.map((spec) => {
      const dl = previewStore.modelDownloads.get(`img:${spec.id}`);
      const virtualPath = `virtual://models/${spec.filename}`;
      let install_status: ModelInstallStatus = { status: 'not_downloaded' };
      if (dl?.status === 'installed') {
        install_status = {
          status: 'installed',
          file_path: virtualPath,
          file_size_bytes: dl.totalBytes,
          verified_sha256: dl.sha256 ?? null,
          verified: true,
        };
      } else if (dl?.status === 'partial') {
        install_status = {
          status: 'partial',
          downloaded_bytes: dl.downloadedBytes,
          total_bytes: dl.totalBytes,
        };
      }
      const is_active =
        spec.kind === 'checkpoint'
          ? previewStore.settings.image_art.local_model_path === virtualPath
          : previewStore.settings.image_art.local_taesd_path === virtualPath;
      return {
        spec,
        fits_ram: hardware.total_ram_mb >= Math.max(0, spec.min_ram_gb * 1024 - 900),
        fits_disk: hardware.free_disk_mb >= spec.min_free_disk_mb,
        install_status,
        is_active,
      };
    }),
  };
}

async function runPreviewImageModelDownload(
  modelId: string,
  onEvent: (event: ModelDownloadEvent) => void,
): Promise<DownloadedModelInfo> {
  const spec = PREVIEW_IMAGE_MODELS.find((m) => m.id === modelId);
  if (!spec) throw { code: 'model_not_found', message: `Image model '${modelId}' not found.` };
  const storeKey = `img:${modelId}`;
  const totalBytes = spec.approx_size_mb * 1024 * 1024;
  const existing = previewStore.modelDownloads.get(storeKey);
  let downloaded = existing?.status === 'partial' ? existing.downloadedBytes : 0;
  const resumedFrom = downloaded;
  const streamKey = `download_img:${modelId}`;
  const token = { cancelled: false };
  previewStore.activeAbort.set(streamKey, token);

  try {
    onEvent({
      event: 'started',
      data: {
        model_id: spec.id,
        filename: spec.filename,
        resumed_from_bytes: resumedFrom,
        total_bytes: totalBytes,
        expected_sha256: spec.sha256,
      },
    });
    const stepBytes = Math.ceil(totalBytes / 6);
    while (downloaded < totalBytes) {
      await delay(120);
      if (token.cancelled) {
        previewStore.modelDownloads.set(storeKey, {
          status: 'partial',
          downloadedBytes: downloaded,
          totalBytes,
        });
        onEvent({
          event: 'paused',
          data: { model_id: spec.id, downloaded_bytes: downloaded, total_bytes: totalBytes },
        });
        throw { code: 'cancelled', message: 'Download paused by user.' };
      }
      downloaded = Math.min(totalBytes, downloaded + stepBytes);
      previewStore.modelDownloads.set(storeKey, {
        status: 'partial',
        downloadedBytes: downloaded,
        totalBytes,
      });
      onEvent({
        event: 'progress',
        data: {
          model_id: spec.id,
          downloaded_bytes: downloaded,
          total_bytes: totalBytes,
          speed_bytes_per_sec: stepBytes * 8,
          fraction: downloaded / totalBytes,
        },
      });
    }
    onEvent({ event: 'verifying', data: { model_id: spec.id } });
    await delay(160);
    const sha256 = 'a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456789abcdef0';
    previewStore.modelDownloads.set(storeKey, {
      status: 'installed',
      downloadedBytes: totalBytes,
      totalBytes,
      sha256,
    });
    const info: DownloadedModelInfo = {
      model_id: spec.id,
      filename: spec.filename,
      file_path: `virtual://models/${spec.filename}`,
      file_size_bytes: totalBytes,
      sha256,
      verified: true,
      resumed_from_bytes: resumedFrom,
    };
    onEvent({ event: 'completed', data: info });
    return info;
  } finally {
    previewStore.activeAbort.delete(streamKey);
  }
}
