import { useCallback, useEffect, useRef, useState } from 'react';
import {
  BookOpen,
  Crown,
  Flame,
  Lock,
  MessageSquare,
  PanelRight,
  Plus,
  ScrollText,
  Settings,
  Smartphone,
  Swords,
  Users,
} from 'lucide-react';
import type {
  ArtBackendStatus,
  AudioSettings,
  CampaignRecord,
  CampaignSnapshotResponse,
  CampaignState,
  CharacterSheet,
  CodexEntry,
  GuestCampaignSnapshot,
  LevelUpReport,
  LevelUpSpec,
  MultiplayerEvent,
  MultiplayerSettings,
  MultiplayerStatusSnapshot,
  PendingRoll,
  PublicSettingsView,
  RollMode,
  SceneArtResponse,
  SceneDescriptor,
  TurnStreamEvent,
  UsageStats,
  WorldChronicle,
} from './types/ipc';
import {
  abilityModifier,
  formatError,
  formatSnakeLabel,
  getClassInfo,
  proficiencyBonus,
} from './lib/srd';
import { api, resolveArtFileUrl } from './lib/tauri';
import {
  getRuntimeLabel,
  supportsNativeLocalModels,
  supportsNativeMultiplayer,
} from './lib/pwa/platform';
import { IosInstallBanner } from './components/pwa/IosInstallBanner';
import { audioEngine } from './lib/audioEngine';
import { PlayView } from './components/play/PlayView';
import { CharacterDrawer } from './components/play/CharacterDrawer';
import { CampaignWizard } from './components/wizard/CampaignWizard';
import { BestiaryForgeTab } from './components/forge/BestiaryForgeTab';
import { ChronicleLegacyTab } from './components/chronicle/ChronicleLegacyTab';
import { LevelUpModal } from './components/modals/LevelUpModal';
import { SettingsModal, type SettingsTab } from './components/settings/SettingsModal';
import { TokenBudgetMeter } from './components/shared/TokenBudgetMeter';
import { AudioControl } from './components/audio/AudioControl';
import type { ActiveDiceRoll } from './components/dice/DiceTray3D';
import { MultiplayerModal } from './components/multiplayer/MultiplayerModal';
import { PartyChatDrawer } from './components/multiplayer/PartyChatDrawer';

type MainTab = 'play' | 'forge' | 'chronicle';

const DEFAULT_AUDIO_SETTINGS: AudioSettings = {
  muted: false,
  master_volume: 0.7,
  ambience_volume: 0.45,
  sfx_volume: 0.8,
  dice_3d_enabled: true,
};

const DEFAULT_MP_SETTINGS: MultiplayerSettings = {
  display_name: 'Adventurer',
  max_party_size: 4,
  enable_lan_mdns: true,
  enable_nostr_signaling: true,
  nostr_relays: ['wss://relay.damus.io', 'wss://nos.lol', 'wss://relay.primal.net'],
  relay_url: 'https://ffrelay.rustedkeyboard.com/',
  auto_sync_scene_art: true,
};

const EMPTY_USAGE: UsageStats = {
  prompt_tokens: 0,
  completion_tokens: 0,
  total_tokens: 0,
  estimated_cost_usd: null,
  usage_estimated: false,
};

function buildGuestCampaignSnapshot(guest: GuestCampaignSnapshot): CampaignSnapshotResponse {
  return {
    state: guest.state,
    events: guest.active_events,
    codex: [],
    tiered_memory: {
      hot_window_turns: 6,
      hot_events: [],
      warm_summaries: [],
      cold_codex: [],
      estimated_tokens: 0,
    },
    session_usage: EMPTY_USAGE,
  };
}

export function App() {
  const [campaigns, setCampaigns] = useState<CampaignRecord[]>([]);
  const [snapshot, setSnapshot] = useState<CampaignSnapshotResponse | null>(null);
  const [chronicles, setChronicles] = useState<WorldChronicle[]>([]);
  const [settingsView, setSettingsView] = useState<PublicSettingsView | null>(null);

  const [mainTab, setMainTab] = useState<MainTab>('play');
  const [showWizard, setShowWizard] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [settingsInitialTab, setSettingsInitialTab] = useState<SettingsTab>('providers');
  const [drawerOpenMobile, setDrawerOpenMobile] = useState(false);
  const [levelUpTarget, setLevelUpTarget] = useState<CharacterSheet | null>(null);

  const [activeCharacterId, setActiveCharacterId] = useState('');
  const [selectedContinuityId, setSelectedContinuityId] = useState<string | null>(null);

  // Live streaming turn state
  const [isStreaming, setIsStreaming] = useState(false);
  const [isCancelling, setIsCancelling] = useState(false);
  const [streamingText, setStreamingText] = useState('');
  const [streamingStatus, setStreamingStatus] = useState<string | null>(null);
  const [streamingTurnIndex, setStreamingTurnIndex] = useState<number | null>(null);
  const [pendingRoll, setPendingRoll] = useState<PendingRoll | null>(null);
  const [lastEngineNotes, setLastEngineNotes] = useState<string[]>([]);
  const [lastRejectedTools, setLastRejectedTools] = useState<string[]>([]);
  const [lastParseWarning, setLastParseWarning] = useState<string | null>(null);

  // Milestone 4: 3D Dice Tray + Optional Async AI Scene Art state
  const [activeDiceRoll, setActiveDiceRoll] = useState<ActiveDiceRoll | null>(null);
  const diceRollSeqRef = useRef(1);
  const [lastImagePrompt, setLastImagePrompt] = useState<string | null>(null);
  const [aiArt, setAiArt] = useState<SceneArtResponse | null>(null);
  const [onDeviceArtUrl, setOnDeviceArtUrl] = useState<string | null>(null);
  const [artBackendStatus, setArtBackendStatus] = useState<ArtBackendStatus | null>(null);
  const [aiArtLoading, setAiArtLoading] = useState(false);
  const [aiArtError, setAiArtError] = useState<string | null>(null);
  const artReqCounterRef = useRef(0);

  // Milestone 6D: Zero-Relay P2P Multiplayer state
  const [multiplayerStatus, setMultiplayerStatus] = useState<MultiplayerStatusSnapshot | null>(null);
  const [guestSnapshot, setGuestSnapshot] = useState<CampaignSnapshotResponse | null>(null);
  const [showMultiplayerModal, setShowMultiplayerModal] = useState(false);
  const [showPartyChat, setShowPartyChat] = useState(false);
  const [partyChatUnread, setPartyChatUnread] = useState(0);
  const [hostOverrideNotice, setHostOverrideNotice] = useState<string | null>(null);
  const [canReconnectGuest, setCanReconnectGuest] = useState(false);

  const showPartyChatRef = useRef(false);
  const isLocalStreamActiveRef = useRef(false);
  const lastLocalDiceSigRef = useRef<{ sig: string; at: number } | null>(null);
  const multiplayerStatusRef = useRef<MultiplayerStatusSnapshot | null>(null);
  const snapshotRef = useRef<CampaignSnapshotResponse | null>(null);
  const guestSnapshotRef = useRef<CampaignSnapshotResponse | null>(null);

  useEffect(() => {
    showPartyChatRef.current = showPartyChat;
    if (showPartyChat) setPartyChatUnread(0);
  }, [showPartyChat]);

  useEffect(() => {
    multiplayerStatusRef.current = multiplayerStatus;
  }, [multiplayerStatus]);

  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  useEffect(() => {
    guestSnapshotRef.current = guestSnapshot;
  }, [guestSnapshot]);

  const [globalError, setGlobalError] = useState<string | null>(null);
  const [initializing, setInitializing] = useState(true);

  const isGuestSession = multiplayerStatus?.role === 'guest';
  const effectiveSnapshot = isGuestSession && guestSnapshot ? guestSnapshot : snapshot;

  const refreshChronicles = useCallback(async () => {
    try {
      const list = await api.listWorldChronicles(null);
      setChronicles(list);
    } catch {
      // ignore non-critical load failure
    }
  }, []);

  const loadCampaignById = useCallback(async (campaignId: string) => {
    try {
      setGlobalError(null);
      const snap = await api.loadCampaign(campaignId);
      setSnapshot(snap);
      setActiveCharacterId(snap.state.party[0]?.id ?? '');
      setPendingRoll(null);
      setLastEngineNotes([]);
      setLastRejectedTools([]);
      setLastParseWarning(null);
      setLastImagePrompt(null);
      setAiArt(null);
      setOnDeviceArtUrl(null);
      setAiArtError(null);
      setShowWizard(false);
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }, []);

  // Keep Web Audio engine synced to persisted AudioSettings
  useEffect(() => {
    if (settingsView?.settings.audio) {
      audioEngine.updateSettings(settingsView.settings.audio);
    }
  }, [settingsView?.settings.audio]);

  // Keep biome ambience crossfaded to active campaign scene
  const currentScene = effectiveSnapshot?.state.current_scene ?? null;
  useEffect(() => {
    if (currentScene && (!showWizard || isGuestSession)) {
      audioEngine.setSceneAmbience(currentScene);
    } else {
      audioEngine.stopAmbience();
    }
  }, [
    currentScene?.biome,
    currentScene?.weather,
    currentScene?.mood,
    currentScene?.lighting,
    currentScene?.time_of_day,
    showWizard,
    isGuestSession,
  ]);

  const requestSceneArt = useCallback(
    async (scene: SceneDescriptor, customPrompt: string | null, forceRegenerate = false) => {
      const reqId = ++artReqCounterRef.current;
      setAiArtError(null);
      setAiArtLoading(true);
      try {
        const imgCfg = settingsView?.settings.image_art;
        if (imgCfg?.provider_kind === 'local_on_device') {
          if (artBackendStatus?.active_backend !== 'qnn_htp') {
            return;
          }
          const promptText = customPrompt?.trim()
            ? `wide atmospheric fantasy rpg environment backdrop, no characters, ${customPrompt.trim()}`
            : `wide atmospheric fantasy rpg environment backdrop, no characters, ${formatSnakeLabel(scene.biome)}, ${formatSnakeLabel(scene.time_of_day)}, ${formatSnakeLabel(scene.weather)}, ${formatSnakeLabel(scene.lighting)}, ${formatSnakeLabel(scene.mood)}`;
          const res = await api.generateArt({
            kind: 'scene_backdrop',
            prompt: promptText,
            negative_prompt: imgCfg.negative_prompt,
            width: 512,
            height: 384,
            steps: 4,
            remove_background: false,
          });
          if (reqId === artReqCounterRef.current) {
            setOnDeviceArtUrl(resolveArtFileUrl(res.file_path));
          }
          return;
        }
        const res = await api.generateSceneArt({
          scene,
          custom_prompt: customPrompt,
          force_regenerate: forceRegenerate,
        });
        if (reqId === artReqCounterRef.current) {
          setAiArt(res);
          setOnDeviceArtUrl(null);
        }
      } catch (err) {
        if (reqId === artReqCounterRef.current) {
          const msg = formatError(err);
          if (!msg.toLowerCase().includes('cancelled')) {
            setAiArtError(msg);
          }
        }
      } finally {
        if (reqId === artReqCounterRef.current) {
          setAiArtLoading(false);
        }
      }
    },
    [artBackendStatus?.active_backend, settingsView?.settings.image_art],
  );

  // Instant SQLite cache check whenever scene or image prompt changes (Solo / Host only; Guests receive SceneArtSynced)
  useEffect(() => {
    if (!currentScene || showWizard || isGuestSession) return;
    let alive = true;
    setAiArtError(null);
    api
      .getCachedSceneArt({ scene: currentScene, custom_prompt: lastImagePrompt })
      .then((cached) => {
        if (!alive) return;
        setAiArt(cached);
        const imgCfg = settingsView?.settings.image_art;
        if (
          !cached &&
          imgCfg?.enabled &&
          imgCfg.provider_kind !== 'disabled' &&
          imgCfg.provider_kind !== 'local_on_device' &&
          imgCfg.auto_generate_on_turn
        ) {
          void requestSceneArt(currentScene, lastImagePrompt, false);
        }
      })
      .catch(() => {
        // non-fatal cache lookup failure
      });
    return () => {
      alive = false;
    };
  }, [
    currentScene?.biome,
    currentScene?.time_of_day,
    currentScene?.weather,
    currentScene?.lighting,
    currentScene?.mood,
    lastImagePrompt,
    showWizard,
    isGuestSession,
    settingsView?.settings.image_art.enabled,
    settingsView?.settings.image_art.provider_kind,
    settingsView?.settings.image_art.auto_generate_on_turn,
    requestSceneArt,
  ]);

  async function handleUpdateAudioQuick(nextAudio: AudioSettings) {
    if (!settingsView) return;
    const updatedSettings = { ...settingsView.settings, audio: nextAudio };
    setSettingsView({ ...settingsView, settings: updatedSettings });
    try {
      const persisted = await api.updateAppSettings(updatedSettings);
      setSettingsView(persisted);
    } catch {
      // keep live audio updated even if save fails
    }
  }

  const bootstrap = useCallback(async () => {
    setInitializing(true);
    try {
      const [settings, list, artStatus] = await Promise.all([
        api.getAppSettings(),
        api.listCampaigns(),
        api.probeArtBackends().catch(() => null),
      ]);
      setSettingsView(settings);
      setCampaigns(list);
      if (artStatus) setArtBackendStatus(artStatus);
      await refreshChronicles();
      if (list.length > 0) {
        await loadCampaignById(list[0].id);
      } else {
        setShowWizard(true);
      }
    } catch (err) {
      setGlobalError(formatError(err));
    } finally {
      setInitializing(false);
    }
  }, [loadCampaignById, refreshChronicles]);

  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  const syncGuestSnapshotFromBackend = useCallback(async () => {
    try {
      const guestSnap = await api.getGuestCampaignSnapshot();
      if (guestSnap) {
        setGuestSnapshot(buildGuestCampaignSnapshot(guestSnap));
        const assigned = multiplayerStatusRef.current?.assigned_character_id;
        if (assigned) {
          setActiveCharacterId(assigned);
        } else if (guestSnap.state.party[0]?.id) {
          setActiveCharacterId(guestSnap.state.party[0].id);
        }
        setShowWizard(false);
        setMainTab('play');
      }
    } catch {
      // ignore transient guest snapshot read failures
    }
  }, []);

  // Subscribe once to live P2P Multiplayer events over Tauri IPC Channel
  useEffect(() => {
    let alive = true;

    const resolveActorName = (actorId: string): string | undefined => {
      const state =
        multiplayerStatusRef.current?.role === 'guest'
          ? guestSnapshotRef.current?.state
          : snapshotRef.current?.state;
      const partyMatch = state?.party.find((c) => c.id === actorId);
      if (partyMatch) return partyMatch.name;
      if (state?.mode.mode === 'combat') {
        const comb = state.mode.combatants.find((c) => c.id === actorId);
        if (comb) return comb.name;
      }
      return undefined;
    };

    const onMpEvent = (ev: MultiplayerEvent) => {
      if (!alive) return;
      switch (ev.event) {
        case 'sessionStarted': {
          const next = ev.data.status;
          setMultiplayerStatus(next);
          setCanReconnectGuest(false);
          setHostOverrideNotice(null);
          if (next.role === 'guest') {
            setAiArt(null);
            if (next.assigned_character_id) {
              setActiveCharacterId(next.assigned_character_id);
            }
            void syncGuestSnapshotFromBackend();
          }
          break;
        }
        case 'sessionClosed': {
          const wasGuest = multiplayerStatusRef.current?.role === 'guest';
          if (wasGuest) {
            setCanReconnectGuest(true);
            setGuestSnapshot(null);
            setIsStreaming(false);
            setStreamingText('');
            setStreamingStatus(null);
            setStreamingTurnIndex(null);
          }
          setLastParseWarning(`Multiplayer session closed: ${ev.data.reason}`);
          void api
            .getMultiplayerStatus()
            .then((s) => {
              if (alive) setMultiplayerStatus(s);
            })
            .catch(() => {});
          break;
        }
        case 'natUpdated': {
          setMultiplayerStatus((prev) =>
            prev ? { ...prev, nat_report: ev.data.report } : prev,
          );
          break;
        }
        case 'rosterUpdated': {
          setMultiplayerStatus((prev) =>
            prev ? { ...prev, roster: ev.data.roster } : prev,
          );
          break;
        }
        case 'intentQueueUpdated': {
          setMultiplayerStatus((prev) =>
            prev
              ? {
                  ...prev,
                  current_turn_index: ev.data.turn_index,
                  turn_input_mode: ev.data.mode,
                  pending_intents: ev.data.intents,
                  active_combatant_id: ev.data.active_combatant_id,
                }
              : prev,
          );
          break;
        }
        case 'partyChatReceived': {
          const msg = ev.data.message;
          const localPeer = multiplayerStatusRef.current?.local_peer_id;
          setMultiplayerStatus((prev) => {
            if (!prev) return prev;
            if (prev.party_chat.some((m) => m.message_id === msg.message_id)) {
              return prev;
            }
            return {
              ...prev,
              party_chat: [...prev.party_chat.slice(-199), msg],
            };
          });
          if (!showPartyChatRef.current && msg.sender_peer_id !== localPeer) {
            setPartyChatUnread((c) => c + 1);
          }
          break;
        }
        case 'turnStream': {
          if (isLocalStreamActiveRef.current) break;
          const tev = ev.data;
          switch (tev.event) {
            case 'started':
              setIsStreaming(true);
              setIsCancelling(false);
              setStreamingTurnIndex(tev.data.turn_index);
              setStreamingText('');
              setStreamingStatus('Host is narrating...');
              setHostOverrideNotice(null);
              break;
            case 'narrativeDelta':
              setIsStreaming(true);
              setStreamingText((prev) => prev + tev.data.text);
              break;
            case 'status':
              setStreamingStatus(tev.data.message);
              break;
            case 'adjudicated':
              setLastEngineNotes(tev.data.engine_events);
              setLastRejectedTools(tev.data.rejected_tool_calls);
              break;
            case 'cancelled':
              setIsStreaming(false);
              setStreamingText('');
              setStreamingStatus(null);
              setStreamingTurnIndex(null);
              setLastParseWarning('Host stopped narrative generation.');
              break;
            case 'error':
              setIsStreaming(false);
              setStreamingText('');
              setStreamingStatus(null);
              setStreamingTurnIndex(null);
              setGlobalError(`[${tev.data.code}] ${tev.data.message}`);
              break;
            case 'completed':
              setIsStreaming(false);
              setStreamingText('');
              setStreamingStatus(null);
              setStreamingTurnIndex(null);
              break;
          }
          break;
        }
        case 'diceRolled': {
          const { actor_id, label, outcome } = ev.data;
          const sig = `${label}:${outcome.total}:${outcome.rolls.join(',')}`;
          const lastLocal = lastLocalDiceSigRef.current;
          if (lastLocal && lastLocal.sig === sig && Date.now() - lastLocal.at < 1000) {
            break;
          }
          setActiveDiceRoll({
            id: diceRollSeqRef.current++,
            label,
            outcome,
            source: 'party',
            actorName: resolveActorName(actor_id),
          });
          break;
        }
        case 'campaignStateSynced': {
          setMultiplayerStatus((prev) =>
            prev
              ? {
                  ...prev,
                  last_synced_seq: Math.max(prev.last_synced_seq, ev.data.last_seq),
                  current_turn_index: ev.data.state.turn_index,
                }
              : prev,
          );
          if (multiplayerStatusRef.current?.role === 'guest') {
            setIsStreaming(false);
            setStreamingText('');
            setStreamingStatus(null);
            setStreamingTurnIndex(null);
            void syncGuestSnapshotFromBackend();
          }
          break;
        }
        case 'eventAppended': {
          const { event: appendedEv, state: updatedState } = ev.data;
          setMultiplayerStatus((prev) =>
            prev
              ? {
                  ...prev,
                  last_synced_seq: Math.max(prev.last_synced_seq, appendedEv.seq),
                  current_turn_index: updatedState.turn_index,
                }
              : prev,
          );
          if (multiplayerStatusRef.current?.role === 'guest') {
            setGuestSnapshot((prev) => {
              const prevEvents = prev?.events ?? [];
              const nextEvents = prevEvents.some((e) => e.seq === appendedEv.seq)
                ? prevEvents
                : [...prevEvents, appendedEv];
              return {
                state: updatedState,
                events: nextEvents,
                codex: prev?.codex ?? [],
                tiered_memory: prev?.tiered_memory ?? {
                  hot_window_turns: 6,
                  hot_events: [],
                  warm_summaries: [],
                  cold_codex: [],
                  estimated_tokens: 0,
                },
                session_usage: prev?.session_usage ?? EMPTY_USAGE,
              };
            });
            if (appendedEv.payload.type === 'turn_narrative') {
              setIsStreaming(false);
              setStreamingText('');
              setStreamingStatus(null);
              setStreamingTurnIndex(null);
              if (appendedEv.payload.audio_cue && appendedEv.payload.audio_cue !== 'none') {
                audioEngine.playCue(appendedEv.payload.audio_cue);
              }
            } else if (appendedEv.payload.type === 'rest_taken') {
              audioEngine.playUiSfx('rest_chime');
            } else if (appendedEv.payload.type === 'character_leveled_up') {
              audioEngine.playCue('level_up');
            }
          } else if (
            multiplayerStatusRef.current?.role === 'host' &&
            snapshotRef.current?.state.campaign_id === updatedState.campaign_id
          ) {
            void api
              .loadCampaign(updatedState.campaign_id)
              .then((fresh) => {
                if (alive) setSnapshot(fresh);
              })
              .catch(() => {});
          }
          break;
        }
        case 'campaignRewound': {
          if (multiplayerStatusRef.current?.role === 'guest') {
            setIsStreaming(false);
            setStreamingText('');
            setStreamingStatus(null);
            setStreamingTurnIndex(null);
            setLastEngineNotes([`Host rewound campaign to Turn ${ev.data.restored_turn_index}.`]);
            void syncGuestSnapshotFromBackend();
          }
          break;
        }
        case 'sceneArtSynced': {
          setAiArt(ev.data.art);
          break;
        }
        case 'hostOverrideNotice': {
          const actorName =
            resolveActorName(ev.data.skipped_character_id) ?? ev.data.skipped_character_id;
          setHostOverrideNotice(`Host Override (${actorName}): ${ev.data.reason}`);
          break;
        }
        case 'actionRejected': {
          setGlobalError(`[${ev.data.code}] ${ev.data.reason}`);
          break;
        }
        case 'error': {
          setGlobalError(`[${ev.data.code}] ${ev.data.message}`);
          break;
        }
      }
    };

    if (!supportsNativeMultiplayer()) {
      return;
    }

    api
      .subscribeMultiplayerEvents(onMpEvent)
      .then((initialStatus) => {
        if (!alive) return;
        setMultiplayerStatus(initialStatus);
        if (initialStatus.role === 'guest') {
          void syncGuestSnapshotFromBackend();
        }
      })
      .catch(() => {
        // non-fatal if multiplayer channel unavailable
      });

    return () => {
      alive = false;
    };
  }, [syncGuestSnapshotFromBackend]);

  async function refreshCampaignList() {
    const list = await api.listCampaigns();
    setCampaigns(list);
  }

  async function handleCampaignCreated(created: CampaignState) {
    await refreshCampaignList();
    await loadCampaignById(created.campaign_id);
    setMainTab('play');
  }

  function handleStreamEvent(ev: TurnStreamEvent) {
    switch (ev.event) {
      case 'started':
        setStreamingTurnIndex(ev.data.turn_index);
        setStreamingText('');
        setStreamingStatus(null);
        break;
      case 'narrativeDelta':
        setStreamingText((prev) => prev + ev.data.text);
        break;
      case 'status':
        setStreamingStatus(ev.data.message);
        break;
      case 'adjudicated':
        setLastEngineNotes(ev.data.engine_events);
        setLastRejectedTools(ev.data.rejected_tool_calls);
        break;
      case 'completed': {
        const res = ev.data;
        setPendingRoll(res.state_payload.pending_roll);
        setLastEngineNotes(res.adjudication.engine_events);
        setLastRejectedTools(res.adjudication.rejected_tool_calls);
        setLastImagePrompt(res.state_payload.image_prompt ?? null);
        const imgCfg = settingsView?.settings.image_art;
        if (
          !isGuestSession &&
          imgCfg?.enabled &&
          imgCfg.provider_kind === 'local_on_device' &&
          imgCfg.auto_generate_on_turn &&
          artBackendStatus?.active_backend === 'qnn_htp' &&
          res.campaign_state.current_scene
        ) {
          void requestSceneArt(
            res.campaign_state.current_scene,
            res.state_payload.image_prompt ?? null,
            false,
          );
        }
        if (res.state_payload.audio_cue && res.state_payload.audio_cue !== 'none') {
          audioEngine.playCue(res.state_payload.audio_cue);
        }
        if (res.parse_status.kind === 'repaired') {
          setLastParseWarning(`JSON repaired automatically: ${res.parse_status.initial_error}`);
        } else if (res.parse_status.kind === 'raw_narrative_fallback') {
          setLastParseWarning(
            `Fallback narrative mode used (state JSON invalid): ${res.parse_status.repair_error}`,
          );
        } else {
          setLastParseWarning(null);
        }
        break;
      }
      case 'cancelled':
        setLastParseWarning('Generation stopped by player.');
        break;
      case 'error':
        setGlobalError(`[${ev.data.code}] ${ev.data.message}`);
        break;
    }
  }

  async function handleSubmitTurn(playerInput: string, toneCue: string | null) {
    if (!effectiveSnapshot) return;
    setGlobalError(null);
    void api.cancelArtJob();

    const mp = multiplayerStatus;
    if (mp?.role === 'guest') {
      try {
        const updated = await api.submitPartyIntent({
          intent_text: playerInput,
          character_id: mp.assigned_character_id,
          ready: true,
        });
        setMultiplayerStatus(updated);
      } catch (err) {
        setGlobalError(formatError(err));
      }
      return;
    }

    const hostHasGuests =
      mp?.role === 'host' && mp.roster.some((p) => !p.is_host && p.connected);

    if (hostHasGuests && mp.turn_input_mode === 'exploration_gather') {
      try {
        const updated = await api.submitPartyIntent({
          intent_text: playerInput,
          character_id: (mp.assigned_character_id ?? activeCharacterId) || null,
          ready: true,
        });
        setMultiplayerStatus(updated);
      } catch (err) {
        setGlobalError(formatError(err));
      }
      return;
    }

    if (hostHasGuests && mp.turn_input_mode === 'combat_strict_initiative') {
      await handleTriggerPartyTurn(true, toneCue, playerInput);
      return;
    }

    setIsStreaming(true);
    isLocalStreamActiveRef.current = true;
    setIsCancelling(false);
    setStreamingText('');
    setStreamingStatus(null);
    setLastEngineNotes([]);
    setLastRejectedTools([]);
    setLastParseWarning(null);
    try {
      await api.submitTurn(
        {
          campaign_id: effectiveSnapshot.state.campaign_id,
          player_input: playerInput,
          active_character_id: activeCharacterId || null,
          continuity_chronicle_id: selectedContinuityId,
          dynamic_tone_cue: toneCue,
        },
        handleStreamEvent,
      );
      const prevLastSeq = effectiveSnapshot.state.last_active_seq;
      const fresh = await api.loadCampaign(effectiveSnapshot.state.campaign_id);
      setSnapshot(fresh);
      // Sync 3D Dice Tray to any new authoritative rpg-core dice_rolled event from this turn
      const latestTurnDice = [...fresh.events]
        .reverse()
        .find((ev) => ev.seq > prevLastSeq && ev.payload.type === 'dice_rolled');
      if (latestTurnDice && latestTurnDice.payload.type === 'dice_rolled') {
        const out = latestTurnDice.payload.outcome;
        lastLocalDiceSigRef.current = {
          sig: `${latestTurnDice.payload.label}:${out.total}:${out.rolls.join(',')}`,
          at: Date.now(),
        };
        setActiveDiceRoll({
          id: diceRollSeqRef.current++,
          label: latestTurnDice.payload.label,
          outcome: out,
          source: 'engine',
        });
      }
      await refreshCampaignList();
    } catch (err) {
      const msg = formatError(err);
      if (!msg.includes('[cancelled]')) {
        setGlobalError(msg);
      }
    } finally {
      isLocalStreamActiveRef.current = false;
      setIsStreaming(false);
      setIsCancelling(false);
      setStreamingText('');
      setStreamingStatus(null);
      setStreamingTurnIndex(null);
    }
  }

  async function handleTogglePartyReady(ready: boolean) {
    setGlobalError(null);
    try {
      const updated = await api.setPartyReady(ready);
      setMultiplayerStatus(updated);
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }

  async function handleTriggerPartyTurn(
    forceUnready: boolean,
    toneCue: string | null = null,
    fallbackHostIntent: string | null = null,
  ) {
    if (!snapshot) return;
    setGlobalError(null);
    void api.cancelArtJob();
    setHostOverrideNotice(null);
    setIsStreaming(true);
    isLocalStreamActiveRef.current = true;
    setIsCancelling(false);
    setStreamingText('');
    setStreamingStatus(null);
    setLastEngineNotes([]);
    setLastRejectedTools([]);
    setLastParseWarning(null);
    try {
      await api.triggerPartyTurn(
        {
          force_unready: forceUnready,
          continuity_chronicle_id: selectedContinuityId,
          dynamic_tone_cue: toneCue,
          fallback_host_intent: fallbackHostIntent,
        },
        handleStreamEvent,
      );
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
      setSnapshot(fresh);
      setMultiplayerStatus(await api.getMultiplayerStatus());
      await refreshCampaignList();
    } catch (err) {
      const msg = formatError(err);
      if (!msg.includes('[cancelled]')) {
        setGlobalError(msg);
      }
    } finally {
      isLocalStreamActiveRef.current = false;
      setIsStreaming(false);
      setIsCancelling(false);
      setStreamingText('');
      setStreamingStatus(null);
      setStreamingTurnIndex(null);
    }
  }

  async function handleHostOverrideCombat(skipTurn: boolean, overrideIntent: string | null) {
    if (!snapshot) return;
    setGlobalError(null);
    void api.cancelArtJob();
    const hasStream = !skipTurn && Boolean(overrideIntent?.trim());
    if (hasStream) {
      setIsStreaming(true);
      isLocalStreamActiveRef.current = true;
      setIsCancelling(false);
      setStreamingText('');
      setStreamingStatus('Resolving Host override...');
    }
    try {
      await api.hostOverrideCombatTurn(
        {
          skip_turn: skipTurn,
          override_intent: overrideIntent,
          reason: skipTurn ? 'Host skipped AFK turn' : 'Host took over combat turn',
          continuity_chronicle_id: selectedContinuityId,
          dynamic_tone_cue: null,
        },
        handleStreamEvent,
      );
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
      setSnapshot(fresh);
      setMultiplayerStatus(await api.getMultiplayerStatus());
    } catch (err) {
      const msg = formatError(err);
      if (!msg.includes('[cancelled]')) {
        setGlobalError(msg);
      }
    } finally {
      isLocalStreamActiveRef.current = false;
      setIsStreaming(false);
      setIsCancelling(false);
      setStreamingText('');
      setStreamingStatus(null);
      setStreamingTurnIndex(null);
    }
  }

  async function handleSendPartyChat(text: string, inCharacter: boolean) {
    setGlobalError(null);
    try {
      await api.sendPartyChat({ text, in_character: inCharacter });
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }

  async function handleRegenerate(toneCue: string | null) {
    if (!snapshot || isGuestSession) return;
    setGlobalError(null);
    void api.cancelArtJob();
    setIsStreaming(true);
    isLocalStreamActiveRef.current = true;
    setIsCancelling(false);
    setStreamingText('');
    setStreamingStatus(null);
    setLastEngineNotes([]);
    setLastRejectedTools([]);
    setLastParseWarning(null);
    try {
      await api.regenerateLastTurn(
        {
          campaign_id: snapshot.state.campaign_id,
          active_character_id: activeCharacterId || null,
          continuity_chronicle_id: selectedContinuityId,
          dynamic_tone_cue: toneCue,
        },
        handleStreamEvent,
      );
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
      setSnapshot(fresh);
    } catch (err) {
      const msg = formatError(err);
      if (!msg.includes('[cancelled]')) {
        setGlobalError(msg);
      }
    } finally {
      isLocalStreamActiveRef.current = false;
      setIsStreaming(false);
      setIsCancelling(false);
      setStreamingText('');
      setStreamingStatus(null);
      setStreamingTurnIndex(null);
    }
  }

  async function handleCancelGeneration() {
    if (!snapshot) return;
    setIsCancelling(true);
    setStreamingStatus('Stopping generation...');
    await api.cancelGeneration(snapshot.state.campaign_id);
  }

  async function handleRewind() {
    if (!snapshot) return;
    setGlobalError(null);
    void api.cancelArtJob();
    try {
      await api.rewindLastTurn(snapshot.state.campaign_id);
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
      setSnapshot(fresh);
      setPendingRoll(null);
      setLastEngineNotes([`Rewound to Turn ${fresh.state.turn_index}.`]);
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }

  async function handleShortRest(hitDice: number) {
    if (!effectiveSnapshot) return;
    setGlobalError(null);
    if (isGuestSession) {
      try {
        await api.guestRequestRest({
          character_id: (multiplayerStatus?.assigned_character_id ?? activeCharacterId) || null,
          kind: { kind: 'short_rest', hit_dice_to_spend: hitDice },
          hit_dice_to_spend: hitDice,
        });
        setLastEngineNotes(['Short Rest request sent to Host.']);
      } catch (err) {
        setGlobalError(formatError(err));
      }
      return;
    }
    try {
      const res = await api.takeRest({
        campaign_id: effectiveSnapshot.state.campaign_id,
        character_id: activeCharacterId || null,
        kind: { kind: 'short_rest', hit_dice_to_spend: hitDice },
      });
      const fresh = await api.loadCampaign(effectiveSnapshot.state.campaign_id);
      setSnapshot(fresh);
      audioEngine.playUiSfx('rest_chime');
      setLastEngineNotes(
        res.reports.map(
          ([id, r]) =>
            `Short Rest (${id}): +${r.hp_restored} HP (${r.hit_dice_spent} hit dice spent).`,
        ),
      );
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }

  async function handleLongRest() {
    if (!effectiveSnapshot) return;
    setGlobalError(null);
    if (isGuestSession) {
      try {
        await api.guestRequestRest({
          character_id: (multiplayerStatus?.assigned_character_id ?? activeCharacterId) || null,
          kind: { kind: 'long_rest' },
          hit_dice_to_spend: 0,
        });
        setLastEngineNotes(['Long Rest request sent to Host.']);
      } catch (err) {
        setGlobalError(formatError(err));
      }
      return;
    }
    try {
      const res = await api.takeRest({
        campaign_id: effectiveSnapshot.state.campaign_id,
        character_id: null,
        kind: { kind: 'long_rest' },
      });
      const fresh = await api.loadCampaign(effectiveSnapshot.state.campaign_id);
      setSnapshot(fresh);
      audioEngine.playUiSfx('rest_chime');
      setLastEngineNotes(
        res.reports.map(
          ([id, r]) =>
            `Long Rest (${id}): +${r.hp_restored} HP, +${r.hit_dice_recovered} Hit Dice.`,
        ),
      );
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }

  async function handleRollDice(expr: string, mode: RollMode, label?: string) {
    if (!effectiveSnapshot) return null;
    setGlobalError(null);
    if (isGuestSession) {
      try {
        await api.guestRequestManualRoll({
          character_id: (multiplayerStatus?.assigned_character_id ?? activeCharacterId) || null,
          label: label ?? expr,
          dice_expr: expr,
          mode,
        });
      } catch (err) {
        setGlobalError(formatError(err));
      }
      return null;
    }
    try {
      const rollLabel = label ?? expr;
      const outcome = await api.rollDice({
        campaign_id: effectiveSnapshot.state.campaign_id,
        actor_id: activeCharacterId || null,
        label: rollLabel,
        expr,
        mode,
      });
      lastLocalDiceSigRef.current = {
        sig: `${rollLabel}:${outcome.total}:${outcome.rolls.join(',')}`,
        at: Date.now(),
      };
      const actor = effectiveSnapshot.state.party.find((p) => p.id === activeCharacterId);
      setActiveDiceRoll({
        id: diceRollSeqRef.current++,
        label: rollLabel,
        outcome,
        source: 'manual',
        actorName: actor?.name,
      });
      const fresh = await api.loadCampaign(effectiveSnapshot.state.campaign_id);
      setSnapshot(fresh);
      return outcome;
    } catch (err) {
      setGlobalError(formatError(err));
      return null;
    }
  }

  async function handleAdvanceCombatTurn() {
    if (!snapshot) return;
    try {
      await api.advanceCombatTurn(snapshot.state.campaign_id);
      setSnapshot(await api.loadCampaign(snapshot.state.campaign_id));
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }

  async function handleEndCombat() {
    if (!snapshot) return;
    try {
      await api.endCombat(snapshot.state.campaign_id);
      setSnapshot(await api.loadCampaign(snapshot.state.campaign_id));
    } catch (err) {
      setGlobalError(formatError(err));
    }
  }

  async function handleUpsertCodex(entry: CodexEntry) {
    if (!snapshot) return;
    await api.upsertCodexEntry(entry);
    setSnapshot(await api.loadCampaign(snapshot.state.campaign_id));
  }

  async function handleLevelUpConfirm(spec: LevelUpSpec): Promise<LevelUpReport> {
    if (!effectiveSnapshot || !levelUpTarget) {
      throw new Error('No character selected for level up.');
    }
    if (isGuestSession) {
      await api.guestRequestLevelUp({
        character_id: levelUpTarget.id,
        spec,
      });
      const cls = getClassInfo(levelUpTarget.class);
      const conMod = abilityModifier(levelUpTarget.abilities.constitution);
      const estGain = Math.max(1, Math.floor(cls.hitDie / 2) + 1 + conMod);
      const newLevel = Math.min(5, levelUpTarget.level + 1);
      setLastEngineNotes([`Level-up request for ${levelUpTarget.name} sent to Host.`]);
      return {
        old_level: levelUpTarget.level,
        new_level: newLevel,
        hp_gained: estGain,
        new_max_hp: levelUpTarget.max_hp + estGain,
        new_proficiency_bonus: proficiencyBonus(newLevel),
        subclass_selected: spec.subclass,
        asi_applied: spec.asi,
      };
    }
    const res = await api.levelUpCharacter({
      campaign_id: effectiveSnapshot.state.campaign_id,
      character_id: levelUpTarget.id,
      spec,
    });
    audioEngine.playCue('level_up');
    setSnapshot(await api.loadCampaign(effectiveSnapshot.state.campaign_id));
    return res.report;
  }

  const activeCampaign = effectiveSnapshot?.state ?? null;
  const mpRole = multiplayerStatus?.role ?? 'offline';
  const connectedPeerCount =
    multiplayerStatus?.roster.filter((p) => p.connected).length ?? 0;

  return (
    <div className="flex h-[100dvh] flex-col overflow-hidden bg-obsidian-950 text-parchment-100">
      {/* Top Navigation Bar */}
      <header className="safe-top safe-x flex flex-wrap items-center justify-between gap-2 border-b border-obsidian-800 bg-obsidian-900/95 pb-2">
        <div className="flex items-center gap-2 sm:gap-3 min-w-0">
          <div className="flex items-center gap-2 shrink-0">
            <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-gradient-to-br from-amber-500 to-amber-700 text-obsidian-950 shadow">
              <Swords className="h-4 w-4" />
            </div>
            <div className="leading-tight hidden xs:block sm:block">
              <div className="font-serif text-sm font-bold tracking-wide text-parchment-50">
                Forge &amp; Fable
              </div>
              <div className="text-[10px] text-parchment-400">
                {getRuntimeLabel()}
              </div>
            </div>
          </div>

          {/* Campaign Switcher (hidden/locked when connected as Guest) */}
          {isGuestSession && activeCampaign ? (
            <div className="flex items-center gap-1.5 min-w-0">
              <span className="max-w-[160px] truncate rounded-lg border border-sky-500/40 bg-sky-500/15 px-2.5 py-1 text-xs font-semibold text-sky-200 sm:max-w-[230px]">
                {activeCampaign.title} (Guest)
              </span>
            </div>
          ) : (
            campaigns.length > 0 &&
            !showWizard && (
              <div className="flex items-center gap-1.5 min-w-0">
                <select
                  value={activeCampaign?.campaign_id ?? ''}
                  onChange={(e) => void loadCampaignById(e.target.value)}
                  disabled={mpRole === 'host'}
                  title={mpRole === 'host' ? 'Close hosted table to switch campaigns' : 'Switch campaign'}
                  className="max-w-[135px] truncate rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1 text-xs font-medium text-parchment-100 focus:border-amber-500 focus:outline-none disabled:opacity-60 sm:max-w-[230px] sm:px-2.5"
                >
                  {campaigns.map((c) => (
                    <option key={c.id} value={c.id}>
                      {c.title} (T{c.current_turn})
                    </option>
                  ))}
                </select>
                {activeCampaign && (
                  <span
                    className={`hidden items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold uppercase sm:inline-flex ${
                      activeCampaign.difficulty === 'ironman'
                        ? 'border-red-500/50 bg-red-500/15 text-red-300'
                        : 'border-amber-500/35 bg-amber-500/10 text-amber-300'
                    }`}
                  >
                    {activeCampaign.difficulty === 'ironman' && <Lock className="h-2.5 w-2.5" />}
                    {formatSnakeLabel(activeCampaign.difficulty)}
                  </span>
                )}
              </div>
            )
          )}

          {!isGuestSession && (
            <button
              type="button"
              onClick={() => setShowWizard(true)}
              title="New Campaign"
              className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2 py-1.5 text-xs font-semibold text-amber-200 transition hover:bg-amber-500/25 sm:px-2.5 sm:py-1"
            >
              <Plus className="h-3.5 w-3.5" />
              <span className="hidden sm:inline">New Campaign</span>
            </button>
          )}
        </div>

        {/* Center Tabs (Desktop & Tablet; narrow phones use bottom navigation bar) */}
        {!showWizard && (
          <nav className="hidden sm:flex items-center gap-1 rounded-xl border border-obsidian-800 bg-obsidian-950/80 p-1 text-xs">
            {(
              [
                { id: 'play', label: 'Play', icon: BookOpen },
                { id: 'forge', label: 'Bestiary Forge', icon: Flame },
                { id: 'chronicle', label: 'Chronicle & Legacy', icon: ScrollText },
              ] as const
            ).map(({ id, label, icon: Icon }) => (
              <button
                key={id}
                type="button"
                onClick={() => setMainTab(id)}
                className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 font-medium transition ${
                  mainTab === id
                    ? 'bg-obsidian-800 text-amber-300 shadow-sm'
                    : 'text-parchment-400 hover:text-parchment-100'
                }`}
              >
                <Icon className="h-3.5 w-3.5" />
                <span className="hidden md:inline">{label}</span>
              </button>
            ))}
          </nav>
        )}

        {/* Right Utility: Multiplayer + Chat + Audio Mixer + Token Meter + Drawer + Settings */}
        <div className="flex items-center gap-1.5 sm:gap-2">
          {supportsNativeMultiplayer() && (
            <button
              type="button"
              onClick={() => setShowMultiplayerModal(true)}
              title="P2P Multiplayer Lobby & Relay Diagnostics"
              className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-semibold transition ${
                mpRole === 'host'
                  ? 'border-amber-400/60 bg-amber-500/20 text-amber-200 hover:bg-amber-500/30'
                  : mpRole === 'guest'
                    ? 'border-sky-400/60 bg-sky-500/20 text-sky-200 hover:bg-sky-500/30'
                    : 'border-obsidian-700 bg-obsidian-850 text-parchment-200 hover:border-amber-500/40 hover:text-amber-200'
              }`}
            >
              {mpRole === 'host' ? (
                <Crown className="h-3.5 w-3.5 text-amber-300" />
              ) : (
                <Users className="h-3.5 w-3.5" />
              )}
              <span className="hidden sm:inline">
                {mpRole === 'host'
                  ? `Host (${connectedPeerCount}/${multiplayerStatus?.max_party_size ?? 4})`
                  : mpRole === 'guest'
                    ? `Guest (${connectedPeerCount})`
                    : 'Multiplayer'}
              </span>
            </button>
          )}

          {mpRole !== 'offline' && (
            <button
              type="button"
              onClick={() => setShowPartyChat((v) => !v)}
              title="Party Chat"
              className="relative inline-flex items-center justify-center rounded-lg border border-obsidian-700 bg-obsidian-850 p-1.5 text-parchment-200 transition hover:border-amber-500/40 hover:text-amber-200"
            >
              <MessageSquare className="h-4 w-4" />
              {partyChatUnread > 0 && (
                <span className="absolute -right-1 -top-1 flex h-4 min-w-4 items-center justify-center rounded-full bg-amber-500 px-1 text-[9px] font-bold text-obsidian-950">
                  {partyChatUnread > 9 ? '9+' : partyChatUnread}
                </span>
              )}
            </button>
          )}

          <AudioControl
            audioSettings={settingsView?.settings.audio ?? DEFAULT_AUDIO_SETTINGS}
            currentScene={activeCampaign?.current_scene ?? null}
            onChangeAudio={(next) => void handleUpdateAudioQuick(next)}
          />

          <div className="hidden md:block">
            <TokenBudgetMeter
              usage={effectiveSnapshot?.session_usage ?? EMPTY_USAGE}
              memory={effectiveSnapshot?.tiered_memory ?? null}
            />
          </div>

          {!showWizard && mainTab === 'play' && activeCampaign && (
            <button
              type="button"
              onClick={() => setDrawerOpenMobile((o) => !o)}
              className="hidden sm:inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-850 px-2.5 py-1.5 text-xs text-parchment-200 hover:bg-obsidian-800 lg:hidden"
            >
              <PanelRight className="h-4 w-4" />
              Sheet
            </button>
          )}

          <button
            type="button"
            onClick={() => {
              setSettingsInitialTab('providers');
              setShowSettings(true);
            }}
            title={
              settingsView
                ? `Model: ${settingsView.settings.model} (${formatSnakeLabel(settingsView.settings.provider_kind)})`
                : 'Settings'
            }
            className="inline-flex items-center gap-1.5 rounded-lg border border-obsidian-700 bg-obsidian-850 px-2.5 py-1.5 text-xs text-parchment-200 transition hover:border-amber-500/40 hover:text-amber-200"
          >
            <Settings className="h-4 w-4" />
            <span className="hidden sm:inline">Settings</span>
          </button>
        </div>
      </header>

      {/* iOS Safari Add-to-Home-Screen Guide & Offline PWA Update Notice */}
      <IosInstallBanner />

      {/* Global Error Bar */}
      {globalError && (
        <div className="flex items-center justify-between gap-2 border-b border-red-500/40 bg-red-950/70 px-4 py-2 text-xs text-red-200">
          <span>{globalError}</span>
          <button
            type="button"
            onClick={() => setGlobalError(null)}
            className="text-red-300 hover:underline"
          >
            Dismiss
          </button>
        </div>
      )}

      {/* Main Content Area */}
      <main className="safe-x-inset relative flex-1 overflow-hidden">
        {initializing ? (
          <div className="flex h-full items-center justify-center text-sm text-parchment-400">
            Loading Forge &amp; Fable...
          </div>
        ) : (!isGuestSession && showWizard) || !effectiveSnapshot ? (
          <CampaignWizard
            graphicsModular={settingsView?.settings.graphics_modular ?? true}
            onCreated={handleCampaignCreated}
            onCancel={campaigns.length > 0 ? () => setShowWizard(false) : undefined}
          />
        ) : mainTab === 'play' || isGuestSession ? (
          <div className="flex h-full overflow-hidden">
            <div className="flex-1 min-w-0">
              <PlayView
                snapshot={effectiveSnapshot}
                chronicles={chronicles}
                activeCharacterId={activeCharacterId}
                selectedContinuityId={selectedContinuityId}
                onSelectContinuityId={setSelectedContinuityId}
                graphicsModular={settingsView?.settings.graphics_modular ?? true}
                dice3dEnabled={settingsView?.settings.audio.dice_3d_enabled ?? true}
                activeDiceRoll={activeDiceRoll}
                aiArtEnabled={
                  Boolean(settingsView?.settings.image_art.enabled) &&
                  settingsView?.settings.image_art.provider_kind !== 'disabled' &&
                  (settingsView?.settings.image_art.provider_kind !== 'local_on_device' ||
                    artBackendStatus?.active_backend === 'qnn_htp')
                }
                aiArt={aiArt}
                onDeviceArtUrl={onDeviceArtUrl}
                aiArtLoading={aiArtLoading}
                aiArtError={aiArtError}
                onGenerateAiArt={(forceRegen) => {
                  if (effectiveSnapshot.state.current_scene) {
                    void requestSceneArt(
                      effectiveSnapshot.state.current_scene,
                      lastImagePrompt,
                      Boolean(forceRegen),
                    );
                  }
                }}
                onCancelAiArt={() => {
                  void api.cancelArtJob();
                  void api.cancelGeneration('scene_art');
                }}
                isStreaming={isStreaming}
                isCancelling={isCancelling}
                streamingText={streamingText}
                streamingStatus={streamingStatus}
                streamingTurnIndex={streamingTurnIndex}
                pendingRoll={pendingRoll}
                lastEngineNotes={lastEngineNotes}
                lastRejectedTools={lastRejectedTools}
                lastParseWarning={lastParseWarning}
                onSubmitTurn={handleSubmitTurn}
                onCancelGeneration={handleCancelGeneration}
                onRewind={handleRewind}
                onRegenerate={handleRegenerate}
                onShortRest={handleShortRest}
                onLongRest={handleLongRest}
                onRollDice={handleRollDice}
                onAdvanceCombatTurn={handleAdvanceCombatTurn}
                onEndCombat={handleEndCombat}
                multiplayerStatus={multiplayerStatus}
                chatUnreadCount={partyChatUnread}
                hostOverrideNotice={hostOverrideNotice}
                onTogglePartyReady={handleTogglePartyReady}
                onTriggerPartyTurn={(force) => handleTriggerPartyTurn(force)}
                onHostOverrideCombat={handleHostOverrideCombat}
                onOpenMultiplayerLobby={() => setShowMultiplayerModal(true)}
                onOpenPartyChat={() => setShowPartyChat(true)}
              />
            </div>

            {/* Desktop Docked Character / Inventory / Codex Drawer */}
            <div className="hidden w-80 shrink-0 lg:block xl:w-96">
              <CharacterDrawer
                campaign={effectiveSnapshot.state}
                codex={effectiveSnapshot.codex}
                activeCharacterId={activeCharacterId}
                isGuest={isGuestSession}
                onSelectCharacter={setActiveCharacterId}
                onOpenLevelUp={(char) => setLevelUpTarget(char)}
                onUpsertCodex={handleUpsertCodex}
              />
            </div>

            {/* Mobile Slide-Over Drawer */}
            {drawerOpenMobile && (
              <div
                className="fixed inset-0 z-40 flex justify-end bg-black/65 lg:hidden"
                onClick={() => setDrawerOpenMobile(false)}
              >
                <div
                  className="h-full w-full max-w-sm"
                  onClick={(e) => e.stopPropagation()}
                >
                  <CharacterDrawer
                    campaign={effectiveSnapshot.state}
                    codex={effectiveSnapshot.codex}
                    activeCharacterId={activeCharacterId}
                    isGuest={isGuestSession}
                    onSelectCharacter={setActiveCharacterId}
                    onOpenLevelUp={(char) => {
                      setDrawerOpenMobile(false);
                      setLevelUpTarget(char);
                    }}
                    onUpsertCodex={handleUpsertCodex}
                    onCloseMobile={() => setDrawerOpenMobile(false)}
                  />
                </div>
              </div>
            )}
          </div>
        ) : mainTab === 'forge' ? (
          <BestiaryForgeTab activeCampaign={activeCampaign} />
        ) : (
          <ChronicleLegacyTab
            activeCampaign={activeCampaign}
            chronicles={chronicles}
            selectedContinuityId={selectedContinuityId}
            onSelectContinuityId={setSelectedContinuityId}
            onChroniclesChanged={refreshChronicles}
          />
        )}
      </main>

      {/* Mobile Bottom Navigation Bar (<640px narrow-screen polish with safe-area padding) */}
      {!showWizard && activeCampaign && (
        <nav
          aria-label="Mobile Navigation"
          className="safe-bottom safe-x flex items-center justify-around border-t border-obsidian-800 bg-obsidian-900/95 pt-1.5 sm:hidden"
        >
          {(
            [
              { id: 'play', label: 'Play', icon: BookOpen },
              { id: 'forge', label: 'Forge', icon: Flame },
              { id: 'chronicle', label: 'Chronicle', icon: ScrollText },
            ] as const
          ).map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              onClick={() => {
                setDrawerOpenMobile(false);
                setMainTab(id);
              }}
              className={`touch-target flex flex-col items-center justify-center gap-0.5 rounded-lg px-3 py-1 text-[10px] font-medium transition ${
                mainTab === id && !drawerOpenMobile
                  ? 'text-amber-300'
                  : 'text-parchment-400 hover:text-parchment-100'
              }`}
            >
              <Icon className="h-4 w-4" />
              {label}
            </button>
          ))}
          <button
            type="button"
            onClick={() => setDrawerOpenMobile((o) => !o)}
            className={`touch-target flex flex-col items-center justify-center gap-0.5 rounded-lg px-3 py-1 text-[10px] font-medium transition ${
              drawerOpenMobile ? 'text-amber-300' : 'text-parchment-400 hover:text-parchment-100'
            }`}
          >
            <PanelRight className="h-4 w-4" />
            Sheet
          </button>
          {supportsNativeMultiplayer() && (
            <button
              type="button"
              onClick={() => setShowMultiplayerModal(true)}
              className={`relative touch-target flex flex-col items-center justify-center gap-0.5 rounded-lg px-2.5 py-1 text-[10px] font-medium transition ${
                mpRole !== 'offline'
                  ? 'text-amber-300'
                  : 'text-parchment-400 hover:text-amber-300'
              }`}
            >
              <Users className="h-4 w-4" />
              Party
              {partyChatUnread > 0 && (
                <span className="absolute right-1.5 top-1 h-2 w-2 rounded-full bg-amber-400" />
              )}
            </button>
          )}
          {supportsNativeLocalModels() && (
            <button
              type="button"
              onClick={() => {
                setSettingsInitialTab('mobile_models');
                setShowSettings(true);
              }}
              className="touch-target flex flex-col items-center justify-center gap-0.5 rounded-lg px-2.5 py-1 text-[10px] font-medium text-parchment-400 hover:text-amber-300"
            >
              <Smartphone className="h-4 w-4" />
              Models
            </button>
          )}
        </nav>
      )}

      {/* Modals & Drawers */}
      {showPartyChat && multiplayerStatus && multiplayerStatus.role !== 'offline' && (
        <PartyChatDrawer
          messages={multiplayerStatus.party_chat}
          roster={multiplayerStatus.roster}
          localPeerId={multiplayerStatus.local_peer_id}
          onSendMessage={handleSendPartyChat}
          onClose={() => setShowPartyChat(false)}
        />
      )}

      {showMultiplayerModal && multiplayerStatus && (
        <MultiplayerModal
          status={multiplayerStatus}
          activeCampaign={snapshot?.state ?? null}
          mpSettings={settingsView?.settings.multiplayer ?? DEFAULT_MP_SETTINGS}
          canReconnect={canReconnectGuest}
          onStatusUpdated={(next) => setMultiplayerStatus(next)}
          onGuestJoined={syncGuestSnapshotFromBackend}
          onClose={() => setShowMultiplayerModal(false)}
        />
      )}

      {levelUpTarget && (
        <LevelUpModal
          character={levelUpTarget}
          onConfirm={handleLevelUpConfirm}
          onClose={() => setLevelUpTarget(null)}
        />
      )}

      {showSettings && (
        <SettingsModal
          activeCampaign={activeCampaign}
          initialTab={settingsInitialTab}
          onClose={() => setShowSettings(false)}
          onSettingsUpdated={(v) => {
            setSettingsView(v);
            void api
              .probeArtBackends()
              .then(setArtBackendStatus)
              .catch(() => {});
          }}
          onCampaignImported={async (id) => {
            await refreshCampaignList();
            await loadCampaignById(id);
            setShowSettings(false);
          }}
        />
      )}
    </div>
  );
}
export default App;
