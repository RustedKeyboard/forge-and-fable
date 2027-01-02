import { useEffect, useState } from 'react';
import {
  CloudRain,
  Database,
  Eye,
  EyeOff,
  Image as ImageIcon,
  Loader2,
  Maximize2,
  Minimize2,
  RefreshCw,
  Sparkles,
  Sun,
  X,
} from 'lucide-react';
import type { Lighting, Mood, SceneArtResponse, SceneDescriptor } from '../../types/ipc';
import { formatSnakeLabel } from '../../lib/srd';
import { BiomePlate } from './biomePlates';
import { WeatherCanvas } from './WeatherCanvas';

interface SceneBackdropProps {
  scene: SceneDescriptor;
  dmPersonaName?: string;
  turnIndex?: number;
  graphicsModular?: boolean;
  previewMode?: boolean;
  className?: string;
  aiArtEnabled?: boolean;
  aiArt?: SceneArtResponse | null;
  onDeviceArtUrl?: string | null;
  aiArtLoading?: boolean;
  aiArtError?: string | null;
  onGenerateAiArt?: (forceRegenerate?: boolean) => void;
  onCancelAiArt?: () => void;
}

const LIGHTING_OVERLAY: Record<
  Lighting,
  { background: string; animClass?: string; filter?: string }
> = {
  daylight: {
    background:
      'linear-gradient(125deg, rgba(254,249,195,0.22) 0%, rgba(254,249,195,0.04) 48%, rgba(15,23,42,0.18) 100%)',
  },
  torchlight_flicker: {
    background:
      'radial-gradient(circle at 30% 62%, rgba(245,158,11,0.34) 0%, rgba(217,119,6,0.12) 45%, rgba(12,11,14,0.45) 100%)',
    animClass: 'ff-anim-torch',
  },
  moonlight: {
    background:
      'radial-gradient(circle at 76% 22%, rgba(147,197,253,0.28) 0%, rgba(59,130,246,0.1) 46%, rgba(9,13,28,0.48) 100%)',
  },
  arcane_glow: {
    background:
      'radial-gradient(circle at 50% 48%, rgba(168,85,247,0.32) 0%, rgba(56,189,248,0.14) 50%, rgba(12,10,24,0.5) 100%)',
    animClass: 'ff-anim-arcane',
  },
  pitch_dark: {
    background:
      'radial-gradient(circle at 50% 54%, rgba(245,158,11,0.08) 0%, rgba(6,6,10,0.72) 52%, rgba(4,4,8,0.92) 100%)',
  },
};

const MOOD_GRADING: Record<
  Mood,
  { filter: string; vignette: string; pillClass: string; animClass?: string }
> = {
  calm: {
    filter: 'saturate(1.02) contrast(1.02)',
    vignette:
      'radial-gradient(ellipse at center, transparent 52%, rgba(12,11,14,0.55) 100%)',
    pillClass: 'border-emerald-400/35 bg-emerald-950/60 text-emerald-200',
  },
  mysterious: {
    filter: 'saturate(0.95) contrast(1.08) hue-rotate(-6deg)',
    vignette:
      'radial-gradient(ellipse at center, transparent 42%, rgba(30,27,75,0.68) 100%)',
    pillClass: 'border-indigo-400/40 bg-indigo-950/65 text-indigo-200',
  },
  tense: {
    filter: 'saturate(0.82) contrast(1.14)',
    vignette:
      'radial-gradient(ellipse at center, transparent 40%, rgba(24,24,27,0.78) 100%)',
    pillClass: 'border-amber-400/40 bg-amber-950/60 text-amber-200',
  },
  combat: {
    filter: 'saturate(1.18) contrast(1.15)',
    vignette:
      'radial-gradient(ellipse at center, transparent 38%, rgba(127,29,29,0.68) 100%)',
    pillClass: 'border-red-500/55 bg-red-950/75 text-red-200',
    animClass: 'ff-anim-combat',
  },
  triumphant: {
    filter: 'saturate(1.16) brightness(1.06)',
    vignette:
      'radial-gradient(ellipse at center, rgba(251,191,36,0.12) 0%, rgba(12,11,14,0.48) 100%)',
    pillClass: 'border-amber-400/50 bg-amber-500/20 text-amber-100',
  },
  grim: {
    filter: 'saturate(0.55) contrast(1.18) brightness(0.88)',
    vignette:
      'radial-gradient(ellipse at center, transparent 36%, rgba(9,9,11,0.86) 100%)',
    pillClass: 'border-slate-500/50 bg-slate-900/75 text-slate-200',
  },
};

export function moodAmbientGradient(mood: Mood): string {
  switch (mood) {
    case 'combat':
      return 'radial-gradient(circle at 50% 0%, rgba(185,28,28,0.14), transparent 58%)';
    case 'mysterious':
      return 'radial-gradient(circle at 50% 0%, rgba(99,102,241,0.12), transparent 58%)';
    case 'triumphant':
      return 'radial-gradient(circle at 50% 0%, rgba(245,158,11,0.12), transparent 58%)';
    case 'tense':
      return 'radial-gradient(circle at 50% 0%, rgba(217,119,6,0.09), transparent 55%)';
    case 'grim':
      return 'radial-gradient(circle at 50% 0%, rgba(71,85,105,0.12), transparent 55%)';
    default:
      return 'radial-gradient(circle at 50% 0%, rgba(245,158,11,0.06), transparent 52%)';
  }
}

/**
 * 3-Layer Offline Modular Scene Backdrop:
 *   Layer 1 — Reusable multi-plane SVG Biome Plate (`BiomePlate`)
 *   Layer 2 — CSS Lighting & Mood Color-Grading + Vignette shaders
 *   Layer 3 — HTML5 Canvas 2D Weather Particles (`WeatherCanvas`)
 */
export function SceneBackdrop({
  scene,
  dmPersonaName,
  turnIndex,
  graphicsModular = true,
  previewMode = false,
  className = '',
  aiArtEnabled = false,
  aiArt = null,
  onDeviceArtUrl = null,
  aiArtLoading = false,
  aiArtError = null,
  onGenerateAiArt,
  onCancelAiArt,
}: SceneBackdropProps) {
  const [expanded, setExpanded] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const [preferAiLayer, setPreferAiLayer] = useState(true);

  const activeArtSrc = onDeviceArtUrl ?? aiArt?.data_url ?? null;
  const [displayedSrc, setDisplayedSrc] = useState<string | null>(activeArtSrc);
  const [incomingSrc, setIncomingSrc] = useState<string | null>(null);
  const [incomingReady, setIncomingReady] = useState(false);

  useEffect(() => {
    if (!activeArtSrc) {
      setDisplayedSrc(null);
      setIncomingSrc(null);
      setIncomingReady(false);
      return;
    }
    if (activeArtSrc === displayedSrc) return;
    if (!displayedSrc) {
      setDisplayedSrc(activeArtSrc);
      setIncomingSrc(null);
      setIncomingReady(false);
      return;
    }
    setIncomingSrc(activeArtSrc);
    setIncomingReady(false);
  }, [activeArtSrc, displayedSrc]);

  const lightingSpec = LIGHTING_OVERLAY[scene.lighting] ?? LIGHTING_OVERLAY.daylight;
  const moodSpec = MOOD_GRADING[scene.mood] ?? MOOD_GRADING.calm;
  const showAiImage = Boolean(activeArtSrc && preferAiLayer);
  const showFullVisuals = graphicsModular || showAiImage || aiArtEnabled;

  // Compact strip fallback when modular visuals & AI art are both disabled or collapsed
  if (!showFullVisuals || collapsed) {
    return (
      <div
        className={`flex flex-wrap items-center justify-between gap-2 border-b border-obsidian-800 bg-obsidian-900/85 px-4 py-2 text-xs ${className}`}
      >
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="rounded-md border border-amber-500/35 bg-obsidian-850 px-2 py-0.5 font-medium text-amber-300">
            {formatSnakeLabel(scene.biome)}
          </span>
          <span className="rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-0.5 text-parchment-300">
            {formatSnakeLabel(scene.time_of_day)}
          </span>
          <span className="rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-0.5 text-parchment-300">
            {formatSnakeLabel(scene.weather)}
          </span>
          <span className="rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-0.5 text-parchment-300">
            {formatSnakeLabel(scene.lighting)}
          </span>
          <span className={`rounded-md border px-2 py-0.5 ${moodSpec.pillClass}`}>
            {formatSnakeLabel(scene.mood)}
          </span>
        </div>

        <div className="flex items-center gap-2 text-[11px] text-parchment-400">
          {dmPersonaName && <span>DM: {dmPersonaName}</span>}
          {turnIndex !== undefined && (
            <>
              <span>·</span>
              <span className="font-mono">Turn {turnIndex}</span>
            </>
          )}
          {showFullVisuals && !previewMode && (
            <button
              type="button"
              onClick={() => setCollapsed(false)}
              title="Show Scene Backdrop"
              className="inline-flex items-center gap-1 rounded border border-obsidian-700 bg-obsidian-850 px-2 py-0.5 text-parchment-200 hover:border-amber-500/40"
            >
              <Eye className="h-3 w-3" />
              Scene
            </button>
          )}
        </div>
      </div>
    );
  }

  const heightClass = previewMode
    ? 'h-36 sm:h-40 rounded-xl border border-obsidian-700/90'
    : expanded
      ? 'h-56 sm:h-64 border-b border-obsidian-800'
      : 'h-32 sm:h-36 border-b border-obsidian-800';

  return (
    <section
      aria-label={`Scene: ${formatSnakeLabel(scene.biome)}, ${formatSnakeLabel(scene.time_of_day)}, ${formatSnakeLabel(scene.weather)}`}
      className={`relative w-full shrink-0 overflow-hidden bg-obsidian-950 transition-[height] duration-300 ${heightClass} ${className}`}
    >
      {/* LAYER 1: Reusable Multi-Plane Biome Plate (always renders instantly, never blank!) */}
      <div
        className="absolute inset-0 transition-all duration-700"
        style={{ filter: moodSpec.filter }}
      >
        <BiomePlate
          biome={scene.biome}
          timeOfDay={scene.time_of_day}
          lighting={scene.lighting}
        />
      </div>

      {/* LAYER 1B (Optional Hybrid / On-Device QNN AI Art): Dual-buffer cross-fade over modular plate */}
      {showAiImage && (
        <>
          {displayedSrc && (
            <img
              src={displayedSrc}
              alt={`AI Scene Illustration: ${formatSnakeLabel(scene.biome)}`}
              className="absolute inset-0 h-full w-full object-cover transition-opacity duration-700"
              style={{ filter: moodSpec.filter }}
            />
          )}
          {incomingSrc && (
            <img
              src={incomingSrc}
              alt={`AI Scene Illustration: ${formatSnakeLabel(scene.biome)}`}
              onLoad={() => {
                setIncomingReady(true);
                window.setTimeout(() => {
                  setDisplayedSrc(incomingSrc);
                  setIncomingSrc(null);
                  setIncomingReady(false);
                }, 720);
              }}
              className={`absolute inset-0 h-full w-full object-cover transition-opacity duration-700 ${
                incomingReady ? 'opacity-100' : 'opacity-0'
              }`}
              style={{ filter: moodSpec.filter }}
            />
          )}
        </>
      )}

      {/* LAYER 2A: CSS Lighting Shader Overlay */}
      <div
        aria-hidden="true"
        className={`pointer-events-none absolute inset-0 transition-opacity duration-700 ${lightingSpec.animClass ?? ''}`}
        style={{ background: lightingSpec.background }}
      />

      {/* LAYER 2B: Mood Vignette & Bottom Contrast Scrim */}
      <div
        aria-hidden="true"
        className={`pointer-events-none absolute inset-0 transition-all duration-700 ${moodSpec.animClass ?? ''}`}
        style={{ background: moodSpec.vignette }}
      />
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 bottom-0 h-20 bg-gradient-to-t from-obsidian-950/90 via-obsidian-950/40 to-transparent"
      />

      {/* LAYER 3: HTML5 Canvas 2D Weather Particle Engine */}
      <WeatherCanvas weather={scene.weather} />

      {/* Foreground HUD Overlay */}
      <div className="relative z-10 flex h-full flex-col justify-between p-3 sm:px-4">
        {/* Top Row: Location Title & Controls */}
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-center gap-2 rounded-lg border border-white/10 bg-obsidian-950/60 px-2.5 py-1 backdrop-blur-md">
            <Sparkles className="h-3.5 w-3.5 text-amber-400 shrink-0" />
            <span className="font-serif text-sm font-semibold tracking-wide text-parchment-50">
              {formatSnakeLabel(scene.biome)}
            </span>
            <span className="text-[11px] text-parchment-300">
              · {formatSnakeLabel(scene.time_of_day)}
            </span>
          </div>

          <div className="flex items-center gap-1.5">
            {dmPersonaName && (
              <div className="hidden items-center gap-1.5 rounded-lg border border-white/10 bg-obsidian-950/60 px-2.5 py-1 text-[11px] text-parchment-200 backdrop-blur-md sm:flex">
                <span>DM: {dmPersonaName}</span>
                {turnIndex !== undefined && (
                  <>
                    <span className="text-parchment-400">·</span>
                    <span className="font-mono text-amber-300">Turn {turnIndex}</span>
                  </>
                )}
              </div>
            )}

            {!previewMode && aiArtEnabled && onGenerateAiArt && (
              <div className="flex items-center gap-1">
                {(aiArt || onDeviceArtUrl) && (
                  <button
                    type="button"
                    onClick={() => setPreferAiLayer((v) => !v)}
                    title={preferAiLayer ? 'Switch to Offline Modular Plate' : 'Show Cached AI Art'}
                    className="inline-flex items-center gap-1 rounded-lg border border-white/10 bg-obsidian-950/70 px-2 py-1 text-[11px] text-parchment-200 backdrop-blur-md transition hover:border-amber-400/50 hover:text-amber-200"
                  >
                    <ImageIcon className="h-3 w-3 text-amber-300" />
                    <span className="hidden md:inline">
                      {preferAiLayer ? 'AI Art' : 'Modular'}
                    </span>
                  </button>
                )}

                {aiArtLoading ? (
                  <button
                    type="button"
                    onClick={onCancelAiArt}
                    title="Cancel async scene art generation"
                    className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-obsidian-950/75 px-2 py-1 text-[11px] text-amber-200 backdrop-blur-md hover:border-red-400/60 hover:text-red-200"
                  >
                    <Loader2 className="h-3 w-3 animate-spin" />
                    <span className="hidden sm:inline">Painting...</span>
                    <X className="h-3 w-3" />
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => {
                      setPreferAiLayer(true);
                      onGenerateAiArt(Boolean(aiArt));
                    }}
                    title={
                      aiArt
                        ? 'Regenerate AI Scene Illustration (bypasses cache)'
                        : 'Paint AI Scene Illustration asynchronously (uses SQLite PNG cache)'
                    }
                    className="inline-flex items-center gap-1 rounded-lg border border-amber-500/35 bg-obsidian-950/70 px-2 py-1 text-[11px] text-amber-200 backdrop-blur-md transition hover:bg-amber-500/20"
                  >
                    {aiArt ? (
                      <RefreshCw className="h-3 w-3" />
                    ) : (
                      <ImageIcon className="h-3 w-3" />
                    )}
                    <span className="hidden sm:inline">{aiArt ? 'Repaint' : 'Paint Scene'}</span>
                  </button>
                )}
              </div>
            )}

            {!previewMode && (
              <>
                <button
                  type="button"
                  onClick={() => setExpanded((v) => !v)}
                  title={expanded ? 'Compact Scene View' : 'Expand Scene View'}
                  className="rounded-lg border border-white/10 bg-obsidian-950/60 p-1.5 text-parchment-200 backdrop-blur-md transition hover:border-amber-400/50 hover:text-amber-200"
                >
                  {expanded ? (
                    <Minimize2 className="h-3.5 w-3.5" />
                  ) : (
                    <Maximize2 className="h-3.5 w-3.5" />
                  )}
                </button>
                <button
                  type="button"
                  onClick={() => setCollapsed(true)}
                  title="Collapse to minimal strip"
                  className="rounded-lg border border-white/10 bg-obsidian-950/60 p-1.5 text-parchment-200 backdrop-blur-md transition hover:border-amber-400/50 hover:text-amber-200"
                >
                  <EyeOff className="h-3.5 w-3.5" />
                </button>
              </>
            )}
          </div>
        </div>

        {/* Bottom Row: Atmospheric Badges */}
        <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="inline-flex items-center gap-1 rounded-md border border-white/10 bg-obsidian-950/65 px-2 py-0.5 text-parchment-200 backdrop-blur-md">
              <CloudRain className="h-3 w-3 text-sky-300" />
              {formatSnakeLabel(scene.weather)}
            </span>
            <span className="inline-flex items-center gap-1 rounded-md border border-white/10 bg-obsidian-950/65 px-2 py-0.5 text-parchment-200 backdrop-blur-md">
              <Sun className="h-3 w-3 text-amber-300" />
              {formatSnakeLabel(scene.lighting)}
            </span>
            <span
              className={`rounded-md border px-2 py-0.5 font-medium backdrop-blur-md ${moodSpec.pillClass}`}
            >
              Mood: {formatSnakeLabel(scene.mood)}
            </span>
            {showAiImage && onDeviceArtUrl && (
              <span className="inline-flex items-center gap-1 rounded-md border border-emerald-400/35 bg-obsidian-950/70 px-2 py-0.5 text-emerald-200 backdrop-blur-md">
                <Sparkles className="h-2.5 w-2.5" />
                QNN HTP NPU
              </span>
            )}
            {showAiImage && !onDeviceArtUrl && aiArt && (
              <span
                title={`Prompt hash: ${aiArt.prompt_hash.slice(0, 12)}`}
                className="inline-flex items-center gap-1 rounded-md border border-emerald-400/35 bg-obsidian-950/70 px-2 py-0.5 text-emerald-200 backdrop-blur-md"
              >
                <Database className="h-2.5 w-2.5" />
                {aiArt.from_cache ? 'SQLite Cache' : 'AI Painted'}
              </span>
            )}
            {aiArtError && (
              <span
                title={aiArtError}
                className="max-w-[220px] truncate rounded-md border border-red-500/40 bg-red-950/75 px-2 py-0.5 text-red-200 backdrop-blur-md"
              >
                Art: {aiArtError}
              </span>
            )}
          </div>

          {turnIndex !== undefined && (
            <span className="rounded-md border border-white/10 bg-obsidian-950/65 px-2 py-0.5 font-mono text-amber-300 backdrop-blur-md sm:hidden">
              Turn {turnIndex}
            </span>
          )}
        </div>
      </div>
    </section>
  );
}
