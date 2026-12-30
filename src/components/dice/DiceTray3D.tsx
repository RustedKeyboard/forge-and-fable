import { useEffect, useRef, useState } from 'react';
import { Dices, FastForward, Sparkles, X } from 'lucide-react';
import type { Die, RollMode, RollOutcome } from '../../types/ipc';
import { audioEngine } from '../../lib/audioEngine';
import { WebGlDiceRenderer } from './webglDice';

export interface ActiveDiceRoll {
  id: number;
  label: string;
  outcome: RollOutcome;
  source: 'manual' | 'engine' | 'party';
  actorName?: string;
}

interface DiceTray3DProps {
  activeRoll: ActiveDiceRoll | null;
  busy?: boolean;
  onRollQuickDie: (expr: string, mode: RollMode, label?: string) => Promise<void>;
  onClose?: () => void;
}

const POLYHEDRA: Array<{ die: Die; label: string }> = [
  { die: 'd4', label: 'd4' },
  { die: 'd6', label: 'd6' },
  { die: 'd8', label: 'd8' },
  { die: 'd10', label: 'd10' },
  { die: 'd12', label: 'd12' },
  { die: 'd20', label: 'd20' },
  { die: 'd100', label: 'd100' },
];

export function DiceTray3D({
  activeRoll,
  busy = false,
  onRollQuickDie,
  onClose,
}: DiceTray3DProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const rendererRef = useRef<WebGlDiceRenderer | null>(null);
  const [webglReady, setWebglReady] = useState(true);
  const [isRollingAnim, setIsRollingAnim] = useState(false);
  const [mode, setMode] = useState<RollMode>('normal');
  const [customExpr, setCustomExpr] = useState('1d20');

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const renderer = new WebGlDiceRenderer(canvas);
    rendererRef.current = renderer;
    setWebglReady(renderer.isWebGlSupported);
    if (renderer.isWebGlSupported) {
      renderer.renderIdle();
    }
    return () => {
      renderer.dispose();
      rendererRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (!activeRoll) return;
    const renderer = rendererRef.current;
    const prefersReduced =
      typeof window !== 'undefined' &&
      window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

    if (renderer && renderer.isWebGlSupported) {
      setIsRollingAnim(!prefersReduced);
      renderer.rollOutcome(activeRoll.outcome, {
        instant: prefersReduced,
        onBounce: (intensity) => audioEngine.playUiSfx('dice_bounce', intensity),
        onSettled: () => {
          setIsRollingAnim(false);
          if (activeRoll.outcome.is_nat_20) {
            audioEngine.playUiSfx('nat_20');
          } else if (activeRoll.outcome.is_nat_1) {
            audioEngine.playUiSfx('nat_1');
          }
        },
      });
    } else {
      audioEngine.playCue('dice_clatter');
      if (activeRoll.outcome.is_nat_20) audioEngine.playUiSfx('nat_20');
      else if (activeRoll.outcome.is_nat_1) audioEngine.playUiSfx('nat_1');
    }
  }, [activeRoll]);

  const outcome = activeRoll?.outcome ?? null;

  return (
    <div className="rounded-xl border border-amber-500/30 bg-obsidian-950/95 shadow-2xl overflow-hidden">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-obsidian-800 bg-obsidian-900/90 px-3 py-2 text-xs">
        <div className="flex items-center gap-2">
          <Dices className="h-4 w-4 text-amber-400" />
          <span className="font-serif font-semibold text-parchment-100">3D Dice Tray</span>
          <span className="rounded bg-obsidian-800 px-1.5 py-0.5 font-mono text-[10px] text-parchment-300">
            {activeRoll?.source === 'party' ? 'Party Synced RNG' : 'rpg-core RNG'}
          </span>
          {activeRoll && (
            <span className="text-[11px] text-amber-300 truncate max-w-[220px]">
              · {activeRoll.actorName ? `${activeRoll.actorName}: ` : ''}
              {activeRoll.label}
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          {isRollingAnim && (
            <button
              type="button"
              onClick={() => rendererRef.current?.skipToRest()}
              className="inline-flex items-center gap-1 rounded-md border border-obsidian-700 bg-obsidian-850 px-2 py-0.5 text-[11px] text-parchment-300 hover:text-amber-200"
            >
              <FastForward className="h-3 w-3" />
              Skip
            </button>
          )}
          {onClose && (
            <button
              type="button"
              onClick={onClose}
              title="Hide 3D Dice Tray"
              className="rounded-md p-1 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* WebGL Viewport + Authoritative Outcome Readout */}
      <div className="relative h-40 sm:h-44 w-full bg-obsidian-950">
        {webglReady ? (
          <canvas
            ref={canvasRef}
            onClick={() => isRollingAnim && rendererRef.current?.skipToRest()}
            className="h-full w-full block cursor-pointer"
          />
        ) : (
          <div className="flex h-full items-center justify-center bg-gradient-to-br from-emerald-950/60 via-obsidian-950 to-obsidian-900">
            {outcome ? (
              <div className="flex items-center gap-3">
                {outcome.rolls.map((r, i) => (
                  <div
                    key={i}
                    className="flex h-16 w-16 items-center justify-center rounded-xl border-2 border-amber-500/50 bg-obsidian-900 font-serif text-2xl font-bold text-amber-200 shadow-lg"
                  >
                    {r}
                  </div>
                ))}
              </div>
            ) : (
              <div className="text-xs text-parchment-400">Select a die below to roll</div>
            )}
          </div>
        )}

        {/* Outcome Badge Overlay */}
        {outcome && (
          <div className="pointer-events-none absolute bottom-2.5 left-3 right-3 flex items-end justify-between gap-2">
            <div className="rounded-lg border border-white/10 bg-obsidian-950/80 px-2.5 py-1 text-[11px] text-parchment-200 backdrop-blur-md">
              <span className="font-mono text-amber-300">{outcome.expr}</span>
              <span className="mx-1.5 text-parchment-500">|</span>
              <span className="font-mono">
                Kept [{outcome.kept.join(', ')}]
                {outcome.dropped.length > 0 && (
                  <span className="ml-1 text-parchment-500 line-through">
                    [{outcome.dropped.join(', ')}]
                  </span>
                )}
                {outcome.modifier !== 0 && (
                  <span className="ml-1 text-amber-200">
                    {outcome.modifier > 0 ? `+${outcome.modifier}` : outcome.modifier}
                  </span>
                )}
              </span>
            </div>

            <div
              className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1 font-mono text-sm font-bold backdrop-blur-md shadow-lg ${
                outcome.is_nat_20
                  ? 'border-amber-400 bg-amber-500/25 text-amber-100'
                  : outcome.is_nat_1
                    ? 'border-red-500 bg-red-600/30 text-red-100'
                    : 'border-white/15 bg-obsidian-950/85 text-parchment-50'
              }`}
            >
              {outcome.is_nat_20 && <Sparkles className="h-3.5 w-3.5 text-amber-300" />}
              <span>{outcome.total}</span>
              {outcome.is_nat_20 && (
                <span className="text-[10px] uppercase tracking-wider text-amber-200">Nat 20</span>
              )}
              {outcome.is_nat_1 && (
                <span className="text-[10px] uppercase tracking-wider text-red-200">Nat 1</span>
              )}
            </div>
          </div>
        )}
      </div>

      {/* Polyhedra Quick-Roll Deck */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-obsidian-800 bg-obsidian-900/90 px-3 py-2 text-xs">
        <div className="flex flex-wrap items-center gap-1">
          {POLYHEDRA.map(({ die, label }) => (
            <button
              key={die}
              type="button"
              disabled={busy}
              onClick={() => void onRollQuickDie(`1${die}`, mode, `Roll 1${die}`)}
              className="rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-1 font-mono text-[11px] font-semibold text-parchment-200 transition hover:border-amber-500/60 hover:bg-obsidian-850 hover:text-amber-200 disabled:opacity-40"
            >
              {label}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-1.5">
          <input
            type="text"
            value={customExpr}
            onChange={(e) => setCustomExpr(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                void onRollQuickDie(customExpr.trim() || '1d20', mode);
              }
            }}
            placeholder="2d6+3"
            className="w-20 rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-1 font-mono text-[11px] text-parchment-100 focus:border-amber-500 focus:outline-none"
          />
          <select
            value={mode}
            onChange={(e) => setMode(e.target.value as RollMode)}
            className="rounded-md border border-obsidian-700 bg-obsidian-950 px-1.5 py-1 text-[11px] text-parchment-200"
          >
            <option value="normal">Norm</option>
            <option value="advantage">Adv</option>
            <option value="disadvantage">Dis</option>
          </select>
          <button
            type="button"
            disabled={busy}
            onClick={() => void onRollQuickDie(customExpr.trim() || '1d20', mode)}
            className="inline-flex items-center gap-1 rounded-md bg-amber-500 px-2.5 py-1 text-[11px] font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
          >
            <Dices className="h-3 w-3" />
            Roll
          </button>
        </div>
      </div>
    </div>
  );
}
