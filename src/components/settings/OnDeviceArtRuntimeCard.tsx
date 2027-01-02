import { useCallback, useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Lock,
  RefreshCw,
  Scissors,
  Sparkles,
} from 'lucide-react';
import type { ArtBackendStatus } from '../../types/ipc';
import { api } from '../../lib/tauri';

interface OnDeviceArtRuntimeCardProps {
  autoSceneEnabled: boolean;
  onToggleAutoScene: (enabled: boolean) => void;
  onStatusLoaded?: (status: ArtBackendStatus) => void;
}

/**
 * Displays live two-tier on-device art backend readiness (`QNN HTP NPU` vs
 * `stable-diffusion.cpp` fallback vs Not Ready), `ormbg.tflite` cutout status,
 * and the "Auto-generate scene backdrops between turns" toggle (strictly locked
 * off whenever `active_backend !== 'qnn_htp'`).
 */
export function OnDeviceArtRuntimeCard({
  autoSceneEnabled,
  onToggleAutoScene,
  onStatusLoaded,
}: OnDeviceArtRuntimeCardProps) {
  const [status, setStatus] = useState<ArtBackendStatus | null>(null);
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.probeArtBackends();
      setStatus(res);
      onStatusLoaded?.(res);
    } catch {
      setStatus(null);
    } finally {
      setLoading(false);
    }
  }, [onStatusLoaded]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const isQnn = status?.active_backend === 'qnn_htp';
  const isFallback = status?.active_backend === 'sd_cpp_fallback';
  const autoAllowed = Boolean(status?.auto_scene_allowed && isQnn);

  const tierLabel = isQnn
    ? 'QNN HTP NPU'
    : isFallback
      ? 'stable-diffusion.cpp Fallback'
      : 'Not Ready';

  const tierBadgeClass = isQnn
    ? 'bg-emerald-500/20 text-emerald-300 border-emerald-500/40'
    : isFallback
      ? 'bg-amber-500/20 text-amber-200 border-amber-500/40'
      : 'bg-obsidian-800 text-parchment-400 border-obsidian-700';

  return (
    <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/75 p-3 space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-xs font-semibold text-parchment-100">
          <Sparkles className="h-3.5 w-3.5 text-amber-400" />
          On-Device Art Runtime
        </div>
        <div className="flex items-center gap-1.5">
          <span
            className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${tierBadgeClass}`}
          >
            {isQnn ? (
              <CheckCircle2 className="h-3 w-3" />
            ) : (
              <AlertTriangle className="h-3 w-3" />
            )}
            {loading && !status ? 'Probing...' : tierLabel}
          </span>
          <button
            type="button"
            onClick={() => void refresh()}
            title="Re-probe QNN HTP, stable-diffusion.cpp, and ormbg.tflite"
            className="inline-flex items-center gap-1 rounded border border-obsidian-700 bg-obsidian-900 px-2 py-0.5 text-[10px] text-parchment-300 hover:border-amber-500/40"
          >
            <RefreshCw className={`h-2.5 w-2.5 ${loading ? 'animate-spin' : ''}`} />
            Probe
          </button>
        </div>
      </div>

      {status && (
        <>
          <div className="grid grid-cols-1 gap-1.5 text-[11px] sm:grid-cols-3">
            <div className="flex items-center gap-1.5 rounded-lg border border-obsidian-800 bg-obsidian-900/70 px-2 py-1.5">
              <Cpu className="h-3.5 w-3.5 shrink-0 text-amber-400" />
              <div className="min-w-0">
                <div className="text-[9px] uppercase tracking-wider text-parchment-400">SoC</div>
                <div className="truncate font-mono text-[10px] text-parchment-100">
                  {status.detected_soc}
                  {status.is_flagship_soc ? ' ★' : ''}
                </div>
              </div>
            </div>
            <div className="flex items-center gap-1.5 rounded-lg border border-obsidian-800 bg-obsidian-900/70 px-2 py-1.5">
              <Sparkles
                className={`h-3.5 w-3.5 shrink-0 ${
                  status.installed_qnn_packs.length > 0 ? 'text-emerald-400' : 'text-parchment-500'
                }`}
              />
              <div className="min-w-0">
                <div className="text-[9px] uppercase tracking-wider text-parchment-400">
                  QNN Packs
                </div>
                <div className="font-mono text-[10px] text-parchment-100">
                  {status.installed_qnn_packs.length} installed
                </div>
              </div>
            </div>
            <div className="flex items-center gap-1.5 rounded-lg border border-obsidian-800 bg-obsidian-900/70 px-2 py-1.5">
              <Scissors
                className={`h-3.5 w-3.5 shrink-0 ${
                  status.bg_remover_ready ? 'text-emerald-400' : 'text-parchment-500'
                }`}
              />
              <div className="min-w-0">
                <div className="text-[9px] uppercase tracking-wider text-parchment-400">
                  ormbg.tflite Cutout
                </div>
                <div className="font-mono text-[10px] text-parchment-100">
                  {status.bg_remover_ready ? 'Ready (LiteRT GPU)' : 'Not Downloaded'}
                </div>
              </div>
            </div>
          </div>

          {status.notes && (
            <p className="text-[11px] leading-snug text-parchment-300">{status.notes}</p>
          )}
        </>
      )}

      <label
        className={`flex items-start gap-2 rounded-lg border p-2 text-[11px] ${
          autoAllowed
            ? 'border-obsidian-700 bg-obsidian-900/60 text-parchment-100 cursor-pointer'
            : 'border-obsidian-800 bg-obsidian-950/60 text-parchment-400 cursor-not-allowed'
        }`}
      >
        <input
          type="checkbox"
          disabled={!autoAllowed}
          checked={autoAllowed ? autoSceneEnabled : false}
          onChange={(e) => {
            if (autoAllowed) onToggleAutoScene(e.target.checked);
          }}
          className="mt-0.5 accent-amber-500"
        />
        <span className="flex-1">
          <span className="flex items-center gap-1 font-medium">
            {!autoAllowed && <Lock className="h-3 w-3 text-amber-400/80" />}
            Auto-generate scene backdrops between turns
          </span>
          <span className="block text-[10px] text-parchment-400 mt-0.5">
            {autoAllowed
              ? 'Runs asynchronously on HTP0 (~1.5–4s) and cancels cleanly if you submit the next turn early.'
              : 'Locked off on non-NPU / fallback tier. Manual NPC portrait generation remains available.'}
          </span>
        </span>
      </label>
    </div>
  );
}
