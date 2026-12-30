import { useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Globe,
  Loader2,
  RefreshCw,
  ShieldAlert,
  Wifi,
  WifiOff,
} from 'lucide-react';
import type { NatDiagnosticReport, NatType } from '../../types/ipc';

interface NatDiagnosticsBadgeProps {
  report: NatDiagnosticReport | null;
  testing?: boolean;
  compact?: boolean;
  onRunDiagnostics?: () => Promise<void> | void;
}

interface NatPresentation {
  label: string;
  shortLabel: string;
  toneClass: string;
  dotClass: string;
  summary: string;
  guidance: string;
  tier: 'green' | 'amber' | 'red' | 'slate';
}

export function describeNatType(nat: NatType | null | undefined, report?: NatDiagnosticReport | null): NatPresentation {
  if (!nat) {
    return {
      label: 'NAT Not Tested',
      shortLabel: 'NAT Untested',
      toneClass: 'border-obsidian-600 bg-obsidian-850 text-parchment-300',
      dotClass: 'bg-parchment-400',
      summary: 'Run NAT diagnostics to verify direct peer-to-peer UDP/QUIC reachability.',
      guidance: 'Click "Test NAT" to check LAN IPv4, Global IPv6, UPnP/NAT-PMP, and STUN.',
      tier: 'slate',
    };
  }

  switch (nat.kind) {
    case 'open_or_port_mapped':
      return {
        label:
          report?.port_mapping === 'upnp_igd'
            ? 'Direct P2P Ready (UPnP Mapped)'
            : report?.port_mapping === 'nat_pmp'
              ? 'Direct P2P Ready (NAT-PMP)'
              : 'Direct P2P Ready (Open NAT)',
        shortLabel: 'Open / Mapped',
        toneClass: 'border-emerald-500/50 bg-emerald-500/15 text-emerald-200',
        dotClass: 'bg-emerald-400',
        summary:
          'Your router has an open public address or automatic UPnP/NAT-PMP port mapping. Any peer — even behind strict mobile CGNAT — can connect directly.',
        guidance: 'Ideal for hosting campaigns with zero relay servers.',
        tier: 'green',
      };
    case 'endpoint_independent_cone':
      return {
        label: 'Direct P2P Ready (Cone NAT)',
        shortLabel: 'Cone NAT',
        toneClass: 'border-emerald-500/45 bg-emerald-500/15 text-emerald-200',
        dotClass: 'bg-emerald-400',
        summary:
          'Endpoint-Independent Mapping detected. Simultaneous UDP hole punching works reliably with both Cone and Symmetric peers.',
        guidance: 'Great for hosting or joining over Room Codes, LAN, or Offline QR.',
        tier: 'green',
      };
    case 'symmetric_sequential':
      return {
        label: `Symmetric NAT (Sequential +${nat.delta})`,
        shortLabel: 'Symmetric (Seq)',
        toneClass: 'border-amber-500/50 bg-amber-500/15 text-amber-200',
        dotClass: 'bg-amber-400',
        summary: `Your router allocates sequential UDP ports (delta ${nat.delta}). Direct P2P works against Open/Cone hosts and via sequential port prediction.`,
        guidance:
          'Works cleanly when joining a Cone/Open Host, or enable UPnP on your router / switch to Wi-Fi IPv6 if hosting.',
        tier: 'amber',
      };
    case 'symmetric_random':
      return {
        label: 'Strict Symmetric NAT / CGNAT',
        shortLabel: 'Strict NAT',
        toneClass: 'border-amber-500/55 bg-amber-500/15 text-amber-200',
        dotClass: 'bg-amber-400',
        summary:
          'Strict Symmetric NAT or carrier-grade NAT (common on cellular 4G/5G). You can join Open/Cone Hosts directly, or connect via IPv6 / same Wi-Fi LAN.',
        guidance:
          'If both Host and Guest have Strict Symmetric NAT without IPv6, have the player on home Wi-Fi (Cone/UPnP) host the campaign, or enable UPnP / IPv6.',
        tier: 'amber',
      };
    case 'udp_blocked_or_offline':
      return {
        label: 'UDP Blocked or Offline',
        shortLabel: 'LAN Only / Offline',
        toneClass: 'border-red-500/50 bg-red-500/15 text-red-200',
        dotClass: 'bg-red-400',
        summary:
          'No STUN servers responded. Outbound UDP may be blocked by a strict firewall, or you are offline.',
        guidance:
          'Same-network LAN play (mDNS / Offline QR tokens) still works without internet access.',
        tier: 'red',
      };
  }
}

export function NatDiagnosticsBadge({
  report,
  testing = false,
  compact = false,
  onRunDiagnostics,
}: NatDiagnosticsBadgeProps) {
  const [expanded, setExpanded] = useState(false);
  const info = describeNatType(report?.nat_type, report);

  if (compact) {
    return (
      <span
        title={`${info.label} — ${info.summary}`}
        className={`inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${info.toneClass}`}
      >
        <span className={`h-1.5 w-1.5 rounded-full ${info.dotClass}`} />
        {info.shortLabel}
        {report?.has_global_ipv6 && (
          <span className="rounded bg-black/25 px-1 font-mono text-[9px] text-sky-200">IPv6</span>
        )}
      </span>
    );
  }

  return (
    <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/80 p-3 space-y-2 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2 min-w-0">
          <span
            className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-semibold ${info.toneClass}`}
          >
            {info.tier === 'green' ? (
              <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
            ) : info.tier === 'amber' ? (
              <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            ) : info.tier === 'red' ? (
              <WifiOff className="h-3.5 w-3.5 shrink-0" />
            ) : (
              <Wifi className="h-3.5 w-3.5 shrink-0" />
            )}
            {info.label}
          </span>

          {report?.has_global_ipv6 && (
            <span className="inline-flex items-center gap-1 rounded-full border border-sky-500/40 bg-sky-500/15 px-2 py-0.5 font-mono text-[10px] text-sky-200">
              <Globe className="h-3 w-3" />
              Global IPv6
            </span>
          )}

          {report?.port_mapping && (
            <span className="rounded-full border border-emerald-500/35 bg-emerald-500/10 px-2 py-0.5 font-mono text-[10px] text-emerald-300">
              {report.port_mapping === 'upnp_igd' ? 'UPnP IGD' : 'NAT-PMP'}
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          {onRunDiagnostics && (
            <button
              type="button"
              disabled={testing}
              onClick={() => void onRunDiagnostics()}
              className="inline-flex items-center gap-1 rounded-lg border border-obsidian-600 bg-obsidian-900 px-2.5 py-1 text-[11px] font-medium text-parchment-200 transition hover:border-amber-500/40 hover:text-amber-200 disabled:opacity-50"
            >
              {testing ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <RefreshCw className="h-3 w-3" />
              )}
              {testing ? 'Testing...' : 'Test NAT'}
            </button>
          )}
          {report && (
            <button
              type="button"
              onClick={() => setExpanded((v) => !v)}
              className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-400 hover:text-parchment-100"
            >
              Details
              {expanded ? (
                <ChevronUp className="h-3 w-3" />
              ) : (
                <ChevronDown className="h-3 w-3" />
              )}
            </button>
          )}
        </div>
      </div>

      <p className="text-[11px] leading-relaxed text-parchment-300">{info.summary}</p>
      {(info.tier === 'amber' || info.tier === 'red') && (
        <div className="flex items-start gap-1.5 rounded-lg border border-amber-500/30 bg-amber-500/10 px-2.5 py-1.5 text-[11px] text-amber-200">
          <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-400" />
          <span>{info.guidance}</span>
        </div>
      )}

      {expanded && report && (
        <div className="border-t border-obsidian-800 pt-2 space-y-1.5 font-mono text-[10px] text-parchment-400">
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            <span>Local UDP Port: {report.local_port}</span>
            <span>External: {report.external_addr ?? 'None'}</span>
            <span>STUN Replies: {report.stun_observations.length}</span>
          </div>
          {report.candidates.length > 0 && (
            <div>
              <div className="mb-1 text-parchment-300">Discovered Candidates ({report.candidates.length}):</div>
              <div className="flex flex-wrap gap-1">
                {report.candidates.map((cand, idx) => (
                  <span
                    key={`${cand.addr}-${idx}`}
                    className="rounded border border-obsidian-700 bg-obsidian-900 px-1.5 py-0.5 text-parchment-200"
                  >
                    {cand.kind}: {cand.addr}
                  </span>
                ))}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
