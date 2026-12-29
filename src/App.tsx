import { useCallback, useEffect, useRef, useState } from 'react';
import {
  BookOpen,
  Flame,
  Lock,
  PanelRight,
  Plus,
  ScrollText,
  Settings,
  Smartphone,
  Swords,
} from 'lucide-react';
import type {
  AudioSettings,
  CampaignRecord,
  CampaignSnapshotResponse,
  CampaignState,
  CharacterSheet,
  CodexEntry,
  LevelUpSpec,
  PendingRoll,
  PublicSettingsView,
  RollMode,
  SceneArtResponse,
  SceneDescriptor,
  TurnStreamEvent,
  UsageStats,
  WorldChronicle,
} from './types/ipc';
import { formatError, formatSnakeLabel } from './lib/srd';
import { api, isTauriRuntime } from './lib/tauri';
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

type MainTab = 'play' | 'forge' | 'chronicle';

const DEFAULT_AUDIO_SETTINGS: AudioSettings = {
  muted: false,
  master_volume: 0.7,
  ambience_volume: 0.45,
  sfx_volume: 0.8,
  dice_3d_enabled: true,
};

const EMPTY_USAGE: UsageStats = {
  prompt_tokens: 0,
  completion_tokens: 0,
  total_tokens: 0,
  estimated_cost_usd: null,
  usage_estimated: false,
};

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
  const [aiArtLoading, setAiArtLoading] = useState(false);
  const [aiArtError, setAiArtError] = useState<string | null>(null);
  const artReqCounterRef = useRef(0);

  const [globalError, setGlobalError] = useState<string | null>(null);
  const [initializing, setInitializing] = useState(true);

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
  const currentScene = snapshot?.state.current_scene ?? null;
  useEffect(() => {
    if (currentScene && !showWizard) {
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
  ]);

  const requestSceneArt = useCallback(
    async (scene: SceneDescriptor, customPrompt: string | null, forceRegenerate = false) => {
      const reqId = ++artReqCounterRef.current;
      setAiArtError(null);
      setAiArtLoading(true);
      try {
        const res = await api.generateSceneArt({
          scene,
          custom_prompt: customPrompt,
          force_regenerate: forceRegenerate,
        });
        if (reqId === artReqCounterRef.current) {
          setAiArt(res);
        }
      } catch (err) {
        if (reqId === artReqCounterRef.current) {
          const msg = formatError(err);
          if (!msg.includes('[cancelled]')) {
            setAiArtError(msg);
          }
        }
      } finally {
        if (reqId === artReqCounterRef.current) {
          setAiArtLoading(false);
        }
      }
    },
    [],
  );

  // Instant SQLite cache check whenever scene or image prompt changes
  useEffect(() => {
    if (!currentScene || showWizard) return;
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
      const [settings, list] = await Promise.all([
        api.getAppSettings(),
        api.listCampaigns(),
      ]);
      setSettingsView(settings);
      setCampaigns(list);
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
    if (!snapshot) return;
    setGlobalError(null);
    setIsStreaming(true);
    setIsCancelling(false);
    setStreamingText('');
    setStreamingStatus(null);
    setLastEngineNotes([]);
    setLastRejectedTools([]);
    setLastParseWarning(null);
    try {
      await api.submitTurn(
        {
          campaign_id: snapshot.state.campaign_id,
          player_input: playerInput,
          active_character_id: activeCharacterId || null,
          continuity_chronicle_id: selectedContinuityId,
          dynamic_tone_cue: toneCue,
        },
        handleStreamEvent,
      );
      const prevLastSeq = snapshot.state.last_active_seq;
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
      setSnapshot(fresh);
      // Sync 3D Dice Tray to any new authoritative rpg-core dice_rolled event from this turn
      const latestTurnDice = [...fresh.events]
        .reverse()
        .find((ev) => ev.seq > prevLastSeq && ev.payload.type === 'dice_rolled');
      if (latestTurnDice && latestTurnDice.payload.type === 'dice_rolled') {
        setActiveDiceRoll({
          id: diceRollSeqRef.current++,
          label: latestTurnDice.payload.label,
          outcome: latestTurnDice.payload.outcome,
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
      setIsStreaming(false);
      setIsCancelling(false);
      setStreamingText('');
      setStreamingStatus(null);
      setStreamingTurnIndex(null);
    }
  }

  async function handleRegenerate(toneCue: string | null) {
    if (!snapshot) return;
    setGlobalError(null);
    setIsStreaming(true);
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
    if (!snapshot) return;
    setGlobalError(null);
    try {
      const res = await api.takeRest({
        campaign_id: snapshot.state.campaign_id,
        character_id: activeCharacterId || null,
        kind: { kind: 'short_rest', hit_dice_to_spend: hitDice },
      });
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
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
    if (!snapshot) return;
    setGlobalError(null);
    try {
      const res = await api.takeRest({
        campaign_id: snapshot.state.campaign_id,
        character_id: null,
        kind: { kind: 'long_rest' },
      });
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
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
    if (!snapshot) return null;
    setGlobalError(null);
    try {
      const outcome = await api.rollDice({
        campaign_id: snapshot.state.campaign_id,
        actor_id: activeCharacterId || null,
        label: label ?? expr,
        expr,
        mode,
      });
      setActiveDiceRoll({
        id: diceRollSeqRef.current++,
        label: label ?? expr,
        outcome,
        source: 'manual',
      });
      const fresh = await api.loadCampaign(snapshot.state.campaign_id);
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

  async function handleLevelUpConfirm(spec: LevelUpSpec) {
    if (!snapshot || !levelUpTarget) {
      throw new Error('No character selected for level up.');
    }
    const res = await api.levelUpCharacter({
      campaign_id: snapshot.state.campaign_id,
      character_id: levelUpTarget.id,
      spec,
    });
    audioEngine.playCue('level_up');
    setSnapshot(await api.loadCampaign(snapshot.state.campaign_id));
    return res.report;
  }

  const activeCampaign = snapshot?.state ?? null;

  return (
    <div className="flex h-[100dvh] flex-col overflow-hidden bg-obsidian-950 text-parchment-100">
      {/* Top Navigation Bar */}
      <header className="safe-top flex flex-wrap items-center justify-between gap-2 border-b border-obsidian-800 bg-obsidian-900/95 px-2.5 pb-2 sm:px-3.5">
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
                {isTauriRuntime() ? 'Tauri Desktop/Mobile' : 'Browser Preview Mode'}
              </div>
            </div>
          </div>

          {/* Campaign Switcher */}
          {campaigns.length > 0 && !showWizard && (
            <div className="flex items-center gap-1.5 min-w-0">
              <select
                value={activeCampaign?.campaign_id ?? ''}
                onChange={(e) => void loadCampaignById(e.target.value)}
                className="max-w-[135px] truncate rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1 text-xs font-medium text-parchment-100 focus:border-amber-500 focus:outline-none sm:max-w-[230px] sm:px-2.5"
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
          )}

          <button
            type="button"
            onClick={() => setShowWizard(true)}
            title="New Campaign"
            className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2 py-1.5 text-xs font-semibold text-amber-200 transition hover:bg-amber-500/25 sm:px-2.5 sm:py-1"
          >
            <Plus className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">New Campaign</span>
          </button>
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

        {/* Right Utility: Audio Mixer + Token Meter + Drawer + Settings */}
        <div className="flex items-center gap-1.5 sm:gap-2">
          <AudioControl
            audioSettings={settingsView?.settings.audio ?? DEFAULT_AUDIO_SETTINGS}
            currentScene={activeCampaign?.current_scene ?? null}
            onChangeAudio={(next) => void handleUpdateAudioQuick(next)}
          />

          <div className="hidden md:block">
            <TokenBudgetMeter
              usage={snapshot?.session_usage ?? EMPTY_USAGE}
              memory={snapshot?.tiered_memory ?? null}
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
      <main className="relative flex-1 overflow-hidden">
        {initializing ? (
          <div className="flex h-full items-center justify-center text-sm text-parchment-400">
            Loading Forge &amp; Fable...
          </div>
        ) : showWizard || !snapshot ? (
          <CampaignWizard
            graphicsModular={settingsView?.settings.graphics_modular ?? true}
            onCreated={handleCampaignCreated}
            onCancel={campaigns.length > 0 ? () => setShowWizard(false) : undefined}
          />
        ) : mainTab === 'play' ? (
          <div className="flex h-full overflow-hidden">
            <div className="flex-1 min-w-0">
              <PlayView
                snapshot={snapshot}
                chronicles={chronicles}
                activeCharacterId={activeCharacterId}
                selectedContinuityId={selectedContinuityId}
                onSelectContinuityId={setSelectedContinuityId}
                graphicsModular={settingsView?.settings.graphics_modular ?? true}
                dice3dEnabled={settingsView?.settings.audio.dice_3d_enabled ?? true}
                activeDiceRoll={activeDiceRoll}
                aiArtEnabled={
                  Boolean(settingsView?.settings.image_art.enabled) &&
                  settingsView?.settings.image_art.provider_kind !== 'disabled'
                }
                aiArt={aiArt}
                aiArtLoading={aiArtLoading}
                aiArtError={aiArtError}
                onGenerateAiArt={(forceRegen) => {
                  if (snapshot.state.current_scene) {
                    void requestSceneArt(
                      snapshot.state.current_scene,
                      lastImagePrompt,
                      Boolean(forceRegen),
                    );
                  }
                }}
                onCancelAiArt={() => {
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
              />
            </div>

            {/* Desktop Docked Character / Inventory / Codex Drawer */}
            <div className="hidden w-80 shrink-0 lg:block xl:w-96">
              <CharacterDrawer
                campaign={snapshot.state}
                codex={snapshot.codex}
                activeCharacterId={activeCharacterId}
                onSelectCharacter={setActiveCharacterId}
                onOpenLevelUp={(char) => setLevelUpTarget(char)}
                onUpsertCodex={handleUpsertCodex}
              />
            </div>

            {/* Mobile Slide-Over Drawer */}
            {drawerOpenMobile && (
              <div className="fixed inset-0 z-40 flex justify-end bg-black/65 lg:hidden">
                <div className="h-full w-full max-w-sm">
                  <CharacterDrawer
                    campaign={snapshot.state}
                    codex={snapshot.codex}
                    activeCharacterId={activeCharacterId}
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
          className="safe-bottom flex items-center justify-around border-t border-obsidian-800 bg-obsidian-900/95 px-1 pt-1.5 sm:hidden"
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
          <button
            type="button"
            onClick={() => {
              setSettingsInitialTab('mobile_models');
              setShowSettings(true);
            }}
            className="touch-target flex flex-col items-center justify-center gap-0.5 rounded-lg px-3 py-1 text-[10px] font-medium text-parchment-400 hover:text-amber-300"
          >
            <Smartphone className="h-4 w-4" />
            Models
          </button>
        </nav>
      )}

      {/* Modals */}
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
          onSettingsUpdated={(v) => setSettingsView(v)}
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
