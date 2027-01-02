import { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Dices,
  Flame,
  Lock,
  Moon,
  RefreshCw,
  RotateCcw,
  Send,
  ShieldAlert,
  Sparkles,
  Square,
  Sun,
} from 'lucide-react';
import type {
  CampaignSnapshotResponse,
  GameEvent,
  MultiplayerStatusSnapshot,
  PendingRoll,
  RollMode,
  RollOutcome,
  SceneArtResponse,
  WorldChronicle,
} from '../../types/ipc';
import { formatSnakeLabel, resolveActiveTimeline } from '../../lib/srd';
import { CombatTracker } from './CombatTracker';
import { SceneBackdrop, moodAmbientGradient } from '../visuals/SceneBackdrop';
import { DiceTray3D, type ActiveDiceRoll } from '../dice/DiceTray3D';
import { PartyIntentBar } from '../multiplayer/PartyIntentBar';

interface PlayViewProps {
  snapshot: CampaignSnapshotResponse;
  chronicles: WorldChronicle[];
  activeCharacterId: string;
  selectedContinuityId: string | null;
  onSelectContinuityId: (id: string | null) => void;
  graphicsModular?: boolean;
  dice3dEnabled?: boolean;
  activeDiceRoll?: ActiveDiceRoll | null;
  aiArtEnabled?: boolean;
  aiArt?: SceneArtResponse | null;
  onDeviceArtUrl?: string | null;
  aiArtLoading?: boolean;
  aiArtError?: string | null;
  onGenerateAiArt?: (forceRegenerate?: boolean) => void;
  onCancelAiArt?: () => void;
  isStreaming: boolean;
  isCancelling?: boolean;
  streamingText: string;
  streamingStatus?: string | null;
  streamingTurnIndex: number | null;
  pendingRoll: PendingRoll | null;
  lastEngineNotes: string[];
  lastRejectedTools: string[];
  lastParseWarning: string | null;
  onSubmitTurn: (input: string, toneCue: string | null) => Promise<void>;
  onCancelGeneration: () => Promise<void>;
  onRewind: () => Promise<void>;
  onRegenerate: (toneCue: string | null) => Promise<void>;
  onShortRest: (hitDice: number) => Promise<void>;
  onLongRest: () => Promise<void>;
  onRollDice: (expr: string, mode: RollMode, label?: string) => Promise<RollOutcome | null>;
  onAdvanceCombatTurn: () => Promise<void>;
  onEndCombat: () => Promise<void>;
  multiplayerStatus?: MultiplayerStatusSnapshot | null;
  chatUnreadCount?: number;
  hostOverrideNotice?: string | null;
  onTogglePartyReady?: (ready: boolean) => Promise<void>;
  onTriggerPartyTurn?: (forceUnready: boolean) => Promise<void>;
  onHostOverrideCombat?: (skipTurn: boolean, overrideIntent: string | null) => Promise<void>;
  onOpenMultiplayerLobby?: () => void;
  onOpenPartyChat?: () => void;
}

const TONE_CUES = [
  { id: '', label: 'Default Persona Tone' },
  { id: 'Heighten suspense and sensory tension.', label: 'Tense & Suspenseful' },
  { id: 'Emphasize character banter and levity.', label: 'Light & Banter' },
  { id: 'Focus on crisp tactical positioning and stakes.', label: 'Tactical Focus' },
  { id: 'Lean into ancient mystery and lore callbacks.', label: 'Lore & Mystery' },
];

export function PlayView({
  snapshot,
  chronicles,
  activeCharacterId,
  selectedContinuityId,
  onSelectContinuityId,
  graphicsModular = true,
  dice3dEnabled = true,
  activeDiceRoll = null,
  aiArtEnabled = false,
  aiArt = null,
  onDeviceArtUrl = null,
  aiArtLoading = false,
  aiArtError = null,
  onGenerateAiArt,
  onCancelAiArt,
  isStreaming,
  isCancelling = false,
  streamingText,
  streamingStatus = null,
  streamingTurnIndex,
  pendingRoll,
  lastEngineNotes,
  lastRejectedTools,
  lastParseWarning,
  onSubmitTurn,
  onCancelGeneration,
  onRewind,
  onRegenerate,
  onShortRest,
  onLongRest,
  onRollDice,
  onAdvanceCombatTurn,
  onEndCombat,
  multiplayerStatus = null,
  chatUnreadCount = 0,
  hostOverrideNotice = null,
  onTogglePartyReady,
  onTriggerPartyTurn,
  onHostOverrideCombat,
  onOpenMultiplayerLobby,
  onOpenPartyChat,
}: PlayViewProps) {
  const [input, setInput] = useState('');
  const [toneCue, setToneCue] = useState('');
  const [shortRestOpen, setShortRestOpen] = useState(false);
  const [hitDiceToSpend, setHitDiceToSpend] = useState(1);
  const [diceExpr, setDiceExpr] = useState('1d20');
  const [rollMode, setRollMode] = useState<RollMode>('normal');
  const [lastManualRoll, setLastManualRoll] = useState<{
    label: string;
    outcome: RollOutcome;
  } | null>(null);
  const [diceTrayOpen, setDiceTrayOpen] = useState(false);
  const [actionBusy, setActionBusy] = useState(false);

  const lastRollIdRef = useRef<number | null>(null);
  useEffect(() => {
    if (dice3dEnabled && activeDiceRoll && activeDiceRoll.id !== lastRollIdRef.current) {
      lastRollIdRef.current = activeDiceRoll.id;
      setDiceTrayOpen(true);
    }
  }, [activeDiceRoll, dice3dEnabled]);

  const logEndRef = useRef<HTMLDivElement | null>(null);
  const campaign = snapshot.state;
  const isIronman = campaign.difficulty === 'ironman';
  const inCombat = campaign.mode.mode === 'combat';
  const mpRole = multiplayerStatus?.role ?? 'offline';
  const isGuest = mpRole === 'guest';
  const isHost = mpRole === 'host';
  const isMultiplayer = mpRole !== 'offline';
  const hasConnectedGuests =
    isHost && (multiplayerStatus?.roster.some((p) => !p.is_host && p.connected) ?? false);
  const isCombatStrict =
    isMultiplayer && multiplayerStatus?.turn_input_mode === 'combat_strict_initiative';
  const isGuestWaitingInCombat =
    isGuest &&
    isCombatStrict &&
    multiplayerStatus?.active_combatant_id !== multiplayerStatus?.assigned_character_id;
  const activeChar =
    campaign.party.find((p) => p.id === activeCharacterId) ?? campaign.party[0];

  const activeEvents = useMemo(
    () => resolveActiveTimeline(snapshot.events),
    [snapshot.events],
  );

  // Group events cleanly for narrative display
  const timelineBlocks = useMemo(() => buildTimelineBlocks(activeEvents), [activeEvents]);

  useEffect(() => {
    logEndRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [timelineBlocks.length, streamingText, isStreaming]);

  async function handleSubmit(e?: React.FormEvent) {
    e?.preventDefault();
    const trimmed = input.trim();
    if (!trimmed || isStreaming || isGuestWaitingInCombat) return;
    setInput('');
    await onSubmitTurn(trimmed, toneCue || null);
  }

  async function handleQuickAction(action: string) {
    if (isStreaming || isGuestWaitingInCombat) return;
    await onSubmitTurn(action, toneCue || null);
  }

  async function handleManualRoll(
    exprOverride?: string,
    labelOverride?: string,
    modeOverride?: RollMode,
  ) {
    setActionBusy(true);
    try {
      const expr = (exprOverride ?? diceExpr).trim() || '1d20';
      const outcome = await onRollDice(expr, modeOverride ?? rollMode, labelOverride);
      if (outcome) {
        setLastManualRoll({ label: labelOverride ?? expr, outcome });
      }
    } finally {
      setActionBusy(false);
    }
  }

  async function handleShortRestConfirm() {
    setActionBusy(true);
    try {
      await onShortRest(hitDiceToSpend);
      setShortRestOpen(false);
    } finally {
      setActionBusy(false);
    }
  }

  return (
    <div className="flex h-full flex-col overflow-hidden">
      {/* Dual-Mode Scene Backdrop (3-Layer Offline Modular + Optional Async AI Scene Art) */}
      <SceneBackdrop
        scene={campaign.current_scene}
        dmPersonaName={campaign.persona.name}
        turnIndex={campaign.turn_index}
        graphicsModular={graphicsModular}
        aiArtEnabled={isGuest ? false : aiArtEnabled}
        aiArt={aiArt}
        onDeviceArtUrl={isGuest ? null : onDeviceArtUrl}
        aiArtLoading={isGuest ? false : aiArtLoading}
        aiArtError={isGuest ? null : aiArtError}
        onGenerateAiArt={isGuest ? undefined : onGenerateAiArt}
        onCancelAiArt={isGuest ? undefined : onCancelAiArt}
      />

      {/* Permadeath Banner */}
      {campaign.permadeath_triggered && (
        <div className="flex items-center gap-2 border-b border-red-500/40 bg-red-950/60 px-4 py-2 text-xs text-red-200">
          <ShieldAlert className="h-4 w-4 text-red-400 shrink-0" />
          <span>
            <strong>Ironman Permadeath Triggered.</strong> A hero has fallen permanently. You may
            immortalize them in the Chronicle &amp; Legacy tab.
          </span>
        </div>
      )}

      {/* Main Scrollable Feed */}
      <div
        className="flex-1 overflow-y-auto px-2.5 py-3 sm:px-4 sm:py-4 space-y-3 sm:space-y-4 transition-[background-image] duration-700"
        style={
          graphicsModular
            ? { backgroundImage: moodAmbientGradient(campaign.current_scene.mood) }
            : undefined
        }
      >
        {/* Combat Tracker */}
        {inCombat && campaign.mode.mode === 'combat' && (
          <CombatTracker
            combat={campaign.mode}
            busy={isStreaming || actionBusy}
            readOnly={isGuest}
            onAdvanceTurn={async () => {
              setActionBusy(true);
              try {
                await onAdvanceCombatTurn();
              } finally {
                setActionBusy(false);
              }
            }}
            onEndCombat={async () => {
              setActionBusy(true);
              try {
                await onEndCombat();
              } finally {
                setActionBusy(false);
              }
            }}
          />
        )}

        {/* Opening Banner if Turn 0 */}
        {timelineBlocks.length === 0 && !isStreaming && (
          <div className="rounded-xl border border-amber-500/25 bg-gradient-to-br from-obsidian-900 to-obsidian-850 p-6 text-center">
            <Sparkles className="mx-auto h-7 w-7 text-amber-400" />
            <h2 className="mt-2 font-serif text-xl font-semibold text-parchment-50">
              {campaign.title}
            </h2>
            <p className="mx-auto mt-1.5 max-w-lg text-sm text-parchment-300">
              Your party stands ready in the {formatSnakeLabel(campaign.current_scene.biome)}.
              Describe your opening action below or choose a quick prompt to begin Turn 1.
            </p>
          </div>
        )}

        {/* Active Narrative Log */}
        {timelineBlocks.map((block) => (
          <article
            key={block.key}
            className="rounded-xl border border-obsidian-800 bg-obsidian-900/75 p-4 shadow-sm space-y-3"
          >
            <div className="flex items-center justify-between gap-2 text-[11px] text-parchment-400">
              <span className="font-mono uppercase tracking-wider text-amber-400/90">
                Turn {block.turnIndex}
              </span>
              {block.sceneLabel && <span>{block.sceneLabel}</span>}
            </div>

            {block.playerIntent && (
              <div className="rounded-lg border border-obsidian-700/80 bg-obsidian-950/70 px-3 py-2 text-xs text-parchment-200">
                <span className="mr-1.5 font-semibold text-amber-300">You:</span>
                {block.playerIntent}
              </div>
            )}

            {block.narrative && (
              <div className="narrative-prose whitespace-pre-wrap text-[15px] text-parchment-100">
                {block.narrative}
              </div>
            )}

            {block.mechanicalNotes.length > 0 && (
              <div className="flex flex-wrap gap-1.5 pt-1">
                {block.mechanicalNotes.map((note, idx) => (
                  <span
                    key={idx}
                    className={`rounded-md border px-2 py-0.5 font-mono text-[11px] ${note.tone}`}
                  >
                    {note.text}
                  </span>
                ))}
              </div>
            )}
          </article>
        ))}

        {/* Live Streaming Card */}
        {isStreaming && (
          <article className="rounded-xl border border-amber-500/40 bg-obsidian-900 p-4 shadow-md space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="inline-flex items-center gap-2 font-mono text-amber-300">
                <span className="h-2 w-2 rounded-full bg-amber-400 animate-ping" />
                {streamingStatus
                  ? `Turn ${streamingTurnIndex ?? campaign.turn_index + 1} · ${streamingStatus}`
                  : `Streaming Turn ${streamingTurnIndex ?? campaign.turn_index + 1}...`}
              </span>
              {isGuest ? (
                <span className="rounded-lg border border-sky-500/40 bg-sky-500/15 px-2.5 py-1 text-[11px] font-semibold text-sky-200">
                  Live from Host
                </span>
              ) : (
                <button
                  type="button"
                  disabled={isCancelling}
                  onClick={onCancelGeneration}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-red-500/50 bg-red-500/15 px-2.5 py-1 text-xs font-semibold text-red-200 transition hover:bg-red-500/25 disabled:opacity-50"
                >
                  <Square className="h-3 w-3 fill-current" />
                  {isCancelling ? 'Stopping...' : 'Stop Generating'}
                </button>
              )}
            </div>
            <div className="narrative-prose whitespace-pre-wrap text-[15px] text-parchment-100">
              {streamingText || (
                <span className="text-parchment-400 italic">
                  {streamingStatus ?? 'The Dungeon Master considers your attempt...'}
                </span>
              )}
              <span className="ml-0.5 inline-block h-4 w-1.5 animate-pulse bg-amber-400 align-middle" />
            </div>
            {streamingText && streamingStatus && streamingStatus !== 'Narrating scene...' && (
              <div className="flex items-center gap-2 border-t border-obsidian-800/80 pt-2 font-mono text-[11px] text-amber-300/90">
                <span className="h-1.5 w-1.5 rounded-full bg-amber-400 animate-pulse" />
                <span>{streamingStatus}</span>
              </div>
            )}
          </article>
        )}

        {/* Latest Adjudication / Parse Warnings */}
        {!isStreaming &&
          (lastEngineNotes.length > 0 || lastRejectedTools.length > 0 || lastParseWarning) && (
            <div className="space-y-1.5 text-xs">
              {lastEngineNotes.length > 0 && (
                <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/80 p-3 space-y-1">
                  {lastEngineNotes.map((note, i) => (
                    <div key={i} className="text-emerald-300 font-mono">
                      • {note}
                    </div>
                  ))}
                </div>
              )}
              {(lastRejectedTools.length > 0 || lastParseWarning) && (
                <details className="rounded-lg border border-obsidian-800 bg-obsidian-950/60 px-3 py-2 text-[11px] text-parchment-400">
                  <summary className="cursor-pointer select-none font-mono text-parchment-400 hover:text-parchment-200">
                    Rules engine ignored{' '}
                    {lastRejectedTools.length + (lastParseWarning ? 1 : 0)}{' '}
                    model{' '}
                    {lastRejectedTools.length + (lastParseWarning ? 1 : 0) === 1
                      ? 'note'
                      : 'notes'}
                  </summary>
                  <div className="mt-2 space-y-1 font-mono text-amber-300/90">
                    {lastRejectedTools.map((rej, i) => (
                      <div key={i} className="flex items-start gap-1.5">
                        <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" />
                        <span>{rej}</span>
                      </div>
                    ))}
                    {lastParseWarning && (
                      <div className="flex items-start gap-1.5">
                        <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" />
                        <span>{lastParseWarning}</span>
                      </div>
                    )}
                  </div>
                </details>
              )}
            </div>
          )}

        {/* Pending Roll Prompt from DM */}
        {!isStreaming && pendingRoll && (
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-xs">
            <div>
              <span className="font-semibold text-amber-200">
                Requested Check: {formatSnakeLabel(pendingRoll.stat)} (DC {pendingRoll.dc})
              </span>
              <p className="text-parchment-300">{pendingRoll.reason}</p>
            </div>
            <button
              type="button"
              disabled={actionBusy}
              onClick={() =>
                handleManualRoll('1d20', `${formatSnakeLabel(pendingRoll.stat)} (DC ${pendingRoll.dc})`)
              }
              className="inline-flex items-center gap-1.5 rounded-lg bg-amber-500 px-3 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
            >
              <Dices className="h-3.5 w-3.5" />
              Roll d20
            </button>
          </div>
        )}

        <div ref={logEndRef} />
      </div>

      {/* Collapsible WebGL 3D Dice Tray (synced 1:1 to rpg-core RNG) */}
      {dice3dEnabled && diceTrayOpen && (
        <div className="border-t border-obsidian-800 bg-obsidian-950/90 px-4 py-2.5">
          <DiceTray3D
            activeRoll={activeDiceRoll}
            busy={actionBusy}
            onRollQuickDie={async (expr, mode, label) => {
              await handleManualRoll(expr, label, mode);
            }}
            onClose={() => setDiceTrayOpen(false)}
          />
        </div>
      )}

      {/* Bottom Controls Deck */}
      <div className="sm-safe-bottom border-t border-obsidian-800 bg-obsidian-900/95 px-4 py-3 space-y-2.5">
        {/* Multiplayer Party Intent Bar */}
        {isMultiplayer &&
          multiplayerStatus &&
          onTogglePartyReady &&
          onTriggerPartyTurn &&
          onHostOverrideCombat &&
          onOpenMultiplayerLobby &&
          onOpenPartyChat && (
            <PartyIntentBar
              status={multiplayerStatus}
              campaign={campaign}
              isStreaming={isStreaming}
              busy={actionBusy}
              chatUnreadCount={chatUnreadCount}
              hostOverrideNotice={hostOverrideNotice}
              onToggleReady={onTogglePartyReady}
              onTriggerPartyTurn={onTriggerPartyTurn}
              onHostOverrideCombat={onHostOverrideCombat}
              onOpenLobby={onOpenMultiplayerLobby}
              onOpenChat={onOpenPartyChat}
            />
          )}

        {/* Quick Actions Chips */}
        {campaign.last_quick_actions.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-[11px] font-medium text-parchment-400 mr-1">Quick:</span>
            {campaign.last_quick_actions.map((action, idx) => (
              <button
                key={idx}
                type="button"
                disabled={isStreaming || isGuestWaitingInCombat}
                onClick={() => handleQuickAction(action)}
                className="rounded-full border border-obsidian-600 bg-obsidian-850 px-3 py-1 text-xs text-parchment-200 transition hover:border-amber-500/50 hover:bg-obsidian-800 hover:text-amber-200 disabled:opacity-40"
              >
                {action}
              </button>
            ))}
          </div>
        )}

        {/* Utility Toolbar: Rewind, Regenerate, Rests, Quick Dice */}
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
          <div className="flex flex-wrap items-center gap-1.5">
            {/* Rewind */}
            <button
              type="button"
              disabled={isGuest || isStreaming || isIronman || campaign.turn_index === 0 || actionBusy}
              onClick={async () => {
                setActionBusy(true);
                try {
                  await onRewind();
                } finally {
                  setActionBusy(false);
                }
              }}
              title={
                isGuest
                  ? 'Host-only in multiplayer'
                  : isIronman
                    ? 'Permanently locked in Ironman difficulty'
                    : 'Rewind the last turn (append-only event log)'
              }
              className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-200 transition hover:border-obsidian-500 disabled:opacity-40"
            >
              {isIronman ? <Lock className="h-3.5 w-3.5 text-red-400" /> : <RotateCcw className="h-3.5 w-3.5" />}
              Rewind
            </button>

            {/* Regenerate */}
            <button
              type="button"
              disabled={isGuest || isStreaming || isIronman || campaign.turn_index === 0 || actionBusy}
              onClick={() => onRegenerate(toneCue || null)}
              title={
                isGuest
                  ? 'Host-only in multiplayer'
                  : isIronman
                    ? 'Permanently locked in Ironman difficulty'
                    : 'Rewind and re-stream the last player intent'
              }
              className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-200 transition hover:border-obsidian-500 disabled:opacity-40"
            >
              {isIronman ? <Lock className="h-3.5 w-3.5 text-red-400" /> : <RefreshCw className="h-3.5 w-3.5" />}
              Regenerate
            </button>

            <div className="h-4 w-px bg-obsidian-700 mx-0.5" />

            {/* Short Rest */}
            <div className="relative">
              <button
                type="button"
                disabled={isStreaming || inCombat || actionBusy}
                onClick={() => setShortRestOpen((o) => !o)}
                title={inCombat ? 'Cannot rest during combat' : 'Spend Hit Dice on a Short Rest'}
                className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-200 transition hover:border-amber-500/40 disabled:opacity-40"
              >
                <Sun className="h-3.5 w-3.5 text-amber-400" />
                Short Rest
              </button>
              {shortRestOpen && (
                <div className="absolute bottom-10 left-0 z-20 w-56 rounded-xl border border-obsidian-600 bg-obsidian-900 p-3 shadow-xl space-y-2">
                  <div className="text-xs font-semibold text-parchment-100">
                    Short Rest ({activeChar?.name})
                  </div>
                  <div className="text-[11px] text-parchment-400">
                    Hit Dice available: {activeChar?.hit_dice_remaining ?? 0}/
                    {activeChar?.hit_dice_total ?? 1}
                  </div>
                  <div className="flex items-center justify-between gap-2">
                    <label className="text-xs text-parchment-300">Spend dice:</label>
                    <input
                      type="number"
                      min={0}
                      max={activeChar?.hit_dice_remaining ?? 0}
                      value={hitDiceToSpend}
                      onChange={(e) => setHitDiceToSpend(Math.max(0, Number(e.target.value)))}
                      className="w-16 rounded border border-obsidian-600 bg-obsidian-950 px-2 py-1 text-center font-mono text-xs text-parchment-100"
                    />
                  </div>
                  <div className="flex justify-end gap-1.5 pt-1">
                    <button
                      type="button"
                      onClick={() => setShortRestOpen(false)}
                      className="rounded px-2 py-1 text-xs text-parchment-400 hover:text-parchment-200"
                    >
                      Cancel
                    </button>
                    <button
                      type="button"
                      disabled={actionBusy}
                      onClick={handleShortRestConfirm}
                      className="inline-flex items-center gap-1 rounded bg-amber-500 px-2.5 py-1 text-xs font-semibold text-obsidian-950 hover:bg-amber-400"
                    >
                      <Flame className="h-3 w-3" />
                      Rest
                    </button>
                  </div>
                </div>
              )}
            </div>

            {/* Long Rest */}
            <button
              type="button"
              disabled={isStreaming || inCombat || actionBusy}
              onClick={async () => {
                setActionBusy(true);
                try {
                  await onLongRest();
                } finally {
                  setActionBusy(false);
                }
              }}
              title={inCombat ? 'Cannot rest during combat' : 'Take a full Long Rest (HP, slots, hit dice)'}
              className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-200 transition hover:border-indigo-500/40 disabled:opacity-40"
            >
              <Moon className="h-3.5 w-3.5 text-indigo-300" />
              Long Rest
            </button>
          </div>

          {/* Quick Dice Roller */}
          <div className="flex flex-wrap items-center gap-1.5">
            <input
              type="text"
              value={diceExpr}
              onChange={(e) => setDiceExpr(e.target.value)}
              className="w-20 rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1 font-mono text-xs text-parchment-100 focus:border-amber-500 focus:outline-none"
              placeholder="1d20+3"
            />
            <select
              value={rollMode}
              onChange={(e) => setRollMode(e.target.value as RollMode)}
              className="rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1 text-xs text-parchment-200"
            >
              <option value="normal">Normal</option>
              <option value="advantage">Adv</option>
              <option value="disadvantage">Dis</option>
            </select>
            <button
              type="button"
              disabled={actionBusy}
              onClick={() => handleManualRoll()}
              className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2.5 py-1 text-xs font-medium text-amber-200 hover:bg-amber-500/25"
            >
              <Dices className="h-3.5 w-3.5" />
              Roll
            </button>
            {dice3dEnabled && (
              <button
                type="button"
                onClick={() => setDiceTrayOpen((v) => !v)}
                title={diceTrayOpen ? 'Hide 3D Dice Tray' : 'Open WebGL 3D Dice Tray'}
                className={`inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-xs font-medium transition ${
                  diceTrayOpen
                    ? 'border-amber-400/60 bg-amber-500/20 text-amber-100'
                    : 'border-obsidian-700 bg-obsidian-950 text-parchment-200 hover:border-amber-500/40 hover:text-amber-200'
                }`}
              >
                <Dices className="h-3.5 w-3.5" />
                3D Tray
              </button>
            )}
            {lastManualRoll && (
              <span
                className={`rounded-md border px-2 py-1 font-mono text-[11px] ${
                  lastManualRoll.outcome.is_nat_20
                    ? 'border-amber-400 bg-amber-500/20 text-amber-200'
                    : lastManualRoll.outcome.is_nat_1
                      ? 'border-red-500 bg-red-500/20 text-red-200'
                      : 'border-obsidian-700 bg-obsidian-950 text-parchment-200'
                }`}
              >
                {lastManualRoll.label}: <strong>{lastManualRoll.outcome.total}</strong> [
                {lastManualRoll.outcome.kept.join(',')}]
              </span>
            )}
          </div>
        </div>

        {/* Optional Tone Cue & Continuity Seed Row (Host / Solo only) */}
        {!isGuest && (
          <div className="flex flex-wrap items-center gap-2 text-[11px]">
            <select
              value={toneCue}
              onChange={(e) => setToneCue(e.target.value)}
              className="rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-1 text-parchment-300 focus:border-amber-500 focus:outline-none"
            >
              {TONE_CUES.map((c) => (
                <option key={c.id} value={c.id}>
                  Tone: {c.label}
                </option>
              ))}
            </select>

            {chronicles.length > 0 && (
              <select
                value={selectedContinuityId ?? ''}
                onChange={(e) => onSelectContinuityId(e.target.value || null)}
                className="rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-1 text-parchment-300 focus:border-amber-500 focus:outline-none"
              >
                <option value="">Continuity Seed: None</option>
                {chronicles.map((ch) => (
                  <option key={ch.id} value={ch.id}>
                    World Seed: {ch.campaign_title}
                  </option>
                ))}
              </select>
            )}
          </div>
        )}

        {/* Action Composer */}
        <form onSubmit={handleSubmit} className="flex items-end gap-2">
          <textarea
            rows={2}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                void handleSubmit();
              }
            }}
            disabled={isStreaming || isGuestWaitingInCombat}
            placeholder={
              isGuestWaitingInCombat
                ? 'Waiting for your turn in combat initiative...'
                : isGuest && isCombatStrict
                  ? 'Describe your combat turn action...'
                  : isGuest
                    ? 'Queue your party intent for this turn...'
                    : hasConnectedGuests && !isCombatStrict
                      ? 'Queue your intent alongside your party (then Resolve Party Turn)...'
                      : 'Describe what you attempt...'
            }
            className="min-w-0 flex-1 resize-none rounded-xl border border-obsidian-700 bg-obsidian-950 px-3 py-2 text-sm text-parchment-100 placeholder:text-parchment-400 focus:border-amber-500 focus:outline-none disabled:opacity-50 sm:px-3.5 sm:py-2.5"
          />

          {isStreaming ? (
            isGuest ? (
              <div className="inline-flex h-11 shrink-0 items-center rounded-xl border border-sky-500/40 bg-sky-500/15 px-3 text-xs font-semibold text-sky-200">
                Streaming...
              </div>
            ) : (
              <button
                type="button"
                disabled={isCancelling}
                onClick={onCancelGeneration}
                className="touch-target inline-flex h-11 shrink-0 items-center gap-1.5 rounded-xl bg-red-600 px-3.5 sm:px-4 text-sm font-semibold text-white transition hover:bg-red-500 disabled:opacity-50"
              >
                <Square className="h-4 w-4 fill-current" />
                {isCancelling ? 'Stopping...' : 'Stop'}
              </button>
            )
          ) : (
            <button
              type="submit"
              disabled={!input.trim() || isGuestWaitingInCombat}
              className="touch-target inline-flex h-11 shrink-0 items-center gap-1.5 rounded-xl bg-amber-500 px-3.5 sm:px-4 text-sm font-semibold text-obsidian-950 transition hover:bg-amber-400 disabled:opacity-40"
            >
              <Send className="h-4 w-4" />
              {isGuest
                ? isCombatStrict
                  ? 'Submit Turn'
                  : 'Queue'
                : hasConnectedGuests && !isCombatStrict
                  ? 'Queue'
                  : 'Act'}
            </button>
          )}
        </form>
      </div>
    </div>
  );
}

interface TimelineBlock {
  key: string;
  turnIndex: number;
  playerIntent: string | null;
  narrative: string | null;
  sceneLabel: string | null;
  mechanicalNotes: Array<{ text: string; tone: string }>;
}

function buildTimelineBlocks(events: GameEvent[]): TimelineBlock[] {
  const blocks: TimelineBlock[] = [];
  let current: TimelineBlock | null = null;

  for (const ev of events) {
    if (ev.payload.type === 'campaign_created' || ev.payload.type === 'turn_rewound') {
      continue;
    }

    if (ev.payload.type === 'turn_narrative') {
      current = {
        key: `ev_${ev.seq}`,
        turnIndex: ev.turn_index,
        playerIntent: ev.payload.player_intent,
        narrative: ev.payload.narrative,
        sceneLabel: `${formatSnakeLabel(ev.payload.scene.biome)} · ${formatSnakeLabel(ev.payload.scene.mood)}`,
        mechanicalNotes: [],
      };
      blocks.push(current);
      continue;
    }

    if (!current || current.turnIndex !== ev.turn_index) {
      current = {
        key: `sys_${ev.seq}`,
        turnIndex: ev.turn_index,
        playerIntent: null,
        narrative: null,
        sceneLabel: null,
        mechanicalNotes: [],
      };
      blocks.push(current);
    }

    const note = describeMechanicalEvent(ev);
    if (note) {
      current.mechanicalNotes.push(note);
    }
  }

  return blocks;
}

function describeMechanicalEvent(ev: GameEvent): { text: string; tone: string } | null {
  const p = ev.payload;
  switch (p.type) {
    case 'dice_rolled':
      return {
        text: `🎲 ${p.label}: ${p.outcome.total} [${p.outcome.kept.join(',')}]`,
        tone: p.outcome.is_nat_20
          ? 'border-amber-400/50 bg-amber-500/15 text-amber-200'
          : p.outcome.is_nat_1
            ? 'border-red-500/50 bg-red-500/15 text-red-200'
            : 'border-obsidian-700 bg-obsidian-950 text-parchment-200',
      };
    case 'damage_applied':
      return {
        text: `⚔ ${p.target_id} took ${p.amount} dmg`,
        tone: 'border-red-500/40 bg-red-500/10 text-red-300',
      };
    case 'healing_applied':
      return {
        text: `✦ ${p.target_id} healed +${p.amount} HP`,
        tone: 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300',
      };
    case 'condition_changed':
      return {
        text: `${p.added ? '+' : '-'} ${formatSnakeLabel(p.condition)} (${p.target_id})`,
        tone: 'border-purple-500/40 bg-purple-500/10 text-purple-300',
      };
    case 'combat_started':
      return {
        text: `⚔ Combat started (${p.combatants.length} combatants)`,
        tone: 'border-red-500/40 bg-red-500/15 text-red-200',
      };
    case 'combat_ended':
      return {
        text: `⚑ Combat ended`,
        tone: 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300',
      };
    case 'gold_changed':
      return {
        text: `🪙 ${p.delta >= 0 ? '+' : ''}${p.delta} gp`,
        tone: 'border-amber-500/40 bg-amber-500/10 text-amber-300',
      };
    case 'xp_awarded':
      return {
        text: `★ +${p.amount} XP`,
        tone: 'border-amber-500/40 bg-amber-500/10 text-amber-300',
      };
    case 'rest_taken':
      return {
        text: `${p.kind.kind === 'long_rest' ? '🌙 Long Rest' : '☀ Short Rest'}: +${p.hp_restored} HP`,
        tone: 'border-indigo-500/40 bg-indigo-500/10 text-indigo-200',
      };
    case 'character_leveled_up':
      return {
        text: `⬆ Level ${p.new_level}! (+${p.hp_gained} Max HP)`,
        tone: 'border-amber-400/60 bg-amber-500/20 text-amber-200',
      };
    case 'quest_updated':
      return {
        text: `${p.completed ? '✓ Quest Complete' : '📜 Quest'}: ${p.quest}`,
        tone: 'border-sky-500/40 bg-sky-500/10 text-sky-200',
      };
    case 'party_member_joined':
      return {
        text: `🛡 ${p.character.name} (${formatSnakeLabel(p.character.class)}) joined the party`,
        tone: 'border-emerald-500/45 bg-emerald-500/15 text-emerald-200',
      };
    default:
      return null;
  }
}
