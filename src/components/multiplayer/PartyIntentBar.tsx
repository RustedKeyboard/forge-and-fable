import { useState } from 'react';
import {
  Check,
  CheckCircle2,
  Circle,
  Copy,
  Crown,
  FastForward,
  MessageSquare,
  Play,
  ShieldAlert,
  Swords,
  Users,
} from 'lucide-react';
import type { CampaignState, MultiplayerStatusSnapshot } from '../../types/ipc';
import { NatDiagnosticsBadge } from './NatDiagnosticsBadge';

interface PartyIntentBarProps {
  status: MultiplayerStatusSnapshot;
  campaign: CampaignState;
  isStreaming: boolean;
  busy?: boolean;
  chatUnreadCount: number;
  hostOverrideNotice?: string | null;
  onToggleReady: (ready: boolean) => Promise<void>;
  onTriggerPartyTurn: (forceUnready: boolean) => Promise<void>;
  onHostOverrideCombat: (skipTurn: boolean, overrideIntent: string | null) => Promise<void>;
  onOpenLobby: () => void;
  onOpenChat: () => void;
}

export function PartyIntentBar({
  status,
  campaign,
  isStreaming,
  busy = false,
  chatUnreadCount,
  hostOverrideNotice,
  onToggleReady,
  onTriggerPartyTurn,
  onHostOverrideCombat,
  onOpenLobby,
  onOpenChat,
}: PartyIntentBarProps) {
  const [copiedCode, setCopiedCode] = useState(false);
  const [overrideOpen, setOverrideOpen] = useState(false);
  const [overrideInput, setOverrideInput] = useState('');

  if (status.role === 'offline') return null;

  const isHost = status.role === 'host';
  const isCombatMode = status.turn_input_mode === 'combat_strict_initiative';
  const me = status.roster.find((p) => p.peer_id === status.local_peer_id);
  const connectedPeers = status.roster.filter((p) => p.connected);
  const readyCount = connectedPeers.filter((p) => p.ready).length;
  const allReady = connectedPeers.length > 0 && readyCount === connectedPeers.length;

  const activeCombatant =
    campaign.mode.mode === 'combat'
      ? campaign.mode.combatants.find((c) => c.id === status.active_combatant_id) ??
        campaign.mode.combatants[campaign.mode.turn_index] ??
        null
      : null;

  const activeCombatantOwner = activeCombatant
    ? status.roster.find((p) => p.character_id === activeCombatant.id)
    : null;

  const isMyCombatTurn =
    isCombatMode &&
    activeCombatant !== null &&
    (activeCombatant.id === status.assigned_character_id ||
      (isHost && activeCombatant.kind === 'enemy'));

  const queuedActiveCombatIntent = activeCombatant
    ? status.pending_intents.find((i) => i.character_id === activeCombatant.id)
    : null;

  async function handleCopyCode() {
    if (!status.room_code) return;
    try {
      await navigator.clipboard.writeText(status.room_code);
      setCopiedCode(true);
      setTimeout(() => setCopiedCode(false), 1600);
    } catch {
      // ignore clipboard errors
    }
  }

  return (
    <div className="rounded-xl border border-amber-500/30 bg-obsidian-950/90 p-2.5 space-y-2 text-xs">
      {/* Top Status & Roster Strip */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5 min-w-0">
          <span
            className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold uppercase ${
              isHost
                ? 'border-amber-400/50 bg-amber-500/20 text-amber-200'
                : 'border-sky-400/50 bg-sky-500/20 text-sky-200'
            }`}
          >
            {isHost ? <Crown className="h-2.5 w-2.5" /> : <Users className="h-2.5 w-2.5" />}
            {isHost ? 'Host' : 'Guest'}
          </span>

          {status.room_code && (
            <button
              type="button"
              onClick={() => void handleCopyCode()}
              title="Copy Room Code"
              className="inline-flex items-center gap-1 rounded-full border border-obsidian-700 bg-obsidian-900 px-2 py-0.5 font-mono text-[10px] text-amber-200 hover:border-amber-500/40"
            >
              {status.room_code}
              {copiedCode ? (
                <Check className="h-2.5 w-2.5 text-emerald-300" />
              ) : (
                <Copy className="h-2.5 w-2.5 text-parchment-400" />
              )}
            </button>
          )}

          <NatDiagnosticsBadge report={status.nat_report} compact />

          {/* Roster Chips */}
          <div className="flex flex-wrap items-center gap-1">
            {status.roster.map((peer) => {
              const isActiveInCombat =
                isCombatMode &&
                activeCombatant &&
                peer.character_id === activeCombatant.id;
              return (
                <span
                  key={peer.peer_id}
                  title={`${peer.display_name}${peer.character_name ? ` (${peer.character_name})` : ''}${peer.ping_ms !== null ? ` · ${peer.ping_ms}ms` : ''}`}
                  className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10px] ${
                    isActiveInCombat
                      ? 'border-amber-400 bg-amber-500/20 font-semibold text-amber-100'
                      : peer.ready
                        ? 'border-emerald-500/45 bg-emerald-500/15 text-emerald-200'
                        : 'border-obsidian-700 bg-obsidian-900 text-parchment-300'
                  } ${!peer.connected ? 'opacity-45' : ''}`}
                >
                  <span
                    className={`h-1.5 w-1.5 rounded-full ${
                      !peer.connected
                        ? 'bg-obsidian-500'
                        : peer.ready
                          ? 'bg-emerald-400'
                          : 'bg-amber-400'
                    }`}
                  />
                  <span className="max-w-[90px] truncate">
                    {peer.character_name || peer.display_name}
                  </span>
                  {peer.is_host && <Crown className="h-2.5 w-2.5 text-amber-400" />}
                </span>
              );
            })}
          </div>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={onOpenChat}
            className="relative inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-200 hover:border-amber-500/40 hover:text-amber-200"
          >
            <MessageSquare className="h-3 w-3" />
            Chat
            {chatUnreadCount > 0 && (
              <span className="ml-0.5 rounded-full bg-amber-500 px-1.5 py-0.2 text-[9px] font-bold text-obsidian-950">
                {chatUnreadCount > 99 ? '99+' : chatUnreadCount}
              </span>
            )}
          </button>
          <button
            type="button"
            onClick={onOpenLobby}
            className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-300 hover:border-amber-500/40 hover:text-parchment-100"
          >
            <Users className="h-3 w-3" />
            Lobby
          </button>
        </div>
      </div>

      {/* Host Override Notice Banner */}
      {hostOverrideNotice && (
        <div className="flex items-center gap-1.5 rounded-lg border border-amber-500/35 bg-amber-500/10 px-2.5 py-1 text-[11px] text-amber-200">
          <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-amber-400" />
          <span>{hostOverrideNotice}</span>
        </div>
      )}

      {/* Mode 1: Exploration Party Intent Gathering */}
      {!isCombatMode && (
        <div className="space-y-2 border-t border-obsidian-800 pt-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="text-[11px] text-parchment-300">
              <strong className="text-amber-200">Exploration Gather:</strong>{' '}
              {status.pending_intents.length} intent{status.pending_intents.length === 1 ? '' : 's'}{' '}
              queued · {readyCount}/{connectedPeers.length} ready
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                disabled={isStreaming || busy}
                onClick={() => void onToggleReady(!(me?.ready ?? false))}
                className={`inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-[11px] font-semibold transition disabled:opacity-40 ${
                  me?.ready
                    ? 'border-emerald-500/50 bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/30'
                    : 'border-obsidian-600 bg-obsidian-900 text-parchment-200 hover:border-emerald-500/40'
                }`}
              >
                {me?.ready ? (
                  <CheckCircle2 className="h-3 w-3 text-emerald-300" />
                ) : (
                  <Circle className="h-3 w-3 text-parchment-400" />
                )}
                {me?.ready ? 'Ready' : 'Mark Ready'}
              </button>

              {isHost && (
                <button
                  type="button"
                  disabled={isStreaming || busy || status.pending_intents.length === 0}
                  onClick={() => void onTriggerPartyTurn(!allReady)}
                  className={`inline-flex items-center gap-1 rounded-lg px-2.5 py-1 text-[11px] font-bold transition disabled:opacity-40 ${
                    allReady && status.pending_intents.length > 0
                      ? 'bg-amber-500 text-obsidian-950 hover:bg-amber-400'
                      : 'border border-amber-500/45 bg-amber-500/15 text-amber-200 hover:bg-amber-500/25'
                  }`}
                >
                  <Play className="h-3 w-3 fill-current" />
                  {allReady ? 'Resolve Party Turn' : 'Force Resolve'}
                </button>
              )}
            </div>
          </div>

          {status.pending_intents.length > 0 && (
            <div className="space-y-1">
              {status.pending_intents.map((intent) => (
                <div
                  key={`${intent.peer_id}-${intent.character_id}`}
                  className="flex items-start justify-between gap-2 rounded-lg border border-obsidian-800 bg-obsidian-900/80 px-2.5 py-1.5 text-[11px]"
                >
                  <div className="min-w-0">
                    <span className="font-semibold text-amber-300">{intent.character_name}:</span>{' '}
                    <span className="text-parchment-200">{intent.intent_text}</span>
                  </div>
                  {intent.ready && (
                    <span className="shrink-0 rounded bg-emerald-500/15 px-1.5 py-0.5 text-[9px] font-semibold text-emerald-300">
                      READY
                    </span>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Mode 2: Combat Strict Initiative */}
      {isCombatMode && (
        <div className="space-y-2 border-t border-obsidian-800 pt-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 text-[11px]">
              <Swords className="h-3.5 w-3.5 text-red-400 shrink-0" />
              {activeCombatant ? (
                <span>
                  <strong className="text-amber-200">Initiative Turn:</strong>{' '}
                  <span className="font-semibold text-parchment-50">{activeCombatant.name}</span>
                  {activeCombatant.kind === 'enemy' ? (
                    <span className="ml-1.5 rounded bg-red-500/20 px-1.5 py-0.5 text-[10px] text-red-300">
                      Enemy
                    </span>
                  ) : isMyCombatTurn ? (
                    <span className="ml-1.5 rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-200">
                      Your Turn!
                    </span>
                  ) : (
                    <span className="ml-1.5 text-parchment-400">
                      (Waiting for {activeCombatantOwner?.display_name ?? activeCombatant.name})
                    </span>
                  )}
                </span>
              ) : (
                <span className="text-parchment-300">Combat Strict Initiative Active</span>
              )}
            </div>

            {isHost && activeCombatant && (
              <div className="flex flex-wrap items-center gap-1.5">
                {(queuedActiveCombatIntent || activeCombatant.kind === 'enemy') && (
                  <button
                    type="button"
                    disabled={isStreaming || busy}
                    onClick={() => void onTriggerPartyTurn(true)}
                    className="inline-flex items-center gap-1 rounded-lg bg-amber-500 px-2.5 py-1 text-[11px] font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                  >
                    <Play className="h-3 w-3 fill-current" />
                    {activeCombatant.kind === 'enemy'
                      ? `Resolve ${activeCombatant.name}`
                      : 'Resolve Submitted Action'}
                  </button>
                )}

                {activeCombatant.kind !== 'enemy' && (
                  <button
                    type="button"
                    disabled={isStreaming || busy}
                    onClick={() => setOverrideOpen((v) => !v)}
                    className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-obsidian-900 px-2 py-1 text-[11px] text-amber-200 hover:bg-obsidian-800 disabled:opacity-40"
                  >
                    <FastForward className="h-3 w-3" />
                    Host Override
                  </button>
                )}
              </div>
            )}
          </div>

          {queuedActiveCombatIntent && (
            <div className="rounded-lg border border-emerald-500/35 bg-emerald-500/10 px-2.5 py-1.5 text-[11px] text-emerald-100">
              <strong className="text-emerald-300">
                {queuedActiveCombatIntent.character_name} submitted:
              </strong>{' '}
              {queuedActiveCombatIntent.intent_text}
            </div>
          )}

          {isHost && overrideOpen && activeCombatant && (
            <div className="flex flex-wrap items-center gap-1.5 rounded-lg border border-amber-500/35 bg-obsidian-900 p-2">
              <input
                type="text"
                value={overrideInput}
                onChange={(e) => setOverrideInput(e.target.value)}
                placeholder={`Override action for ${activeCombatant.name} (or skip turn)...`}
                className="min-w-[180px] flex-1 rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1 text-[11px] text-parchment-100 focus:border-amber-500 focus:outline-none"
              />
              <button
                type="button"
                disabled={isStreaming || busy || !overrideInput.trim()}
                onClick={async () => {
                  const text = overrideInput.trim();
                  setOverrideInput('');
                  setOverrideOpen(false);
                  await onHostOverrideCombat(false, text);
                }}
                className="rounded-lg bg-amber-500 px-2.5 py-1 text-[11px] font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
              >
                Act Override
              </button>
              <button
                type="button"
                disabled={isStreaming || busy}
                onClick={async () => {
                  setOverrideOpen(false);
                  await onHostOverrideCombat(true, null);
                }}
                className="rounded-lg border border-red-500/45 bg-red-500/15 px-2.5 py-1 text-[11px] font-semibold text-red-200 hover:bg-red-500/25 disabled:opacity-40"
              >
                Skip AFK Turn
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
