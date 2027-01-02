import { useCallback, useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Download,
  HardDrive,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  Smartphone,
  Sparkles,
  Trash2,
  Zap,
} from 'lucide-react';
import type {
  HardwareRecommendationReport,
  LocalRuntimeDiagnostics,
  ModelDownloadEvent,
  PublicSettingsView,
  RecommendedModelEntry,
} from '../../types/ipc';
import { formatError } from '../../lib/srd';
import { api } from '../../lib/tauri';
import { LocalImageModelsPanel } from './LocalImageModelsPanel';
import { OnDeviceArtRuntimeCard } from './OnDeviceArtRuntimeCard';

interface MobileModelsPanelProps {
  secretStoreBackend: string;
  onSettingsUpdated: (view: PublicSettingsView) => void;
  onStatusMessage: (msg: string) => void;
  onErrorMessage: (msg: string) => void;
}

interface ActiveTransfer {
  downloadedBytes: number;
  totalBytes: number | null;
  speedBytesPerSec: number;
  fraction: number | null;
  verifying: boolean;
}

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
  if (bytes >= 1024) {
    return `${(bytes / 1024).toFixed(0)} KB`;
  }
  return `${bytes} B`;
}

function formatMb(mb: number): string {
  if (mb >= 1024) {
    return `${(mb / 1024).toFixed(1)} GB`;
  }
  return `${mb} MB`;
}

export function MobileModelsPanel({
  secretStoreBackend,
  onSettingsUpdated,
  onStatusMessage,
  onErrorMessage,
}: MobileModelsPanelProps) {
  const [report, setReport] = useState<HardwareRecommendationReport | null>(null);
  const [diagnostics, setDiagnostics] = useState<LocalRuntimeDiagnostics | null>(null);
  const [loading, setLoading] = useState(true);
  const [ramOverride, setRamOverride] = useState<string>('auto');
  const [showAllTiers, setShowAllTiers] = useState(false);
  const [transfers, setTransfers] = useState<Record<string, ActiveTransfer>>({});
  const [busyModelId, setBusyModelId] = useState<string | null>(null);
  const [autoSceneOnTurn, setAutoSceneOnTurn] = useState(false);

  useEffect(() => {
    void api
      .getAppSettings()
      .then((view) => setAutoSceneOnTurn(view.settings.image_art.auto_generate_on_turn))
      .catch(() => {});
  }, []);

  async function handleToggleAutoScene(enabled: boolean) {
    setAutoSceneOnTurn(enabled);
    try {
      const current = await api.getAppSettings();
      const updated = await api.updateAppSettings({
        ...current.settings,
        image_art: {
          ...current.settings.image_art,
          auto_generate_on_turn: enabled,
        },
      });
      onSettingsUpdated(updated);
    } catch (err) {
      onErrorMessage(formatError(err));
    }
  }

  const loadProfile = useCallback(
    async (overrideSelection: string) => {
      setLoading(true);
      try {
        const ramGb = overrideSelection === 'auto' ? null : Number(overrideSelection);
        const [res, diag] = await Promise.all([
          api.getHardwareProfileAndModels(ramGb),
          api.getLocalRuntimeDiagnostics().catch(() => null),
        ]);
        setReport(res);
        setDiagnostics(diag);
      } catch (err) {
        onErrorMessage(formatError(err));
      } finally {
        setLoading(false);
      }
    },
    [onErrorMessage],
  );

  useEffect(() => {
    void loadProfile(ramOverride);
  }, [loadProfile, ramOverride]);

  async function handleStartOrResume(entry: RecommendedModelEntry) {
    const modelId = entry.spec.id;
    onErrorMessage('');
    setTransfers((prev) => ({
      ...prev,
      [modelId]: {
        downloadedBytes:
          entry.install_status.status === 'partial' ? entry.install_status.downloaded_bytes : 0,
        totalBytes:
          entry.install_status.status === 'partial'
            ? entry.install_status.total_bytes
            : entry.spec.approx_size_mb * 1024 * 1024,
        speedBytesPerSec: 0,
        fraction: null,
        verifying: false,
      },
    }));

    const onEvent = (ev: ModelDownloadEvent) => {
      switch (ev.event) {
        case 'started':
          setTransfers((prev) => ({
            ...prev,
            [modelId]: {
              downloadedBytes: ev.data.resumed_from_bytes,
              totalBytes: ev.data.total_bytes,
              speedBytesPerSec: 0,
              fraction:
                ev.data.total_bytes && ev.data.total_bytes > 0
                  ? ev.data.resumed_from_bytes / ev.data.total_bytes
                  : 0,
              verifying: false,
            },
          }));
          break;
        case 'progress':
          setTransfers((prev) => ({
            ...prev,
            [modelId]: {
              downloadedBytes: ev.data.downloaded_bytes,
              totalBytes: ev.data.total_bytes,
              speedBytesPerSec: ev.data.speed_bytes_per_sec,
              fraction: ev.data.fraction,
              verifying: false,
            },
          }));
          break;
        case 'verifying':
          setTransfers((prev) => ({
            ...prev,
            [modelId]: {
              ...(prev[modelId] ?? {
                downloadedBytes: 0,
                totalBytes: null,
                speedBytesPerSec: 0,
                fraction: 1,
              }),
              verifying: true,
            },
          }));
          break;
        case 'completed':
          setTransfers((prev) => {
            const next = { ...prev };
            delete next[modelId];
            return next;
          });
          onStatusMessage(
            `${entry.spec.name} downloaded & ${ev.data.verified ? 'SHA-256 verified' : 'saved'} (${formatBytes(ev.data.file_size_bytes)}).`,
          );
          break;
        case 'paused':
          setTransfers((prev) => {
            const next = { ...prev };
            delete next[modelId];
            return next;
          });
          onStatusMessage(
            `Paused ${entry.spec.name} at ${formatBytes(ev.data.downloaded_bytes)}. Partial file preserved for HTTP Range resume.`,
          );
          break;
        case 'error':
          setTransfers((prev) => {
            const next = { ...prev };
            delete next[modelId];
            return next;
          });
          onErrorMessage(`[${ev.data.code}] ${ev.data.message}`);
          break;
      }
    };

    try {
      await api.downloadMobileModel(modelId, onEvent);
    } catch (err) {
      const msg = formatError(err);
      if (!msg.includes('[cancelled]')) {
        onErrorMessage(msg);
      }
      setTransfers((prev) => {
        const next = { ...prev };
        delete next[modelId];
        return next;
      });
    } finally {
      await loadProfile(ramOverride);
    }
  }

  async function handlePause(modelId: string) {
    try {
      await api.cancelModelDownload(modelId);
    } catch (err) {
      onErrorMessage(formatError(err));
    }
  }

  async function handleDelete(entry: RecommendedModelEntry) {
    setBusyModelId(entry.spec.id);
    try {
      await api.deleteMobileModel(entry.spec.id);
      onStatusMessage(`Removed local files for ${entry.spec.name}.`);
      const refreshedSettings = await api.getAppSettings();
      onSettingsUpdated(refreshedSettings);
      await loadProfile(ramOverride);
    } catch (err) {
      onErrorMessage(formatError(err));
    } finally {
      setBusyModelId(null);
    }
  }

  async function handleActivate(entry: RecommendedModelEntry) {
    setBusyModelId(entry.spec.id);
    try {
      const updated = await api.activateLocalModel(entry.spec.id, null);
      onSettingsUpdated(updated);
      onStatusMessage(`Activated ${entry.spec.name} as the active on-device GGUF model.`);
      await loadProfile(ramOverride);
    } catch (err) {
      onErrorMessage(formatError(err));
    } finally {
      setBusyModelId(null);
    }
  }

  if (loading && !report) {
    return (
      <div className="flex items-center justify-center gap-2 py-10 text-parchment-400">
        <Loader2 className="h-4 w-4 animate-spin text-amber-400" />
        Probing device RAM, SoC, and storage headroom...
      </div>
    );
  }

  if (!report) return null;

  const { hardware } = report;

  return (
    <div className="space-y-4 text-xs">
      {/* Device Hardware Profile Summary */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/80 p-3.5 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 font-semibold text-parchment-100">
            <Smartphone className="h-4 w-4 text-amber-400" />
            Hardware Profiler &amp; Mobile Readiness
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <select
              value={ramOverride}
              onChange={(e) => setRamOverride(e.target.value)}
              aria-label="Preview RAM Tier"
              className="rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-200"
            >
              <option value="auto">Auto-Detect RAM</option>
              <option value="16">Simulate Flagship (16 GB)</option>
              <option value="8">Simulate Mid-Range (8 GB)</option>
              <option value="6">Simulate Entry (6 GB)</option>
              <option value="4">Simulate Constrained (4 GB)</option>
            </select>
            <button
              type="button"
              onClick={() => void loadProfile(ramOverride)}
              className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-300 hover:border-amber-500/40 hover:text-amber-200"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
              Re-probe
            </button>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
          <div className="rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2.5">
            <div className="flex items-center gap-1 text-[10px] uppercase tracking-wider text-parchment-400">
              <Cpu className="h-3 w-3 text-amber-400" />
              RAM / Tier
            </div>
            <div className="mt-1 font-mono text-sm font-bold text-parchment-50">
              {formatMb(hardware.total_ram_mb)}
            </div>
            <div className="mt-0.5 text-[10px] text-amber-300">
              {report.recommended_tier_label}
              {hardware.ram_overridden ? ' (Sim)' : ''}
            </div>
          </div>

          <div className="rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2.5">
            <div className="flex items-center gap-1 text-[10px] uppercase tracking-wider text-parchment-400">
              <HardDrive className="h-3 w-3 text-sky-400" />
              Free Storage
            </div>
            <div className="mt-1 font-mono text-sm font-bold text-parchment-50">
              {formatMb(hardware.free_disk_mb)}
            </div>
            <div className="mt-0.5 text-[10px] text-parchment-400">
              of {formatMb(hardware.total_disk_mb)}
            </div>
          </div>

          <div className="rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2.5">
            <div className="text-[10px] uppercase tracking-wider text-parchment-400">
              SoC / CPU ({hardware.cpu_cores} cores)
            </div>
            <div
              className="mt-1 truncate font-mono text-[11px] font-semibold text-parchment-100"
              title={hardware.soc_or_cpu}
            >
              {hardware.soc_or_cpu}
            </div>
            <div className="mt-0.5 text-[10px] text-parchment-400">
              {hardware.platform} · {hardware.arch} · {hardware.recommended_accelerator.toUpperCase()}
            </div>
          </div>

          <div className="rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2.5">
            <div className="flex items-center gap-1 text-[10px] uppercase tracking-wider text-parchment-400">
              <ShieldCheck className="h-3 w-3 text-emerald-400" />
              SecretStore
            </div>
            <div
              className="mt-1 truncate font-mono text-[11px] font-semibold text-emerald-300"
              title={secretStoreBackend}
            >
              {secretStoreBackend}
            </div>
            <div className="mt-0.5 text-[10px] text-parchment-400">
              {hardware.os_version ?? 'OS Keystore / Keyring'}
            </div>
          </div>
        </div>

        <p className="text-[11px] text-parchment-300 leading-relaxed">
          <strong className="text-amber-300">Tier Guidance:</strong> {report.complexity_note}
        </p>

        {report.low_ram_warning && (
          <div className="flex items-start gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 p-2.5 text-[11px] text-amber-200">
            <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400 mt-0.5" />
            <span>{report.low_ram_warning}</span>
          </div>
        )}
      </div>

      {/* Live NPU & Inference Backend Verification */}
      {(() => {
        const probe = diagnostics?.hardware.runtime_probe ?? hardware.runtime_probe;
        const active = probe.active_backend;
        const isUsingNpu = diagnostics ? diagnostics.is_using_npu : Boolean(active?.is_using_npu);
        const isUsingGpu = diagnostics ? diagnostics.is_using_gpu : Boolean(active?.is_using_gpu);
        const isNpuReady = diagnostics ? diagnostics.is_npu_runtime_ready : hardware.npu_runtime_ready;
        const isNpuDetected = diagnostics ? diagnostics.is_npu_hardware_detected : hardware.npu_detected;
        const showAndroidHexagon =
          hardware.platform === 'android' ||
          hardware.has_hexagon_rpc ||
          hardware.has_hexagon_skels ||
          hardware.hexagon_adsp_path_configured;

        let badgeLabel = 'CPU Runtime';
        let badgeClasses = 'border-obsidian-600 bg-obsidian-800 text-parchment-200';
        if (isUsingNpu) {
          badgeLabel = 'NPU Active';
          badgeClasses = 'border-emerald-500/50 bg-emerald-500/15 text-emerald-300';
        } else if (isNpuReady) {
          badgeLabel = 'NPU Runtime Ready';
          badgeClasses = 'border-emerald-500/40 bg-emerald-500/10 text-emerald-200';
        } else if (isUsingGpu) {
          badgeLabel = 'GPU Offload Active';
          badgeClasses = 'border-sky-500/50 bg-sky-500/15 text-sky-300';
        } else if (probe.gpu_available) {
          badgeLabel = 'GPU Offload Ready';
          badgeClasses = 'border-sky-500/40 bg-sky-500/10 text-sky-200';
        } else if (isNpuDetected) {
          badgeLabel = 'CPU Only — NPU Not Active';
          badgeClasses = 'border-amber-500/50 bg-amber-500/15 text-amber-200';
        }

        return (
          <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/80 p-3.5 space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2 font-semibold text-parchment-100">
                <Zap className="h-4 w-4 text-amber-400" />
                <span>NPU &amp; Inference Backend Verification</span>
                <span
                  className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badgeClasses}`}
                >
                  {badgeLabel}
                </span>
              </div>
              <button
                type="button"
                onClick={() => void loadProfile(ramOverride)}
                className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-300 hover:border-amber-500/40 hover:text-amber-200"
              >
                <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
                Verify Runtime
              </button>
            </div>

            <p className="text-[11px] text-parchment-200 leading-relaxed">
              {diagnostics?.summary ?? probe.diagnostic_note}
            </p>

            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              <div className="rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2">
                <div className="text-[10px] uppercase tracking-wider text-parchment-400">
                  Hardware NPU
                </div>
                <div className="mt-0.5 font-mono text-[11px] font-semibold text-parchment-100 truncate">
                  {hardware.npu_vendor_or_name ?? (isNpuDetected ? 'Detected' : 'None detected')}
                </div>
                <div className="mt-0.5 text-[10px] text-parchment-400">
                  {isNpuReady
                    ? 'Compiled backend sees NPU'
                    : isNpuDetected
                      ? 'Hardware present · not wired to ggml'
                      : 'CPU / GPU device'}
                </div>
              </div>

              <div className="rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2">
                <div className="text-[10px] uppercase tracking-wider text-parchment-400">
                  Active / Target Backend
                </div>
                <div className="mt-0.5 font-mono text-[11px] font-semibold text-parchment-100 truncate">
                  {hardware.active_inference_backend}
                </div>
                <div className="mt-0.5 text-[10px] text-parchment-400">
                  Pref: {(diagnostics?.configured_preference ?? 'auto').toUpperCase()} · Layers:{' '}
                  {diagnostics?.configured_gpu_layers !== null &&
                  diagnostics?.configured_gpu_layers !== undefined
                    ? diagnostics.configured_gpu_layers
                    : 'Auto'}
                </div>
              </div>

              <div className="rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2">
                <div className="text-[10px] uppercase tracking-wider text-parchment-400">
                  Last Loaded Model
                </div>
                <div
                  className="mt-0.5 font-mono text-[11px] font-semibold text-parchment-100 truncate"
                  title={active?.device_name ?? 'No local model loaded yet'}
                >
                  {active ? `${active.device_name} (${active.offloaded_layers}L)` : 'Not loaded yet'}
                </div>
                <div className="mt-0.5 text-[10px] text-parchment-400 truncate">
                  {active ? `${active.backend} · ${active.model_name}` : 'Run a local turn to verify'}
                </div>
              </div>
            </div>

            {showAndroidHexagon && (
              <div className="flex flex-wrap items-center gap-1.5 text-[10px]">
                <span className="text-parchment-400 font-semibold uppercase tracking-wider mr-1">
                  Snapdragon Hexagon:
                </span>
                <span
                  className={`rounded border px-1.5 py-0.5 font-mono ${
                    hardware.has_hexagon_rpc
                      ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300'
                      : 'border-amber-500/40 bg-amber-500/10 text-amber-300'
                  }`}
                >
                  libcdsprpc.so: {hardware.has_hexagon_rpc ? 'OK' : 'Missing'}
                </span>
                <span
                  className={`rounded border px-1.5 py-0.5 font-mono ${
                    hardware.has_hexagon_skels
                      ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300'
                      : 'border-amber-500/40 bg-amber-500/10 text-amber-300'
                  }`}
                >
                  HTP Skels: {hardware.has_hexagon_skels ? 'Bundled' : 'Not Bundled'}
                </span>
                <span
                  className={`rounded border px-1.5 py-0.5 font-mono ${
                    hardware.hexagon_adsp_path_configured
                      ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300'
                      : 'border-amber-500/40 bg-amber-500/10 text-amber-300'
                  }`}
                >
                  ADSP_LIBRARY_PATH: {hardware.hexagon_adsp_path_configured ? 'Set' : 'Unset'}
                </span>
              </div>
            )}

            {probe.devices.length > 0 && (
              <div className="space-y-1">
                <div className="text-[10px] uppercase tracking-wider text-parchment-400">
                  Enumerated ggml Runtime Devices ({probe.devices.length})
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {probe.devices.map((dev) => (
                    <span
                      key={`${dev.index}-${dev.name}`}
                      className="rounded border border-obsidian-700 bg-obsidian-900 px-2 py-0.5 font-mono text-[10px] text-parchment-200"
                      title={dev.description}
                    >
                      [{dev.index}] {dev.name} · {dev.backend} ({dev.device_kind.toUpperCase()}
                      {dev.memory_total_mb > 0 ? `, ${formatMb(dev.memory_total_mb)}` : ''})
                    </span>
                  ))}
                </div>
              </div>
            )}

            {active?.fallback_reason && (
              <div className="flex items-start gap-2 rounded-lg border border-amber-500/35 bg-amber-500/10 p-2 text-[11px] text-amber-200">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-400 mt-0.5" />
                <span>Fallback note: {active.fallback_reason}</span>
              </div>
            )}

            {diagnostics?.next_steps && (
              <div className="rounded-lg border border-obsidian-700 bg-obsidian-900/75 p-2.5 text-[11px] text-parchment-300 leading-relaxed">
                <strong className="text-amber-300">How to enable NPU / GPU acceleration: </strong>
                {diagnostics.next_steps}
              </div>
            )}
          </div>
        );
      })()}

      {/* Section Header: Top 3 Recommended vs All Tiers */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
          <Sparkles className="h-4 w-4 text-amber-400" />
          {showAllTiers
            ? 'All Curated On-Device Tiers (mobile_models.json)'
            : `Top 3 Recommended — ${report.recommended_tier_label}`}
        </div>
        <button
          type="button"
          onClick={() => setShowAllTiers((v) => !v)}
          className="rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1 text-[11px] text-parchment-300 hover:border-amber-500/40 hover:text-amber-200"
        >
          {showAllTiers ? 'Show Top 3 Only' : 'Browse All Tiers'}
        </button>
      </div>

      {/* Model Cards */}
      {!showAllTiers ? (
        <div className="space-y-2.5">
          {report.recommended_models.map((entry) => (
            <ModelCard
              key={entry.spec.id}
              entry={entry}
              transfer={transfers[entry.spec.id]}
              busy={busyModelId === entry.spec.id}
              onDownload={() => void handleStartOrResume(entry)}
              onPause={() => void handlePause(entry.spec.id)}
              onActivate={() => void handleActivate(entry)}
              onDelete={() => void handleDelete(entry)}
            />
          ))}
        </div>
      ) : (
        <div className="space-y-4">
          {report.all_tiers.map((tier) => (
            <div key={tier.id} className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="font-semibold text-parchment-200">
                  {tier.label}{' '}
                  {tier.is_recommended_for_device && (
                    <span className="ml-1 rounded-full bg-amber-500/20 px-2 py-0.5 text-[10px] font-semibold text-amber-300">
                      Recommended
                    </span>
                  )}
                </span>
                <span className="text-[10px] text-parchment-400">
                  Budget ≤ {tier.recommended_ram_budget_pct}% RAM
                </span>
              </div>
              <div className="space-y-2">
                {tier.models.map((entry) => (
                  <ModelCard
                    key={entry.spec.id}
                    entry={entry}
                    transfer={transfers[entry.spec.id]}
                    busy={busyModelId === entry.spec.id}
                    onDownload={() => void handleStartOrResume(entry)}
                    onPause={() => void handlePause(entry.spec.id)}
                    onActivate={() => void handleActivate(entry)}
                    onDelete={() => void handleDelete(entry)}
                  />
                ))}
              </div>
            </div>
          ))}
        </div>
      )}

      {/* On-Device Art Runtime Readiness & Auto-Backdrop Toggle */}
      <OnDeviceArtRuntimeCard
        autoSceneEnabled={autoSceneOnTurn}
        onToggleAutoScene={(enabled) => void handleToggleAutoScene(enabled)}
      />

      {/* On-Device Scene Art Models (stable-diffusion.cpp & QNN Packs) */}
      <LocalImageModelsPanel
        onSettingsUpdated={onSettingsUpdated}
        onStatusMessage={onStatusMessage}
        onErrorMessage={onErrorMessage}
      />

      <div className="rounded-lg border border-obsidian-800 bg-obsidian-950/60 p-2.5 text-[10px] text-parchment-400 space-y-1">
        <div>
          Catalog v{report.catalog_version} ({report.catalog_updated_at}) · Resumable HTTP{' '}
          <code className="text-parchment-200">Range</code> + streaming{' '}
          <code className="text-parchment-200">SHA-256</code> verification.
        </div>
        <div className="truncate font-mono" title={hardware.models_dir}>
          Models Dir: {hardware.models_dir}
        </div>
      </div>
    </div>
  );
}

interface ModelCardProps {
  entry: RecommendedModelEntry;
  transfer?: ActiveTransfer;
  busy: boolean;
  onDownload: () => void;
  onPause: () => void;
  onActivate: () => void;
  onDelete: () => void;
}

function ModelCard({
  entry,
  transfer,
  busy,
  onDownload,
  onPause,
  onActivate,
  onDelete,
}: ModelCardProps) {
  const { spec, install_status: status } = entry;
  const isDownloading = Boolean(transfer);
  const partialPct =
    status.status === 'partial' && status.total_bytes && status.total_bytes > 0
      ? Math.round((status.downloaded_bytes / status.total_bytes) * 100)
      : null;

  return (
    <div
      className={`rounded-xl border p-3.5 transition space-y-2.5 ${
        entry.is_active_local_model
          ? 'border-amber-500/60 bg-amber-500/10'
          : 'border-obsidian-700 bg-obsidian-950/75'
      }`}
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0 space-y-0.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="inline-flex h-5 w-5 items-center justify-center rounded-md bg-amber-500/20 font-mono text-[11px] font-bold text-amber-300">
              #{spec.rank}
            </span>
            <span className="font-semibold text-parchment-50">{spec.name}</span>
            <span className="rounded bg-obsidian-800 px-1.5 py-0.5 font-mono text-[10px] text-parchment-300">
              {spec.quantization}
            </span>
            {entry.is_active_local_model && (
              <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/20 px-2 py-0.5 text-[10px] font-semibold text-emerald-300">
                <CheckCircle2 className="h-3 w-3" />
                Active Local Model
              </span>
            )}
          </div>
          <div className="font-mono text-[10px] text-parchment-400 truncate">{spec.repo}</div>
        </div>

        <div className="flex flex-wrap items-center gap-1 text-[10px]">
          <span className="rounded border border-obsidian-700 bg-obsidian-900 px-1.5 py-0.5 font-mono text-parchment-200">
            ~{formatMb(spec.approx_size_mb)}
          </span>
          <span className="rounded border border-obsidian-700 bg-obsidian-900 px-1.5 py-0.5 font-mono text-parchment-300">
            {spec.recommended_ctx} ctx
          </span>
          <span
            className={`rounded border px-1.5 py-0.5 ${
              entry.fits_ram && entry.fits_disk
                ? 'border-emerald-500/35 bg-emerald-500/10 text-emerald-300'
                : 'border-amber-500/40 bg-amber-500/10 text-amber-300'
            }`}
          >
            {!entry.fits_disk
              ? `Need ${formatMb(spec.min_free_disk_mb)} disk`
              : !entry.fits_ram
                ? 'Tight RAM'
                : 'Fits Device'}
          </span>
          <span className="rounded border border-obsidian-700 bg-obsidian-900 px-1.5 py-0.5 text-parchment-300">
            {spec.sha256 ? 'Pinned SHA-256' : 'HF API SHA-256'}
          </span>
        </div>
      </div>

      <p className="text-[11px] text-parchment-300 leading-relaxed">{spec.strengths}</p>

      {/* Live Transfer Progress */}
      {transfer && (
        <div className="space-y-1.5 rounded-lg border border-amber-500/30 bg-obsidian-900/90 p-2.5">
          <div className="flex items-center justify-between text-[11px]">
            <span className="flex items-center gap-1.5 text-amber-200 font-medium">
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
              {transfer.verifying
                ? 'Verifying SHA-256 digest...'
                : `Downloading ${formatBytes(transfer.downloadedBytes)}${
                    transfer.totalBytes ? ` / ${formatBytes(transfer.totalBytes)}` : ''
                  }`}
            </span>
            <span className="font-mono text-parchment-300">
              {transfer.verifying
                ? '100%'
                : `${transfer.fraction !== null ? Math.round(transfer.fraction * 100) : 0}%${
                    transfer.speedBytesPerSec > 0
                      ? ` · ${formatBytes(transfer.speedBytesPerSec)}/s`
                      : ''
                  }`}
            </span>
          </div>
          <div className="h-2 w-full overflow-hidden rounded-full bg-obsidian-800">
            <div
              className="h-full rounded-full bg-gradient-to-r from-amber-500 to-amber-300 transition-all duration-150"
              style={{
                width: `${
                  transfer.verifying
                    ? 100
                    : Math.max(3, Math.round((transfer.fraction ?? 0) * 100))
                }%`,
              }}
            />
          </div>
        </div>
      )}

      {/* Action Footer */}
      <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
        <div className="text-[11px] text-parchment-400">
          {status.status === 'installed' ? (
            <span className="inline-flex items-center gap-1 text-emerald-300">
              <ShieldCheck className="h-3.5 w-3.5" />
              Installed ({formatBytes(status.file_size_bytes)})
              {status.verified ? ' · SHA-256 Verified' : ''}
            </span>
          ) : status.status === 'partial' ? (
            <span className="text-amber-300">
              Paused: {formatBytes(status.downloaded_bytes)} saved
              {partialPct !== null ? ` (${partialPct}%)` : ''} — ready to resume
            </span>
          ) : (
            <span>Not downloaded</span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {isDownloading ? (
            <button
              type="button"
              onClick={onPause}
              disabled={transfer?.verifying}
              className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-3 py-1.5 font-semibold text-amber-200 hover:bg-amber-500/25 disabled:opacity-40"
            >
              <Pause className="h-3.5 w-3.5" />
              Pause
            </button>
          ) : status.status === 'installed' ? (
            <>
              {!entry.is_active_local_model && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={onActivate}
                  className="inline-flex items-center gap-1 rounded-lg bg-amber-500 px-3 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                >
                  <CheckCircle2 className="h-3.5 w-3.5" />
                  Use Local Model
                </button>
              )}
              <button
                type="button"
                disabled={busy}
                onClick={onDelete}
                className="inline-flex items-center gap-1 rounded-lg border border-red-500/40 bg-red-500/15 px-2.5 py-1.5 text-red-200 hover:bg-red-500/25 disabled:opacity-40"
              >
                <Trash2 className="h-3.5 w-3.5" />
                Delete
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                disabled={busy || !entry.fits_disk}
                onClick={onDownload}
                className="inline-flex items-center gap-1 rounded-lg bg-amber-500 px-3 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
              >
                {status.status === 'partial' ? (
                  <>
                    <Play className="h-3.5 w-3.5" />
                    Resume Download
                  </>
                ) : (
                  <>
                    <Download className="h-3.5 w-3.5" />
                    Download GGUF
                  </>
                )}
              </button>
              {status.status === 'partial' && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={onDelete}
                  className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 text-parchment-300 hover:border-red-500/40 hover:text-red-200 disabled:opacity-40"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  Discard
                </button>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
