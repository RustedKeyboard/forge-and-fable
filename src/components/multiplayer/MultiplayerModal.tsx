import { useEffect, useState } from 'react';
import {
  Check,
  CheckCircle2,
  Copy,
  Crown,
  KeyRound,
  Link2,
  Loader2,
  LogOut,
  QrCode,
  Radio,
  RefreshCw,
  Shield,
  UserMinus,
  UserPlus,
  Users,
  Wifi,
  X,
} from 'lucide-react';
import type {
  AbilityScores,
  CampaignState,
  CharacterSheet,
  Class,
  LanDiscoveredHost,
  MultiplayerSettings,
  MultiplayerStatusSnapshot,
  OfflineJoinPendingResponse,
  OfflineGuestAuthorized,
  Species,
} from '../../types/ipc';
import {
  CLASS_LIST,
  SPECIES_LIST,
  STANDARD_ARRAY,
  abilityModifier,
  formatError,
  formatSnakeLabel,
  getClassInfo,
  getSpeciesInfo,
  starterPackForClass,
} from '../../lib/srd';
import { api } from '../../lib/tauri';
import { NatDiagnosticsBadge } from './NatDiagnosticsBadge';
import { QrCodeCard } from './QrCodeCard';

type LobbyTab = 'host' | 'join';
type JoinMethod = 'room_code' | 'lan' | 'offline';

interface MultiplayerModalProps {
  status: MultiplayerStatusSnapshot;
  activeCampaign: CampaignState | null;
  mpSettings: MultiplayerSettings;
  canReconnect: boolean;
  onStatusUpdated: (next: MultiplayerStatusSnapshot) => void;
  onGuestJoined: () => Promise<void>;
  onClose: () => void;
}

function buildQuickGuestSheet(
  name: string,
  species: Species,
  clsId: Class,
  background: string,
): CharacterSheet {
  const cls = getClassInfo(clsId);
  const sp = getSpeciesInfo(species);
  const abilities: AbilityScores = {
    strength: 10,
    dexterity: 10,
    constitution: 10,
    intelligence: 10,
    wisdom: 10,
    charisma: 10,
  };
  cls.recommendedAbilities.forEach((ab, idx) => {
    abilities[ab] = STANDARD_ARRAY[idx] ?? 10;
  });
  const conMod = abilityModifier(abilities.constitution);
  const maxHp = Math.max(1, cls.hitDie + conMod);
  const gear = starterPackForClass(clsId);
  const spellMax: [number, number, number] =
    cls.spellcasting === 'full' ? [2, 0, 0] : cls.spellcasting === 'pact' ? [1, 0, 0] : [0, 0, 0];

  return {
    id: `pc_guest_${Date.now().toString(36)}`,
    name: name.trim() || 'Wandering Hero',
    species,
    class: clsId,
    subclass: null,
    background: background.trim() || 'Traveler',
    level: 1,
    xp: 0,
    ability_method: 'standard_array',
    abilities,
    skill_proficiencies: cls.recommendedSkills.slice(0, 2),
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
    equipped_weapon_id: gear.equippedWeaponId,
    equipped_armor_id: gear.equippedArmorId,
    equipped_shield_id: gear.equippedShieldId,
    inventory: gear.items,
  };
}

function bytesToHex(bytes: number[]): string {
  return bytes.map((b) => (b & 0xff).toString(16).padStart(2, '0')).join('');
}

function formatHostAddr(ip: string, port: number): string {
  return ip.includes(':') ? `[${ip}]:${port}` : `${ip}:${port}`;
}

export function MultiplayerModal({
  status,
  activeCampaign,
  mpSettings,
  canReconnect,
  onStatusUpdated,
  onGuestJoined,
  onClose,
}: MultiplayerModalProps) {
  const [tab, setTab] = useState<LobbyTab>(status.role === 'guest' ? 'join' : 'host');
  const [joinMethod, setJoinMethod] = useState<JoinMethod>('room_code');

  // Shared UI state
  const [natTesting, setNatTesting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  // Host setup state
  const [hostDisplayName, setHostDisplayName] = useState(
    status.display_name || mpSettings.display_name || 'Host',
  );
  const [hostCharId, setHostCharId] = useState(activeCampaign?.party[0]?.id ?? '');
  const [maxPartySize, setMaxPartySize] = useState(mpSettings.max_party_size || 4);
  const [enableNostr, setEnableNostr] = useState(mpSettings.enable_nostr_signaling);
  const [enableLanMdns, setEnableLanMdns] = useState(mpSettings.enable_lan_mdns);
  const [enableNatDiscovery, setEnableNatDiscovery] = useState(true);

  // Host active offline-answer accept state
  const [showHostOffline, setShowHostOffline] = useState(false);
  const [guestAnswerInput, setGuestAnswerInput] = useState('');
  const [authorizingAnswer, setAuthorizingAnswer] = useState(false);
  const [lastAuthorizedGuest, setLastAuthorizedGuest] = useState<OfflineGuestAuthorized | null>(
    null,
  );

  // Join shared hero builder state
  const [guestDisplayName, setGuestDisplayName] = useState(
    status.display_name || mpSettings.display_name || 'Adventurer',
  );
  const [heroMode, setHeroMode] = useState<'new' | 'existing'>('new');
  const [heroName, setHeroName] = useState('Lyra Vance');
  const [heroSpecies, setHeroSpecies] = useState<Species>('elf');
  const [heroClass, setHeroClass] = useState<Class>('ranger');
  const [heroBackground, setHeroBackground] = useState('Frontier Scout');
  const [existingCharId, setExistingCharId] = useState('');

  // Join: Room Code
  const [roomCodeInput, setRoomCodeInput] = useState('');

  // Join: LAN mDNS
  const [lanScanning, setLanScanning] = useState(false);
  const [lanHosts, setLanHosts] = useState<LanDiscoveredHost[]>([]);
  const [lanScannedOnce, setLanScannedOnce] = useState(false);

  // Join: Offline Token + Direct QUIC
  const [offerTokenInput, setOfferTokenInput] = useState('');
  const [offlinePending, setOfflinePending] = useState<OfflineJoinPendingResponse | null>(null);
  const [directHostAddr, setDirectHostAddr] = useState('');
  const [directHostPubkey, setDirectHostPubkey] = useState('');
  const [showDirectJoin, setShowDirectJoin] = useState(false);

  useEffect(() => {
    if (activeCampaign && !activeCampaign.party.some((p) => p.id === hostCharId)) {
      setHostCharId(activeCampaign.party[0]?.id ?? '');
    }
  }, [activeCampaign, hostCharId]);

  async function copyText(id: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(id);
      setTimeout(() => setCopiedKey(null), 1600);
    } catch {
      // ignore clipboard errors
    }
  }

  function buildJoinCharacterArgs(): {
    character: CharacterSheet | null;
    existing_character_id: string | null;
  } {
    if (heroMode === 'existing') {
      return {
        character: null,
        existing_character_id: existingCharId.trim() || null,
      };
    }
    return {
      character: buildQuickGuestSheet(heroName, heroSpecies, heroClass, heroBackground),
      existing_character_id: null,
    };
  }

  async function handleRunNatTest() {
    setNatTesting(true);
    setError(null);
    try {
      const report = await api.runNatDiagnostics();
      onStatusUpdated({ ...status, nat_report: report });
      setNotice('NAT diagnostics updated.');
    } catch (err) {
      setError(formatError(err));
    } finally {
      setNatTesting(false);
    }
  }

  async function handleHostCampaign(e: React.FormEvent) {
    e.preventDefault();
    if (!activeCampaign) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const next = await api.hostCampaign({
        campaign_id: activeCampaign.campaign_id,
        display_name: hostDisplayName.trim() || null,
        host_character_id: hostCharId || null,
        max_party_size: maxPartySize,
        enable_nostr: enableNostr,
        enable_lan_mdns: enableLanMdns,
        enable_nat_discovery: enableNatDiscovery,
      });
      onStatusUpdated(next);
      setNotice(`Hosting "${activeCampaign.title}"! Share Room Code ${next.room_code} with your party.`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleAcceptOfflineAnswer() {
    if (!guestAnswerInput.trim()) return;
    setAuthorizingAnswer(true);
    setError(null);
    setLastAuthorizedGuest(null);
    try {
      const authorized = await api.acceptOfflineGuestAnswer(guestAnswerInput.trim());
      setLastAuthorizedGuest(authorized);
      setGuestAnswerInput('');
      setNotice(
        `Authorized ${authorized.guest_display_name} (${authorized.guest_peer_id.slice(0, 8)}). Guest can now click "Connect to Table"!`,
      );
    } catch (err) {
      setError(formatError(err));
    } finally {
      setAuthorizingAnswer(false);
    }
  }

  async function handleKickPeer(peerId: string, name: string) {
    setError(null);
    try {
      const next = await api.kickPartyPeer(peerId, `Removed ${name} from the table.`);
      onStatusUpdated(next);
      setNotice(`Removed ${name} from the table.`);
    } catch (err) {
      setError(formatError(err));
    }
  }

  async function handleJoinByRoomCode(e: React.FormEvent) {
    e.preventDefault();
    const code = roomCodeInput.trim().toUpperCase();
    if (!code) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const { character, existing_character_id } = buildJoinCharacterArgs();
      const next = await api.joinCampaignByRoomCode({
        room_code: code,
        display_name: guestDisplayName.trim() || null,
        character,
        existing_character_id,
      });
      onStatusUpdated(next);
      await onGuestJoined();
      setNotice(`Joined "${next.campaign_title ?? 'table'}" over direct P2P QUIC!`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleScanLan() {
    setLanScanning(true);
    setError(null);
    try {
      const hosts = await api.discoverLanHosts(2000);
      setLanHosts(hosts);
      setLanScannedOnce(true);
      if (hosts.length === 0) {
        setNotice('No nearby Forge & Fable LAN tables found on this network.');
      } else {
        setNotice(`Found ${hosts.length} nearby LAN table(s).`);
      }
    } catch (err) {
      setError(formatError(err));
    } finally {
      setLanScanning(false);
    }
  }

  function handleSelectLanHost(host: LanDiscoveredHost) {
    if (host.room_code_required) {
      setJoinMethod('room_code');
      setNotice(
        `Found "${host.campaign_title}" hosted by ${host.host_display_name} on LAN. Enter their Room Code to authenticate and connect directly.`,
      );
      return;
    }
    const addr = host.addrs[0] ? formatHostAddr(host.addrs[0], host.port) : '';
    setDirectHostAddr(addr);
    setDirectHostPubkey(bytesToHex(host.host_public_key));
    setJoinMethod('offline');
    setShowDirectJoin(true);
    setNotice(`Filled LAN Direct QUIC target for "${host.campaign_title}" (${addr}).`);
  }

  async function handleCreateOfflineAnswer() {
    if (!offerTokenInput.trim()) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const pending = await api.createOfflineJoinAnswer({
        offer_token: offerTokenInput.trim(),
        display_name: guestDisplayName.trim() || null,
        enable_nat_discovery: true,
      });
      setOfflinePending(pending);
      onStatusUpdated({ ...status, nat_report: pending.nat_report });
      setNotice(
        `Answer generated for "${pending.campaign_title}" (${pending.host_display_name}). Send the FF1-ANS token to the Host, then click "Connect to Table".`,
      );
    } catch (err) {
      setError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleCompleteOfflineJoin() {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const { character, existing_character_id } = buildJoinCharacterArgs();
      const next = await api.completeOfflineJoin({
        character,
        existing_character_id,
      });
      setOfflinePending(null);
      onStatusUpdated(next);
      await onGuestJoined();
      setNotice(`Connected directly to "${next.campaign_title ?? 'table'}"!`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleDirectJoin(e: React.FormEvent) {
    e.preventDefault();
    if (!directHostAddr.trim() || !directHostPubkey.trim()) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const { character, existing_character_id } = buildJoinCharacterArgs();
      const next = await api.joinCampaignDirect({
        host_addr: directHostAddr.trim(),
        host_public_key_hex: directHostPubkey.trim(),
        display_name: guestDisplayName.trim() || null,
        character,
        existing_character_id,
      });
      onStatusUpdated(next);
      await onGuestJoined();
      setNotice(`Connected directly to ${directHostAddr.trim()}!`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleLeaveSession() {
    setBusy(true);
    setError(null);
    try {
      const next = await api.leaveMultiplayerSession('Player left table');
      onStatusUpdated(next);
      setNotice('Disconnected from multiplayer table.');
    } catch (err) {
      setError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleReconnect() {
    setBusy(true);
    setError(null);
    try {
      const next = await api.reconnectMultiplayerSession();
      onStatusUpdated(next);
      await onGuestJoined();
      setNotice(`Reconnected to "${next.campaign_title ?? 'table'}" (seq ${next.last_synced_seq}).`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="sm-safe-modal-overlay fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-0 backdrop-blur-sm">
      <div className="flex h-[100dvh] w-full flex-col overflow-hidden border-obsidian-700 bg-obsidian-900 shadow-2xl sm:h-auto sm:max-h-[min(92dvh,100%)] sm:max-w-3xl sm:rounded-2xl sm:border">
        {/* Modal Header */}
        <div className="safe-top-lg safe-x sm-modal-header-pad flex items-center justify-between gap-2 border-b border-obsidian-700 py-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-amber-500/20 text-amber-300">
              <Users className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h2 className="truncate font-serif text-base font-bold text-parchment-50 sm:text-lg">
                  P2P Multiplayer
                </h2>
                <span
                  className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold uppercase ${
                    status.role === 'host'
                      ? 'border-amber-400/50 bg-amber-500/20 text-amber-200'
                      : status.role === 'guest'
                        ? 'border-sky-400/50 bg-sky-500/20 text-sky-200'
                        : 'border-obsidian-600 bg-obsidian-800 text-parchment-300'
                  }`}
                >
                  {status.role}
                </span>
              </div>
              <div className="flex items-center gap-2 text-[10px] font-mono text-parchment-400">
                <span>Peer: {status.local_peer_id}</span>
                <button
                  type="button"
                  onClick={() => void copyText('pubkey', status.local_public_key_hex)}
                  className="inline-flex items-center gap-0.5 text-amber-300/90 hover:text-amber-200"
                  title="Copy your Ed25519 Public Key (hex)"
                >
                  {copiedKey === 'pubkey' ? (
                    <Check className="h-2.5 w-2.5 text-emerald-300" />
                  ) : (
                    <KeyRound className="h-2.5 w-2.5" />
                  )}
                  {copiedKey === 'pubkey' ? 'Copied Key' : 'Copy PubKey'}
                </button>
              </div>
            </div>
          </div>

          <div className="flex items-center gap-1.5">
            {status.role === 'offline' && canReconnect && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleReconnect()}
                className="inline-flex items-center gap-1 rounded-lg border border-sky-500/50 bg-sky-500/15 px-2.5 py-1.5 text-xs font-semibold text-sky-200 hover:bg-sky-500/25 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${busy ? 'animate-spin' : ''}`} />
                Reconnect
              </button>
            )}
            {status.role !== 'offline' && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleLeaveSession()}
                className="inline-flex items-center gap-1 rounded-lg border border-red-500/45 bg-red-500/15 px-2.5 py-1.5 text-xs font-semibold text-red-200 hover:bg-red-500/25 disabled:opacity-50"
              >
                <LogOut className="h-3.5 w-3.5" />
                {status.role === 'host' ? 'Close Table' : 'Leave'}
              </button>
            )}
            <button
              type="button"
              onClick={onClose}
              aria-label="Close multiplayer lobby"
              className="touch-target flex items-center justify-center rounded-lg p-1.5 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        {/* Lobby Tabs when Offline */}
        {status.role === 'offline' && (
          <div className="safe-x sm-modal-tabs-pad flex items-center gap-1 border-b border-obsidian-800 bg-obsidian-950/70 py-2 text-xs">
            <button
              type="button"
              onClick={() => setTab('host')}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3.5 py-2 font-semibold transition ${
                tab === 'host'
                  ? 'bg-obsidian-800 text-amber-300 shadow-sm'
                  : 'text-parchment-400 hover:text-parchment-100'
              }`}
            >
              <Crown className="h-3.5 w-3.5" />
              Host Table
            </button>
            <button
              type="button"
              onClick={() => setTab('join')}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3.5 py-2 font-semibold transition ${
                tab === 'join'
                  ? 'bg-obsidian-800 text-amber-300 shadow-sm'
                  : 'text-parchment-400 hover:text-parchment-100'
              }`}
            >
              <UserPlus className="h-3.5 w-3.5" />
              Join Table
            </button>
          </div>
        )}

        {/* Body */}
        <div className="safe-bottom-lg safe-x sm-modal-body-pad flex-1 overflow-y-auto p-4 space-y-4 text-xs">
          {/* NAT Diagnostics Badge */}
          <NatDiagnosticsBadge
            report={status.nat_report}
            testing={natTesting}
            onRunDiagnostics={handleRunNatTest}
          />

          {notice && (
            <div className="flex items-start gap-2 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-emerald-200">
              <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0" />
              <span>{notice}</span>
            </div>
          )}
          {error && (
            <div className="rounded-lg border border-red-500/40 bg-red-950/60 px-3 py-2 text-red-200">
              {error}
            </div>
          )}

          {/* ============================================================== */}
          {/* ACTIVE HOST DASHBOARD                                          */}
          {/* ============================================================== */}
          {status.role === 'host' && (
            <div className="space-y-4">
              <div className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-3.5 space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="font-serif text-sm font-bold text-parchment-50">
                      Hosting: {status.campaign_title}
                    </div>
                    <div className="text-[11px] text-parchment-300">
                      Ed25519-pinned Iroh QUIC · Self-hosted relay + Direct P2P upgrade · Host LLM &amp; SQLite authoritative
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5 font-mono text-[10px]">
                    {status.relay_url && (
                      <span className="inline-flex items-center gap-1 rounded-full border border-amber-500/40 bg-amber-500/15 px-2 py-0.5 text-amber-200">
                        <Radio className="h-3 w-3" />
                        Relay: {status.relay_url.replace(/^https?:\/\//, '').replace(/\/$/, '')}
                      </span>
                    )}
                    {status.lan_advertising && (
                      <span className="inline-flex items-center gap-1 rounded-full border border-emerald-500/40 bg-emerald-500/15 px-2 py-0.5 text-emerald-200">
                        <Wifi className="h-3 w-3" />
                        LAN mDNS Active
                      </span>
                    )}
                    <span className="inline-flex items-center gap-1 rounded-full border border-sky-500/40 bg-sky-500/15 px-2 py-0.5 text-sky-200">
                      <Radio className="h-3 w-3" />
                      {status.connected_nostr_relays.length} Nostr Relay
                      {status.connected_nostr_relays.length === 1 ? '' : 's'}
                    </span>
                  </div>
                </div>
                {status.host_listen_addr && (
                  <div className="flex flex-wrap items-center gap-2 font-mono text-[10px] text-parchment-400">
                    <span>UDP Socket: {status.host_listen_addr}</span>
                    <button
                      type="button"
                      onClick={() => void copyText('host_addr', status.host_listen_addr ?? '')}
                      className="inline-flex items-center gap-0.5 text-amber-300 hover:underline"
                    >
                      <Copy className="h-2.5 w-2.5" />
                      {copiedKey === 'host_addr' ? 'Copied' : 'Copy Addr'}
                    </button>
                  </div>
                )}
              </div>

              {/* Room Code + QR */}
              {status.room_code && (
                <QrCodeCard
                  value={status.room_code}
                  label="Room Code (Share with Party)"
                  sublabel="Encrypted over ephemeral Nostr relays (closed automatically once QUIC connects)."
                  sizePx={148}
                />
              )}

              {/* Party Roster */}
              <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-3.5 space-y-2.5">
                <div className="flex items-center justify-between">
                  <div className="font-semibold text-parchment-100">
                    Party Roster ({status.roster.filter((r) => r.connected).length}/{status.max_party_size})
                  </div>
                  <span className="font-mono text-[10px] text-parchment-400">
                    Mode: {formatSnakeLabel(status.turn_input_mode)}
                  </span>
                </div>
                <div className="space-y-1.5">
                  {status.roster.map((peer) => (
                    <div
                      key={peer.peer_id}
                      className="flex items-center justify-between gap-2 rounded-lg border border-obsidian-800 bg-obsidian-900/90 px-3 py-2"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <span
                          className={`h-2 w-2 rounded-full shrink-0 ${
                            peer.connected ? 'bg-emerald-400' : 'bg-obsidian-600'
                          }`}
                        />
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate font-semibold text-parchment-100">
                              {peer.display_name}
                            </span>
                            {peer.is_host && (
                              <span className="inline-flex items-center gap-0.5 rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
                                <Crown className="h-2.5 w-2.5" />
                                Host
                              </span>
                            )}
                            {peer.ready && (
                              <span className="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300">
                                Ready
                              </span>
                            )}
                          </div>
                          <div className="text-[11px] text-parchment-400">
                            {peer.character_name ? `Playing ${peer.character_name}` : 'Unassigned'} ·{' '}
                            <span className="font-mono">{peer.peer_id.slice(0, 8)}</span>
                            {peer.ping_ms !== null ? ` · ${peer.ping_ms}ms` : ''}
                          </div>
                        </div>
                      </div>
                      {!peer.is_host && (
                        <button
                          type="button"
                          onClick={() => void handleKickPeer(peer.peer_id, peer.display_name)}
                          className="inline-flex items-center gap-1 rounded-lg border border-red-500/35 bg-red-500/10 px-2 py-1 text-[11px] text-red-300 hover:bg-red-500/20"
                          title="Kick guest and revoke certificate pin"
                        >
                          <UserMinus className="h-3 w-3" />
                          Kick
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              </div>

              {/* Offline QR / Token Exchange */}
              {status.offline_offer_token && (
                <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-3.5 space-y-3">
                  <button
                    type="button"
                    onClick={() => setShowHostOffline((v) => !v)}
                    className="flex w-full items-center justify-between text-left"
                  >
                    <div className="flex items-center gap-2 font-semibold text-parchment-100">
                      <QrCode className="h-4 w-4 text-amber-400" />
                      Offline QR / Copy-Paste Token Exchange (Zero-Internet Fallback)
                    </div>
                    <span className="text-[11px] text-amber-300">
                      {showHostOffline ? 'Hide' : 'Open'}
                    </span>
                  </button>

                  {showHostOffline && (
                    <div className="space-y-3 border-t border-obsidian-800 pt-3">
                      <QrCodeCard
                        value={status.offline_offer_token}
                        label="Step 1: Host Offer Token (FF1-OFFER)"
                        sublabel="Send this token or QR code to a Guest when Nostr relays are unreachable."
                        sizePx={164}
                        defaultOpenQr={false}
                      />

                      <div className="space-y-2">
                        <label className="block font-medium text-parchment-200">
                          Step 2: Paste Guest Answer Token (`FF1-ANS:...`)
                        </label>
                        <textarea
                          rows={2}
                          value={guestAnswerInput}
                          onChange={(e) => setGuestAnswerInput(e.target.value)}
                          placeholder="FF1-ANS:..."
                          className="w-full rounded-lg border border-obsidian-700 bg-obsidian-900 p-2 font-mono text-[11px] text-parchment-100 focus:border-amber-500 focus:outline-none"
                        />
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <button
                            type="button"
                            disabled={authorizingAnswer || !guestAnswerInput.trim()}
                            onClick={() => void handleAcceptOfflineAnswer()}
                            className="inline-flex items-center gap-1.5 rounded-lg bg-amber-500 px-3 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                          >
                            {authorizingAnswer ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            ) : (
                              <Link2 className="h-3.5 w-3.5" />
                            )}
                            {authorizingAnswer ? 'Authorizing...' : 'Authorize Guest'}
                          </button>
                          {lastAuthorizedGuest && (
                            <span className="font-mono text-[11px] text-emerald-300">
                              ✓ Authorized {lastAuthorizedGuest.guest_display_name} (
                              {lastAuthorizedGuest.guest_peer_id.slice(0, 8)})
                            </span>
                          )}
                        </div>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}

          {/* ============================================================== */}
          {/* ACTIVE GUEST DASHBOARD                                         */}
          {/* ============================================================== */}
          {status.role === 'guest' && (
            <div className="space-y-4">
              <div className="rounded-xl border border-sky-500/35 bg-sky-500/10 p-3.5 space-y-1.5">
                <div className="font-serif text-sm font-bold text-parchment-50">
                  Connected as Guest: {status.campaign_title}
                </div>
                <div className="text-[11px] text-parchment-300">
                  Host Peer: <span className="font-mono">{status.host_peer_id}</span> · Synced Seq:{' '}
                  <span className="font-mono text-sky-200">{status.last_synced_seq}</span> · Mode:{' '}
                  <span className="text-amber-200">{formatSnakeLabel(status.turn_input_mode)}</span>
                </div>
                <p className="text-[11px] text-parchment-400">
                  Your sheet, narrative log, 3D dice rolls, and scene art stream directly from the
                  Host over an encrypted Ed25519 QUIC connection. No LLM API key is required on your
                  device.
                </p>
              </div>

              <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-3.5 space-y-2">
                <div className="font-semibold text-parchment-100">
                  Party at the Table ({status.roster.length})
                </div>
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  {status.roster.map((peer) => (
                    <div
                      key={peer.peer_id}
                      className="flex items-center justify-between rounded-lg border border-obsidian-800 bg-obsidian-900 px-3 py-2"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span
                            className={`h-2 w-2 rounded-full ${
                              peer.connected ? 'bg-emerald-400' : 'bg-obsidian-600'
                            }`}
                          />
                          <span className="truncate font-semibold text-parchment-100">
                            {peer.display_name}
                          </span>
                          {peer.is_host && (
                            <Crown className="h-3 w-3 shrink-0 text-amber-400" />
                          )}
                        </div>
                        <div className="text-[11px] text-parchment-400">
                          {peer.character_name ?? 'Party Member'}
                        </div>
                      </div>
                      {peer.ready && (
                        <span className="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300">
                          Ready
                        </span>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}

          {/* ============================================================== */}
          {/* OFFLINE: HOST SETUP FORM                                       */}
          {/* ============================================================== */}
          {status.role === 'offline' && tab === 'host' && (
            <form onSubmit={handleHostCampaign} className="space-y-4">
              {!activeCampaign ? (
                <div className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-4 text-amber-200">
                  Create or load a campaign first before hosting a multiplayer table.
                </div>
              ) : (
                <>
                  <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-3.5 space-y-1">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-serif text-sm font-bold text-parchment-50">
                        {activeCampaign.title}
                      </span>
                      <span className="rounded-full border border-amber-500/35 bg-amber-500/10 px-2 py-0.5 text-[10px] font-semibold uppercase text-amber-200">
                        {formatSnakeLabel(activeCampaign.difficulty)}
                      </span>
                    </div>
                    <p className="text-[11px] text-parchment-400">
                      Your device runs the DM LLM and authoritative SQLite save. Guests connect via
                      Ed25519-pinned Iroh QUIC using our self-hosted relay with automatic direct P2P
                      upgrade.
                    </p>
                  </div>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                    <div>
                      <label className="text-parchment-400">Your Display Name</label>
                      <input
                        type="text"
                        value={hostDisplayName}
                        onChange={(e) => setHostDisplayName(e.target.value)}
                        maxLength={48}
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100 focus:border-amber-500 focus:outline-none"
                      />
                    </div>
                    <div>
                      <label className="text-parchment-400">Host Character</label>
                      <select
                        value={hostCharId}
                        onChange={(e) => setHostCharId(e.target.value)}
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                      >
                        {activeCampaign.party.map((pc) => (
                          <option key={pc.id} value={pc.id}>
                            {pc.name} (L{pc.level} {formatSnakeLabel(pc.class)})
                          </option>
                        ))}
                      </select>
                    </div>
                    <div>
                      <label className="text-parchment-400">Max Party Size (2–6)</label>
                      <input
                        type="number"
                        min={2}
                        max={6}
                        value={maxPartySize}
                        onChange={(e) =>
                          setMaxPartySize(Math.min(6, Math.max(2, Number(e.target.value) || 4)))
                        }
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 font-mono text-parchment-100"
                      />
                    </div>
                  </div>

                  <div className="flex flex-wrap gap-4 rounded-xl border border-obsidian-800 bg-obsidian-950/60 p-3">
                    <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={enableNostr}
                        onChange={(e) => setEnableNostr(e.target.checked)}
                        className="accent-amber-500"
                      />
                      Ephemeral Nostr Room Code Signaling
                    </label>
                    <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={enableLanMdns}
                        onChange={(e) => setEnableLanMdns(e.target.checked)}
                        className="accent-amber-500"
                      />
                      Advertise on Local Wi-Fi (mDNS)
                    </label>
                    <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={enableNatDiscovery}
                        onChange={(e) => setEnableNatDiscovery(e.target.checked)}
                        className="accent-amber-500"
                      />
                      Self-Hosted Iroh Relay &amp; QAD Discovery
                    </label>
                  </div>

                  <button
                    type="submit"
                    disabled={busy}
                    className="inline-flex items-center gap-2 rounded-xl bg-amber-500 px-4 py-2.5 font-bold text-obsidian-950 shadow hover:bg-amber-400 disabled:opacity-50"
                  >
                    {busy ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <Crown className="h-4 w-4" />
                    )}
                    {busy ? 'Opening P2P Table & Probing NAT...' : 'Host Campaign Table'}
                  </button>
                </>
              )}
            </form>
          )}

          {/* ============================================================== */}
          {/* OFFLINE: JOIN TABLE                                            */}
          {/* ============================================================== */}
          {status.role === 'offline' && tab === 'join' && (
            <div className="space-y-4">
              {/* Guest Hero Selection */}
              <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-3.5 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
                    <Shield className="h-4 w-4 text-amber-400" />
                    Your Adventurer
                  </div>
                  <div className="flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 p-0.5 text-[11px]">
                    <button
                      type="button"
                      onClick={() => setHeroMode('new')}
                      className={`rounded-md px-2 py-1 font-medium ${
                        heroMode === 'new'
                          ? 'bg-amber-500/20 text-amber-200'
                          : 'text-parchment-400 hover:text-parchment-100'
                      }`}
                    >
                      Create Quick Hero
                    </button>
                    <button
                      type="button"
                      onClick={() => setHeroMode('existing')}
                      className={`rounded-md px-2 py-1 font-medium ${
                        heroMode === 'existing'
                          ? 'bg-amber-500/20 text-amber-200'
                          : 'text-parchment-400 hover:text-parchment-100'
                      }`}
                    >
                      Claim Existing Slot
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                  <div>
                    <label className="text-parchment-400">Player Display Name</label>
                    <input
                      type="text"
                      value={guestDisplayName}
                      onChange={(e) => setGuestDisplayName(e.target.value)}
                      maxLength={48}
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 text-parchment-100"
                    />
                  </div>

                  {heroMode === 'existing' ? (
                    <div>
                      <label className="text-parchment-400">
                        Existing Character ID (leave blank for auto-assign)
                      </label>
                      <input
                        type="text"
                        value={existingCharId}
                        onChange={(e) => setExistingCharId(e.target.value)}
                        placeholder="e.g. pc_2 (optional)"
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 font-mono text-parchment-100"
                      />
                    </div>
                  ) : (
                    <div>
                      <label className="text-parchment-400">Hero Name</label>
                      <input
                        type="text"
                        value={heroName}
                        onChange={(e) => setHeroName(e.target.value)}
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 text-parchment-100"
                      />
                    </div>
                  )}
                </div>

                {heroMode === 'new' && (
                  <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                    <div>
                      <label className="text-parchment-400">Species</label>
                      <select
                        value={heroSpecies}
                        onChange={(e) => setHeroSpecies(e.target.value as Species)}
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 text-parchment-100"
                      >
                        {SPECIES_LIST.map((sp) => (
                          <option key={sp.id} value={sp.id}>
                            {sp.label}
                          </option>
                        ))}
                      </select>
                    </div>
                    <div>
                      <label className="text-parchment-400">Class (L1 Standard Array)</label>
                      <select
                        value={heroClass}
                        onChange={(e) => setHeroClass(e.target.value as Class)}
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 text-parchment-100"
                      >
                        {CLASS_LIST.map((c) => (
                          <option key={c.id} value={c.id}>
                            {c.label}
                          </option>
                        ))}
                      </select>
                    </div>
                    <div>
                      <label className="text-parchment-400">Background</label>
                      <input
                        type="text"
                        value={heroBackground}
                        onChange={(e) => setHeroBackground(e.target.value)}
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 text-parchment-100"
                      />
                    </div>
                  </div>
                )}
              </div>

              {/* Join Method Sub-Tabs */}
              <div className="flex flex-wrap gap-1.5">
                {(
                  [
                    { id: 'room_code', label: 'Room Code', icon: Radio },
                    { id: 'lan', label: 'LAN Nearby (Wi-Fi)', icon: Wifi },
                    { id: 'offline', label: 'Offline Token / Direct', icon: QrCode },
                  ] as const
                ).map(({ id, label, icon: Icon }) => (
                  <button
                    key={id}
                    type="button"
                    onClick={() => setJoinMethod(id)}
                    className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 font-medium transition ${
                      joinMethod === id
                        ? 'border-amber-500/60 bg-amber-500/15 text-amber-200'
                        : 'border-obsidian-700 bg-obsidian-950 text-parchment-300 hover:border-amber-500/40'
                    }`}
                  >
                    <Icon className="h-3.5 w-3.5" />
                    {label}
                  </button>
                ))}
              </div>

              {/* Method 1: Room Code */}
              {joinMethod === 'room_code' && (
                <form
                  onSubmit={handleJoinByRoomCode}
                  className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-4 space-y-3"
                >
                  <div>
                    <label className="text-parchment-300 font-medium">
                      Host Room Code (`FORGE-XXXX-YYYY`)
                    </label>
                    <input
                      type="text"
                      value={roomCodeInput}
                      onChange={(e) => setRoomCodeInput(e.target.value.toUpperCase())}
                      placeholder="FORGE-7K9M-2X4P"
                      className="mt-1.5 w-full rounded-xl border border-obsidian-600 bg-obsidian-900 px-3.5 py-2.5 font-mono text-base tracking-widest text-amber-200 placeholder:text-parchment-400/50 focus:border-amber-500 focus:outline-none"
                    />
                  </div>
                  <p className="text-[11px] text-parchment-400">
                    End-to-end encrypted EndpointAddr exchange via ephemeral Nostr relays, followed
                    by Ed25519-pinned Iroh QUIC via our self-hosted relay with automatic direct P2P
                    upgrade.
                  </p>
                  <button
                    type="submit"
                    disabled={busy || !roomCodeInput.trim()}
                    className="inline-flex items-center gap-2 rounded-xl bg-amber-500 px-4 py-2 font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                  >
                    {busy ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <Link2 className="h-4 w-4" />
                    )}
                    {busy ? 'Connecting...' : 'Join by Room Code'}
                  </button>
                </form>
              )}

              {/* Method 2: LAN Nearby (mDNS) */}
              {joinMethod === 'lan' && (
                <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-4 space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <div className="font-semibold text-parchment-100">
                        Local Network Tables (`_forgefable._udp.local.`)
                      </div>
                      <p className="text-[11px] text-parchment-400">
                        Discovers Hosts on your same Wi-Fi or Ethernet LAN with zero internet needed.
                      </p>
                    </div>
                    <button
                      type="button"
                      disabled={lanScanning}
                      onClick={() => void handleScanLan()}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/45 bg-amber-500/15 px-3 py-1.5 font-semibold text-amber-200 hover:bg-amber-500/25 disabled:opacity-50"
                    >
                      {lanScanning ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Wifi className="h-3.5 w-3.5" />
                      )}
                      {lanScanning ? 'Scanning LAN...' : 'Scan LAN'}
                    </button>
                  </div>

                  {lanHosts.length > 0 ? (
                    <div className="space-y-2">
                      {lanHosts.map((host) => (
                        <div
                          key={host.instance_name}
                          className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-obsidian-700 bg-obsidian-900 p-3"
                        >
                          <div className="min-w-0">
                            <div className="flex items-center gap-2">
                              <span className="font-serif text-sm font-bold text-parchment-50">
                                {host.campaign_title}
                              </span>
                              <span className="rounded bg-obsidian-800 px-1.5 py-0.5 text-[10px] uppercase text-amber-300">
                                {formatSnakeLabel(host.difficulty)}
                              </span>
                            </div>
                            <div className="text-[11px] text-parchment-400">
                              Host: {host.host_display_name} · Party {host.party_count}/
                              {host.max_party_size} ·{' '}
                              <span className="font-mono">
                                {host.addrs[0]
                                  ? formatHostAddr(host.addrs[0], host.port)
                                  : `:${host.port}`}
                              </span>
                            </div>
                          </div>
                          <button
                            type="button"
                            onClick={() => handleSelectLanHost(host)}
                            className="inline-flex items-center gap-1 rounded-lg bg-amber-500 px-3 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400"
                          >
                            <Link2 className="h-3.5 w-3.5" />
                            {host.room_code_required ? 'Enter Code' : 'Select'}
                          </button>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <div className="rounded-lg border border-dashed border-obsidian-700 p-4 text-center text-parchment-400">
                      {lanScannedOnce
                        ? 'No LAN tables responded. Make sure both devices are on the same Wi-Fi and the Host enabled LAN mDNS.'
                        : 'Click "Scan LAN" to search for nearby Forge & Fable hosts.'}
                    </div>
                  )}
                </div>
              )}

              {/* Method 3: Offline Token + Direct QUIC */}
              {joinMethod === 'offline' && (
                <div className="space-y-3">
                  <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-4 space-y-3">
                    <div className="font-semibold text-parchment-100">
                      Offline Copy-Paste / QR Handshake (`FF1-OFFER` ↔ `FF1-ANS`)
                    </div>
                    <div>
                      <label className="text-parchment-400">
                        Step 1: Paste Host Offer Token (`FF1-OFFER:...`)
                      </label>
                      <textarea
                        rows={2}
                        value={offerTokenInput}
                        onChange={(e) => setOfferTokenInput(e.target.value)}
                        placeholder="FF1-OFFER:..."
                        className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 p-2 font-mono text-[11px] text-parchment-100"
                      />
                    </div>
                    <button
                      type="button"
                      disabled={busy || !offerTokenInput.trim()}
                      onClick={() => void handleCreateOfflineAnswer()}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/45 bg-amber-500/15 px-3 py-1.5 font-semibold text-amber-200 hover:bg-amber-500/25 disabled:opacity-40"
                    >
                      {busy ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <QrCode className="h-3.5 w-3.5" />
                      )}
                      Generate Guest Answer (`FF1-ANS`)
                    </button>

                    {offlinePending && (
                      <div className="space-y-3 border-t border-obsidian-800 pt-3">
                        <QrCodeCard
                          value={offlinePending.answer_token}
                          label={`Step 2: Send Answer to ${offlinePending.host_display_name} ("${offlinePending.campaign_title}")`}
                          sublabel="Once the Host pastes your answer and clicks Authorize Guest, click Connect to Table below."
                          sizePx={160}
                        />
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleCompleteOfflineJoin()}
                          className="inline-flex items-center gap-2 rounded-xl bg-amber-500 px-4 py-2 font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
                        >
                          {busy ? (
                            <Loader2 className="h-4 w-4 animate-spin" />
                          ) : (
                            <Link2 className="h-4 w-4" />
                          )}
                          {busy ? 'Connecting...' : 'Step 3: Connect to Table'}
                        </button>
                      </div>
                    )}
                  </div>

                  {/* Advanced Direct QUIC Join */}
                  <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/60 p-3.5 space-y-2.5">
                    <button
                      type="button"
                      onClick={() => setShowDirectJoin((v) => !v)}
                      className="flex w-full items-center justify-between text-left font-semibold text-parchment-200"
                    >
                      <span>Advanced: Direct Pinned QUIC Join (Pre-Authorized LAN / VPN)</span>
                      <span className="text-[11px] text-amber-300">
                        {showDirectJoin ? 'Hide' : 'Expand'}
                      </span>
                    </button>
                    {showDirectJoin && (
                      <form onSubmit={handleDirectJoin} className="space-y-2.5 border-t border-obsidian-800 pt-2.5">
                        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                          <div>
                            <label className="text-parchment-400">Host Socket Address (`ip:port`)</label>
                            <input
                              type="text"
                              value={directHostAddr}
                              onChange={(e) => setDirectHostAddr(e.target.value)}
                              placeholder="192.168.1.44:49152"
                              className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 font-mono text-parchment-100"
                            />
                          </div>
                          <div>
                            <label className="text-parchment-400">Host Ed25519 Public Key (64 hex)</label>
                            <input
                              type="text"
                              value={directHostPubkey}
                              onChange={(e) => setDirectHostPubkey(e.target.value)}
                              placeholder="64-character hex public key"
                              className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 font-mono text-parchment-100"
                            />
                          </div>
                        </div>
                        <button
                          type="submit"
                          disabled={busy || !directHostAddr.trim() || !directHostPubkey.trim()}
                          className="inline-flex items-center gap-1.5 rounded-lg bg-amber-500 px-3.5 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                        >
                          <Link2 className="h-3.5 w-3.5" />
                          Connect Direct QUIC
                        </button>
                      </form>
                    )}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
