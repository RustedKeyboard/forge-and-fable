import { useEffect, useState } from 'react';
import {
  CheckCircle2,
  Loader2,
  Save,
  Scissors,
  Sparkles,
  UserRound,
  X,
} from 'lucide-react';
import type { ArtBackendStatus, ArtResult } from '../../types/ipc';
import { formatError } from '../../lib/srd';
import { api } from '../../lib/tauri';
import { NpcTokenPortrait, type TokenFrameShape } from '../visuals/NpcTokenPortrait';

export interface NpcPortraitSavePayload {
  name: string;
  description: string;
  persistedPath: string;
  frameShape: TokenFrameShape;
  backendUsed: string;
  cutoutApplied: boolean;
}

interface NpcCreatorModalProps {
  initialName?: string;
  initialDescription?: string;
  initialRole?: string;
  initialFrame?: TokenFrameShape;
  targetId: string;
  onSave: (payload: NpcPortraitSavePayload) => Promise<void>;
  onClose: () => void;
}

/**
 * Generates an on-device centered-bust NPC portrait with LiteRT `ormbg.tflite` transparent
 * RGBA cutout and deterministic circular/hex token framing. Cancels any in-flight art job
 * immediately on Cancel/Close to free HTP0 back to the DM LLM.
 */
export function NpcCreatorModal({
  initialName = '',
  initialDescription = '',
  initialRole = '',
  initialFrame = 'circle',
  targetId,
  onSave,
  onClose,
}: NpcCreatorModalProps) {
  const [name, setName] = useState(initialName);
  const [role, setRole] = useState(initialRole);
  const [description, setDescription] = useState(initialDescription);
  const [frameShape, setFrameShape] = useState<TokenFrameShape>(initialFrame);
  const [removeBg, setRemoveBg] = useState(true);

  const [backendStatus, setBackendStatus] = useState<ArtBackendStatus | null>(null);
  const [generating, setGenerating] = useState(false);
  const [saving, setSaving] = useState(false);
  const [result, setResult] = useState<ArtResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void api
      .probeArtBackends()
      .then(setBackendStatus)
      .catch(() => {});
    return () => {
      void api.cancelArtJob();
    };
  }, []);

  function buildBustPrompt(): string {
    const parts = [
      'fantasy rpg bust portrait, centered, plain dark background',
      description.trim() || name.trim() || 'weathered adventurer',
      role.trim(),
      'detailed digital painting, crisp silhouette, dramatic rim lighting, no text',
    ].filter(Boolean);
    return parts.join(', ');
  }

  async function handleGenerate() {
    setError(null);
    setGenerating(true);
    try {
      const res = await api.generateArt({
        kind: 'npc_portrait',
        prompt: buildBustPrompt(),
        negative_prompt: 'text, watermark, full body, busy background, multiple characters, blurry, lowres',
        width: 512,
        height: 512,
        steps: 4,
        remove_background: removeBg,
      });
      setResult(res);
    } catch (err) {
      const msg = formatError(err);
      if (!msg.toLowerCase().includes('cancelled')) {
        setError(msg);
      }
    } finally {
      setGenerating(false);
    }
  }

  function handleCancel() {
    void api.cancelArtJob();
    setGenerating(false);
  }

  async function handleSave() {
    if (!result) return;
    setError(null);
    setSaving(true);
    try {
      const persistedPath = await api.persistNpcPortrait(result.file_path, targetId);
      await onSave({
        name: name.trim() || 'Unnamed NPC',
        description: description.trim(),
        persistedPath,
        frameShape,
        backendUsed: result.backend_used,
        cutoutApplied: result.cutout_applied,
      });
      onClose();
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSaving(false);
    }
  }

  function handleClose() {
    if (generating) {
      void api.cancelArtJob();
    }
    onClose();
  }

  const runtimeReady = Boolean(backendStatus?.active_backend);

  return (
    <div className="sm-safe-modal-overlay fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-0 backdrop-blur-sm">
      <div className="flex h-[100dvh] w-full flex-col overflow-hidden border-obsidian-700 bg-obsidian-900 shadow-2xl sm:h-auto sm:max-h-[min(90dvh,100%)] sm:max-w-xl sm:rounded-2xl sm:border">
        <div className="safe-top-lg safe-x sm-modal-header-pad flex items-center justify-between border-b border-obsidian-700 py-3">
          <div className="flex items-center gap-2 min-w-0">
            <UserRound className="h-5 w-5 shrink-0 text-amber-400" />
            <h2 className="truncate font-serif text-base font-bold text-parchment-50 sm:text-lg">
              NPC Portrait Creator
            </h2>
          </div>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Close NPC portrait creator"
            className="touch-target flex items-center justify-center rounded-lg p-1.5 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="safe-bottom-lg safe-x sm-modal-body-pad flex-1 overflow-y-auto p-4 space-y-4 text-xs">
          {/* Live Token Preview */}
          <div className="flex flex-col items-center gap-3 rounded-xl border border-obsidian-800 bg-obsidian-950/75 p-4">
            <NpcTokenPortrait
              src={result?.file_path ?? null}
              name={name || 'NPC'}
              shape={frameShape}
              size={148}
            />
            <div className="flex items-center gap-2">
              {(['circle', 'hex'] as const).map((shape) => (
                <button
                  key={shape}
                  type="button"
                  onClick={() => setFrameShape(shape)}
                  className={`rounded-lg border px-3 py-1 text-[11px] font-medium capitalize transition ${
                    frameShape === shape
                      ? 'border-amber-500/60 bg-amber-500/20 text-amber-200'
                      : 'border-obsidian-700 bg-obsidian-900 text-parchment-400 hover:text-parchment-100'
                  }`}
                >
                  {shape === 'circle' ? 'Circle Token' : 'Hex Token'}
                </button>
              ))}
            </div>
            {result && (
              <div className="flex flex-wrap items-center justify-center gap-2 text-[10px] text-parchment-300">
                <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 text-emerald-300">
                  <CheckCircle2 className="h-3 w-3" />
                  {result.backend_used === 'qnn_htp' ? 'QNN HTP NPU' : 'SD.cpp Fallback'}
                </span>
                <span className="font-mono">{(result.duration_ms / 1000).toFixed(1)}s</span>
                <span className="inline-flex items-center gap-1 rounded-full bg-obsidian-800 px-2 py-0.5">
                  <Scissors className="h-3 w-3 text-amber-300" />
                  {result.cutout_applied ? 'RGBA Cutout' : 'Opaque Render'}
                </span>
              </div>
            )}
          </div>

          {/* Prompt Fields */}
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="text-parchment-400">Name</label>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="e.g., Captain Vale"
                className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
              />
            </div>
            <div>
              <label className="text-parchment-400">Species / Role</label>
              <input
                type="text"
                value={role}
                onChange={(e) => setRole(e.target.value)}
                placeholder="e.g., Dwarf city guard"
                className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
              />
            </div>
          </div>

          <div>
            <label className="text-parchment-400">Appearance &amp; Gear</label>
            <textarea
              rows={3}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="Braided grey beard, scarred cheek, brass pauldrons, stern amber eyes..."
              className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
            />
          </div>

          <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
            <input
              type="checkbox"
              checked={removeBg}
              onChange={(e) => setRemoveBg(e.target.checked)}
              className="accent-amber-500"
            />
            <Scissors className="h-3.5 w-3.5 text-amber-400" />
            Remove background via LiteRT `ormbg.tflite` (transparent RGBA cutout)
          </label>

          {backendStatus && !runtimeReady && (
            <div className="rounded-lg border border-amber-500/40 bg-amber-500/10 p-2.5 text-[11px] text-amber-200">
              No on-device art runtime detected yet. Install a QNN SD 1.5 pack (flagship Snapdragon)
              or bundle `libforge_sd` + SD-Turbo in Settings → Audio &amp; Art.
            </div>
          )}

          {error && (
            <div className="rounded-lg border border-red-500/40 bg-red-950/60 p-2.5 text-[11px] text-red-200">
              {error}
            </div>
          )}

          {/* Action Buttons */}
          <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
            {generating ? (
              <button
                type="button"
                onClick={handleCancel}
                className="inline-flex items-center gap-1.5 rounded-xl border border-red-500/40 bg-red-500/15 px-4 py-2 font-semibold text-red-200 hover:bg-red-500/25"
              >
                <Loader2 className="h-4 w-4 animate-spin" />
                Cancel Generation
              </button>
            ) : (
              <button
                type="button"
                disabled={!runtimeReady || saving}
                onClick={() => void handleGenerate()}
                className="inline-flex items-center gap-1.5 rounded-xl border border-amber-500/50 bg-amber-500/15 px-4 py-2 font-semibold text-amber-200 hover:bg-amber-500/25 disabled:opacity-40"
              >
                <Sparkles className="h-4 w-4" />
                {result ? 'Regenerate Bust' : 'Generate Portrait'}
              </button>
            )}

            <button
              type="button"
              disabled={!result || generating || saving}
              onClick={() => void handleSave()}
              className="inline-flex items-center gap-1.5 rounded-xl bg-amber-500 px-4 py-2 font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
            >
              {saving ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Save className="h-4 w-4" />
              )}
              Save Token Portrait
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
