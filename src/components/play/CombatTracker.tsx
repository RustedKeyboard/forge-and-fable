import {
  Footprints,
  Heart,
  Shield,
  SkipForward,
  Skull,
  Sparkles,
  Swords,
  Zap,
  Flag,
} from 'lucide-react';
import type { CombatState } from '../../types/ipc';
import { ConditionPill } from '../shared/ConditionPill';

interface CombatTrackerProps {
  combat: CombatState;
  busy: boolean;
  readOnly?: boolean;
  onAdvanceTurn: () => void;
  onEndCombat: () => void;
}

export function CombatTracker({
  combat,
  busy,
  readOnly = false,
  onAdvanceTurn,
  onEndCombat,
}: CombatTrackerProps) {
  const active = combat.combatants[combat.turn_index];

  return (
    <section className="rounded-xl border border-crimson-500/40 bg-gradient-to-b from-crimson-600/10 to-obsidian-900/95 p-3.5 shadow-lg">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-obsidian-700/80 pb-2.5">
        <div className="flex items-center gap-2">
          <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-crimson-500/20 text-crimson-500">
            <Swords className="h-4 w-4" />
          </div>
          <div>
            <div className="flex items-center gap-2">
              <h3 className="text-sm font-semibold tracking-wide text-parchment-50">
                Combat Initiative
              </h3>
              <span className="rounded bg-crimson-500/20 px-2 py-0.5 font-mono text-[11px] font-semibold text-red-300">
                Round {combat.round}
              </span>
            </div>
            {active && (
              <p className="text-xs text-parchment-400">
                Active Turn: <span className="font-medium text-amber-300">{active.name}</span>
              </p>
            )}
          </div>
        </div>

        {readOnly ? (
          <span className="rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1 text-[11px] text-parchment-400">
            Host-Authoritative Initiative
          </span>
        ) : (
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={onAdvanceTurn}
              className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/40 bg-amber-500/15 px-3 py-1.5 text-xs font-medium text-amber-200 transition hover:bg-amber-500/25 disabled:opacity-50"
            >
              <SkipForward className="h-3.5 w-3.5" />
              Next Turn
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={onEndCombat}
              className="inline-flex items-center gap-1.5 rounded-lg border border-obsidian-600 bg-obsidian-800 px-3 py-1.5 text-xs font-medium text-parchment-200 transition hover:bg-obsidian-700 disabled:opacity-50"
            >
              <Flag className="h-3.5 w-3.5" />
              End Combat
            </button>
          </div>
        )}
      </div>

      <div className="mt-3 grid grid-cols-1 gap-2 md:grid-cols-2">
        {combat.combatants.map((c, idx) => {
          const isActive = idx === combat.turn_index;
          const hpPct = Math.max(0, Math.min(100, Math.round((c.current_hp / Math.max(1, c.max_hp)) * 100)));
          const hpColor =
            c.is_dead
              ? 'bg-obsidian-600'
              : hpPct <= 25
                ? 'bg-red-500'
                : hpPct <= 55
                  ? 'bg-amber-500'
                  : c.kind === 'enemy'
                    ? 'bg-rose-500'
                    : 'bg-emerald-500';

          return (
            <div
              key={c.id}
              className={`rounded-lg border p-2.5 transition ${
                isActive
                  ? 'border-amber-400/70 bg-amber-500/10 shadow-sm shadow-amber-500/10'
                  : 'border-obsidian-700/80 bg-obsidian-950/60'
              } ${c.is_dead ? 'opacity-55' : ''}`}
            >
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="rounded bg-obsidian-800 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-parchment-300">
                      {c.initiative}
                    </span>
                    <span className="truncate text-sm font-semibold text-parchment-50">
                      {c.name}
                    </span>
                    <span
                      className={`rounded px-1.5 py-0.5 text-[10px] uppercase tracking-wider ${
                        c.kind === 'enemy'
                          ? 'bg-red-500/15 text-red-300'
                          : 'bg-sky-500/15 text-sky-300'
                      }`}
                    >
                      {c.kind}
                    </span>
                    {c.is_dead && <Skull className="h-3.5 w-3.5 text-red-400" />}
                  </div>
                </div>

                <div className="flex items-center gap-2 text-xs shrink-0">
                  <span className="inline-flex items-center gap-1 rounded bg-obsidian-800 px-1.5 py-0.5 font-mono text-parchment-200">
                    <Shield className="h-3 w-3 text-sky-400" />
                    {c.ac}
                  </span>
                  <span className="inline-flex items-center gap-1 font-mono text-parchment-100">
                    <Heart className="h-3 w-3 text-rose-400" />
                    {c.current_hp}/{c.max_hp}
                    {c.temp_hp > 0 && (
                      <span className="text-sky-300">(+{c.temp_hp})</span>
                    )}
                  </span>
                </div>
              </div>

              <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-obsidian-800">
                <div
                  className={`h-full transition-all ${hpColor}`}
                  style={{ width: `${hpPct}%` }}
                />
              </div>

              {/* Action Economy Row */}
              <div className="mt-2 flex flex-wrap items-center gap-1.5 text-[11px]">
                <span
                  className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 ${
                    c.economy.action_available
                      ? 'border-emerald-500/35 bg-emerald-500/10 text-emerald-300'
                      : 'border-obsidian-700 bg-obsidian-900 text-parchment-400 line-through'
                  }`}
                >
                  <Swords className="h-2.5 w-2.5" />
                  Act
                </span>
                <span
                  className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 ${
                    c.economy.bonus_action_available
                      ? 'border-amber-500/35 bg-amber-500/10 text-amber-300'
                      : 'border-obsidian-700 bg-obsidian-900 text-parchment-400 line-through'
                  }`}
                >
                  <Zap className="h-2.5 w-2.5" />
                  Bonus
                </span>
                <span
                  className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 ${
                    c.economy.reaction_available
                      ? 'border-sky-500/35 bg-sky-500/10 text-sky-300'
                      : 'border-obsidian-700 bg-obsidian-900 text-parchment-400 line-through'
                  }`}
                >
                  <Sparkles className="h-2.5 w-2.5" />
                  React
                </span>
                <span className="inline-flex items-center gap-1 rounded border border-obsidian-700 bg-obsidian-900 px-1.5 py-0.5 font-mono text-parchment-300">
                  <Footprints className="h-2.5 w-2.5 text-parchment-400" />
                  {c.economy.movement_remaining_ft}/{c.speed_ft}ft
                </span>

                {c.kind !== 'enemy' && c.current_hp === 0 && !c.is_dead && (
                  <span className="rounded border border-red-500/40 bg-red-500/15 px-1.5 py-0.5 font-mono text-[10px] text-red-200">
                    Saves: ✓{c.death_saves.successes} ✗{c.death_saves.failures}
                  </span>
                )}
              </div>

              {c.conditions.length > 0 && (
                <div className="mt-2 flex flex-wrap gap-1">
                  {c.conditions.map((cond) => (
                    <ConditionPill key={cond} condition={cond} compact />
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
