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
      label: 'Network Not Tested',
      shortLabel: 'Untested',
      toneClass: 'border-obsidian-600 bg-obsidian-850 text-parchment-300',
      dotClass: 'bg-parchment-400',
      summary:
        'Run reachability diagnostics to verify self-hosted Iroh relay connectivity and QUIC Address Discovery (7842/udp).',
      guidance: 'Click "Test Relay" to verify relay status and reflexive public UDP discovery.',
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
          'Your device has a direct public address. Peers connect over Iroh QUIC and upgrade straight to direct P2P.',
        guidance: 'Ideal for hosting campaigns with automatic direct P2P and relay fallback.',
        tier: 'green',
      };
    case 'endpoint_independent_cone':
      return {
        label: report?.relay_connected
          ? 'Relay + Direct P2P Ready (QAD)'
          : 'Direct P2P Ready (QAD)',
        shortLabel: 'Relay + P2P',
        toneClass: 'border-emerald-500/45 bg-emerald-500/15 text-emerald-200',
        dotClass: 'bg-emerald-400',
        summary:
          'Self-hosted Iroh relay connected and QUIC Address Discovery (7842/udp) found your public UDP address for direct P2P hole punching.',
        guidance: 'Ready to host or join over Room Codes, LAN, or Offline QR.',
        tier: 'green',
      };
    case 'symmetric_sequential':
      return {
        label: `Symmetric NAT (Sequential +${nat.delta})`,
        shortLabel: 'Symmetric (Seq)',
        toneClass: 'border-amber-500/50 bg-amber-500/15 text-amber-200',
        dotClass: 'bg-amber-400',
        summary: `Symmetric NAT detected. Connections route immediately through our self-hosted Iroh relay and upgrade to direct P2P whenever reachable.`,
        guidance: 'Multiplayer works reliably through the self-hosted relay.',
        tier: 'amber',
      };
    case 'symmetric_random':
      return {
        label: report?.relay_connected
          ? 'Self-Hosted Relay Connected (Strict NAT)'
          : 'Strict Symmetric NAT / CGNAT',
        shortLabel: report?.relay_connected ? 'Relay Active' : 'Strict NAT',
        toneClass: report?.relay_connected
          ? 'border-emerald-500/45 bg-emerald-500/15 text-emerald-200'
          : 'border-amber-500/55 bg-amber-500/15 text-amber-200',
        dotClass: report?.relay_connected ? 'bg-emerald-400' : 'bg-amber-400',
        summary: report?.relay_connected
          ? 'Connected to our self-hosted Iroh relay. Strict NAT / CGNAT peers can host and join reliably, upgrading to direct P2P when possible.'
          : 'Strict Symmetric NAT or CGNAT detected without relay connectivity.',
        guidance: report?.relay_connected
          ? 'Traffic is end-to-end encrypted with Ed25519 TLS 1.3 through our self-hosted relay.'
          : 'Check your Self-Hosted Iroh Relay URL in Settings → Multiplayer.',
        tier: report?.relay_connected ? 'green' : 'amber',
      };
    case 'udp_blocked_or_offline':
      return {
        label: 'Relay Unreachable / Offline',
        shortLabel: 'LAN Only / Offline',
        toneClass: 'border-red-500/50 bg-red-500/15 text-red-200',
        dotClass: 'bg-red-400',
        summary:
          'Unable to reach the configured self-hosted Iroh relay or discover a public UDP address.',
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

          {report?.relay_connected && report.relay_url && (
            <span className="rounded-full border border-emerald-500/35 bg-emerald-500/10 px-2 py-0.5 font-mono text-[10px] text-emerald-300">
              Relay: {report.relay_url.replace(/^https?:\/\//, '').replace(/\/$/, '')}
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
              {testing ? 'Testing...' : 'Test Relay'}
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
            <span>External (QAD): {report.external_addr ?? 'None'}</span>
            <span>Relay: {report.relay_url ?? 'Disabled'}</span>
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
