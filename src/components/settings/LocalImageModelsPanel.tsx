import { useCallback, useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Download,
  Image as ImageIcon,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import type {
  LocalImageModelEntry,
  LocalImageModelsReport,
  ModelDownloadEvent,
  PublicSettingsView,
} from '../../types/ipc';
import { formatError } from '../../lib/srd';
import { api } from '../../lib/tauri';

interface LocalImageModelsPanelProps {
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
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${bytes} B`;
}

function formatMb(mb: number): string {
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`;
}

export function LocalImageModelsPanel({
  onSettingsUpdated,
  onStatusMessage,
  onErrorMessage,
}: LocalImageModelsPanelProps) {
  const [report, setReport] = useState<LocalImageModelsReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [transfers, setTransfers] = useState<Record<string, ActiveTransfer>>({});
  const [busyId, setBusyId] = useState<string | null>(null);

  const loadReport = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.getLocalImageModelsStatus(null);
      setReport(res);
    } catch (err) {
      onErrorMessage(formatError(err));
    } finally {
      setLoading(false);
    }
  }, [onErrorMessage]);

  useEffect(() => {
    void loadReport();
  }, [loadReport]);

  async function handleDownload(entry: LocalImageModelEntry) {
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
            `${entry.spec.name} downloaded (${formatBytes(ev.data.file_size_bytes)}).`,
          );
          break;
        case 'paused':
          setTransfers((prev) => {
            const next = { ...prev };
            delete next[modelId];
            return next;
          });
          onStatusMessage(
            `Paused ${entry.spec.name} at ${formatBytes(ev.data.downloaded_bytes)} (HTTP Range resume ready).`,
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
      await api.downloadLocalImageModel(modelId, onEvent);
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
      await loadReport();
    }
  }

  async function handlePause(modelId: string) {
    try {
      await api.cancelLocalImageModelDownload(modelId);
    } catch (err) {
      onErrorMessage(formatError(err));
    }
  }

  async function handleActivate(entry: LocalImageModelEntry) {
    setBusyId(entry.spec.id);
    try {
      const updated = await api.activateLocalImageModel(entry.spec.id);
      onSettingsUpdated(updated);
      onStatusMessage(
        entry.spec.kind === 'taesd'
          ? `Enabled ${entry.spec.name} for fast low-RAM VAE decoding.`
          : entry.spec.kind === 'bg_remover'
            ? `${entry.spec.name} is ready for LiteRT GPU portrait cutouts.`
            : entry.spec.kind === 'qnn_pack'
              ? `Activated ${entry.spec.name} for QNN HTP NPU art generation.`
              : `Activated ${entry.spec.name} for 100% offline on-device scene painting.`,
      );
      await loadReport();
    } catch (err) {
      onErrorMessage(formatError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleDelete(entry: LocalImageModelEntry) {
    setBusyId(entry.spec.id);
    try {
      await api.deleteLocalImageModel(entry.spec.id);
      onStatusMessage(`Deleted local files for ${entry.spec.name}.`);
      const refreshed = await api.getAppSettings();
      onSettingsUpdated(refreshed);
      await loadReport();
    } catch (err) {
      onErrorMessage(formatError(err));
    } finally {
      setBusyId(null);
    }
  }

  if (loading && !report) {
    return (
      <div className="flex items-center gap-2 rounded-lg border border-obsidian-800 bg-obsidian-900/60 p-3 text-[11px] text-parchment-400">
        <Loader2 className="h-3.5 w-3.5 animate-spin text-amber-400" />
        Checking isolated stable-diffusion.cpp runtime &amp; local image models...
      </div>
    );
  }

  if (!report) return null;

  return (
    <div className="space-y-2.5 rounded-xl border border-obsidian-700/90 bg-obsidian-900/70 p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
          <ImageIcon className="h-3.5 w-3.5 text-amber-400" />
          On-Device Stable Diffusion (`stable-diffusion.cpp`)
        </div>
        <div className="flex items-center gap-1.5">
          <span
            className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-semibold ${
              report.runtime.available
                ? 'bg-emerald-500/20 text-emerald-300'
                : 'bg-amber-500/20 text-amber-300'
            }`}
          >
            {report.runtime.available ? (
              <>
                <CheckCircle2 className="h-3 w-3" />
                Runtime Ready
              </>
            ) : (
              <>
                <AlertTriangle className="h-3 w-3" />
                Runtime Not Bundled
              </>
            )}
          </span>
          <button
            type="button"
            onClick={() => void loadReport()}
            title="Re-check native SD runtime and model files"
            className="inline-flex items-center gap-1 rounded border border-obsidian-700 bg-obsidian-950 px-2 py-0.5 text-[10px] text-parchment-300 hover:border-amber-500/40"
          >
            <RefreshCw className={`h-2.5 w-2.5 ${loading ? 'animate-spin' : ''}`} />
            Refresh
          </button>
        </div>
      </div>

      <div
        className={`rounded-lg border p-2 text-[11px] leading-relaxed ${
          report.runtime.available
            ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-200'
            : 'border-amber-500/35 bg-amber-500/10 text-amber-200'
        }`}
      >
        <div className="font-mono text-[10px] opacity-90">
          {report.runtime.backend_info ?? report.runtime.library_name}
        </div>
        <div>{report.runtime.hint}</div>
      </div>

      <div className="flex items-start gap-1.5 text-[11px] text-parchment-300">
        <Cpu className="h-3.5 w-3.5 shrink-0 text-amber-400 mt-0.5" />
        <span>{report.ram_guidance}</span>
      </div>

      <div className="space-y-2">
        {report.models.map((entry) => {
          const { spec, install_status: status } = entry;
          const transfer = transfers[spec.id];
          const isDownloading = Boolean(transfer);
          const busy = busyId === spec.id;
          const partialPct =
            status.status === 'partial' && status.total_bytes && status.total_bytes > 0
              ? Math.round((status.downloaded_bytes / status.total_bytes) * 100)
              : null;

          return (
            <div
              key={spec.id}
              className={`rounded-lg border p-2.5 space-y-2 ${
                entry.is_active
                  ? 'border-amber-500/60 bg-amber-500/10'
                  : 'border-obsidian-800 bg-obsidian-950/75'
              }`}
            >
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="font-semibold text-parchment-50">{spec.name}</span>
                    <span className="rounded bg-obsidian-800 px-1.5 py-0.5 font-mono text-[10px] text-parchment-300">
                      {spec.kind === 'taesd'
                        ? 'Tiny VAE'
                        : spec.kind === 'bg_remover'
                          ? 'Cutout CNN'
                          : spec.kind === 'qnn_pack'
                            ? 'QNN Pack'
                            : spec.quantization}
                    </span>
                    {entry.is_active && (
                      <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/20 px-2 py-0.5 text-[10px] font-semibold text-emerald-300">
                        <CheckCircle2 className="h-3 w-3" />
                        Active
                      </span>
                    )}
                  </div>
                  <div className="font-mono text-[10px] text-parchment-400 truncate">
                    {spec.repo} / {spec.filename}
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-1 text-[10px]">
                  <span className="rounded border border-obsidian-700 bg-obsidian-900 px-1.5 py-0.5 font-mono text-parchment-200">
                    ~{formatMb(spec.approx_size_mb)}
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
                        ? `Rec ${spec.min_ram_gb}GB+ RAM`
                        : `${spec.min_ram_gb}GB+ OK`}
                  </span>
                </div>
              </div>

              <p className="text-[11px] text-parchment-300 leading-snug">{spec.strengths}</p>

              {transfer && (
                <div className="space-y-1 rounded border border-amber-500/30 bg-obsidian-900 p-2">
                  <div className="flex items-center justify-between text-[10px]">
                    <span className="flex items-center gap-1 text-amber-200">
                      <Loader2 className="h-3 w-3 animate-spin" />
                      {transfer.verifying
                        ? 'Verifying SHA-256...'
                        : `${formatBytes(transfer.downloadedBytes)}${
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
                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-obsidian-800">
                    <div
                      className="h-full rounded-full bg-gradient-to-r from-amber-500 to-amber-300 transition-all"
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

              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="text-[10px] text-parchment-400">
                  {status.status === 'installed' ? (
                    <span className="inline-flex items-center gap-1 text-emerald-300">
                      <ShieldCheck className="h-3 w-3" />
                      Installed ({formatBytes(status.file_size_bytes)})
                      {status.verified ? ' · SHA-256 Verified' : ''}
                    </span>
                  ) : status.status === 'partial' ? (
                    <span className="text-amber-300">
                      Paused: {formatBytes(status.downloaded_bytes)}
                      {partialPct !== null ? ` (${partialPct}%)` : ''}
                    </span>
                  ) : (
                    <span>Not downloaded</span>
                  )}
                </div>

                <div className="flex items-center gap-1.5">
                  {isDownloading ? (
                    <button
                      type="button"
                      onClick={() => void handlePause(spec.id)}
                      disabled={transfer?.verifying}
                      className="inline-flex items-center gap-1 rounded border border-amber-500/40 bg-amber-500/15 px-2.5 py-1 text-[11px] font-semibold text-amber-200 hover:bg-amber-500/25 disabled:opacity-40"
                    >
                      <Pause className="h-3 w-3" />
                      Pause
                    </button>
                  ) : status.status === 'installed' ? (
                    <>
                      {!entry.is_active && (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleActivate(entry)}
                          className="inline-flex items-center gap-1 rounded bg-amber-500 px-2.5 py-1 text-[11px] font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                        >
                          <CheckCircle2 className="h-3 w-3" />
                          {spec.kind === 'taesd'
                            ? 'Enable TAESD'
                            : spec.kind === 'bg_remover'
                              ? 'Enable Cutout'
                              : spec.kind === 'qnn_pack'
                                ? 'Use QNN Pack'
                                : 'Use Checkpoint'}
                        </button>
                      )}
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleDelete(entry)}
                        className="inline-flex items-center gap-1 rounded border border-red-500/40 bg-red-500/15 px-2 py-1 text-[11px] text-red-200 hover:bg-red-500/25 disabled:opacity-40"
                      >
                        <Trash2 className="h-3 w-3" />
                        Delete
                      </button>
                    </>
                  ) : (
                    <>
                      <button
                        type="button"
                        disabled={busy || !entry.fits_disk}
                        onClick={() => void handleDownload(entry)}
                        className="inline-flex items-center gap-1 rounded bg-amber-500 px-2.5 py-1 text-[11px] font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                      >
                        {status.status === 'partial' ? (
                          <>
                            <Play className="h-3 w-3" />
                            Resume
                          </>
                        ) : (
                          <>
                            <Download className="h-3 w-3" />
                            Download
                          </>
                        )}
                      </button>
                      {status.status === 'partial' && (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleDelete(entry)}
                          className="inline-flex items-center gap-1 rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-300 hover:border-red-500/40"
                        >
                          <Trash2 className="h-3 w-3" />
                          Discard
                        </button>
                      )}
                    </>
                  )}
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
