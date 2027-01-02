import { useState } from 'react';
import { ArrowUpCircle, CheckCircle2, Dices, Sparkles, X } from 'lucide-react';
import type {
  Ability,
  AbilityImprovement,
  CharacterSheet,
  HpGainMode,
  LevelUpReport,
  LevelUpSpec,
  Subclass,
} from '../../types/ipc';
import {
  ABILITIES,
  ABILITY_LABEL,
  abilityModifier,
  formatMod,
  formatSnakeLabel,
  getClassInfo,
  nextLevelXp,
} from '../../lib/srd';

interface LevelUpModalProps {
  character: CharacterSheet;
  onConfirm: (spec: LevelUpSpec) => Promise<LevelUpReport>;
  onClose: () => void;
}

export function LevelUpModal({ character, onConfirm, onClose }: LevelUpModalProps) {
  const nextLevel = character.level + 1;
  const classInfo = getClassInfo(character.class);
  const reqXp = nextLevelXp(character.level);
  const needsMilestone = reqXp !== null && character.xp < reqXp;

  const [hpMode, setHpMode] = useState<HpGainMode>('fixed_average');
  const [milestoneOverride, setMilestoneOverride] = useState(needsMilestone);
  const [subclass, setSubclass] = useState<Subclass>(classInfo.subclass.id);
  const [asiMode, setAsiMode] = useState<'single_plus_two' | 'split_plus_one'>('single_plus_two');
  const [asiPrimary, setAsiPrimary] = useState<Ability>(classInfo.recommendedAbilities[0]);
  const [asiSecondary, setAsiSecondary] = useState<Ability>(classInfo.recommendedAbilities[1]);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<LevelUpReport | null>(null);

  const conMod = abilityModifier(character.abilities.constitution);
  const fixedGain = Math.max(1, Math.floor(classInfo.hitDie / 2) + 1 + conMod);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);

    let asi: AbilityImprovement | null = null;
    if (nextLevel === 4) {
      if (asiMode === 'single_plus_two') {
        if (character.abilities[asiPrimary] > 18) {
          setError(`${ABILITY_LABEL[asiPrimary]} cannot exceed 20 with +2.`);
          return;
        }
        asi = { mode: 'single_plus_two', ability: asiPrimary };
      } else {
        if (asiPrimary === asiSecondary) {
          setError('Choose two distinct abilities for +1 / +1.');
          return;
        }
        if (character.abilities[asiPrimary] >= 20 || character.abilities[asiSecondary] >= 20) {
          setError('Selected ability scores cannot exceed 20.');
          return;
        }
        asi = { mode: 'split_plus_one', first: asiPrimary, second: asiSecondary };
      }
    }

    setSubmitting(true);
    try {
      const res = await onConfirm({
        hp_mode: hpMode,
        subclass: nextLevel === 3 ? subclass : null,
        asi,
        milestone_override: milestoneOverride,
      });
      setReport(res);
    } catch (err) {
      setError(
        err && typeof err === 'object' && 'message' in err
          ? String((err as { message: unknown }).message)
          : 'Level up failed.',
      );
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="safe-modal-overlay fixed inset-0 z-50 flex items-center justify-center bg-black/75 backdrop-blur-sm">
      <div className="flex max-h-full w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-amber-500/40 bg-obsidian-900 shadow-2xl">
        <div className="flex items-center justify-between border-b border-obsidian-700 px-5 py-3.5">
          <div className="flex items-center gap-2">
            <ArrowUpCircle className="h-5 w-5 text-amber-400" />
            <div>
              <h2 className="text-base font-semibold text-parchment-50">
                Level Up — {character.name}
              </h2>
              <p className="text-xs text-parchment-400">
                Level {character.level} → Level {nextLevel} ({classInfo.label})
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close level up modal"
            className="touch-target flex items-center justify-center rounded-lg p-1.5 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {report ? (
          <div className="p-5 space-y-4 text-center">
            <CheckCircle2 className="mx-auto h-10 w-10 text-emerald-400" />
            <div>
              <h3 className="font-serif text-xl font-bold text-amber-300">
                Reached Level {report.new_level}!
              </h3>
              <p className="mt-1 text-sm text-parchment-200">
                +{report.hp_gained} Max HP (now {report.new_max_hp}) · Proficiency Bonus +
                {report.new_proficiency_bonus}
              </p>
              {report.subclass_selected && (
                <p className="mt-1 text-xs text-amber-200">
                  Subclass Unlocked: {formatSnakeLabel(report.subclass_selected)}
                </p>
              )}
              {report.asi_applied && (
                <p className="mt-1 text-xs text-sky-300">
                  ASI Applied:{' '}
                  {report.asi_applied.mode === 'single_plus_two'
                    ? `+2 ${ABILITY_LABEL[report.asi_applied.ability]}`
                    : `+1 ${ABILITY_LABEL[report.asi_applied.first]} & +1 ${ABILITY_LABEL[report.asi_applied.second]}`}
                </p>
              )}
            </div>
            <button
              type="button"
              onClick={onClose}
              className="rounded-xl bg-amber-500 px-6 py-2 text-sm font-semibold text-obsidian-950 hover:bg-amber-400"
            >
              Return to Adventure
            </button>
          </div>
        ) : (
          <form onSubmit={handleSubmit} className="flex-1 overflow-y-auto p-5 space-y-4">
            {/* XP Check / Milestone Override */}
            {reqXp !== null && (
              <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-3 text-xs">
                <div className="flex items-center justify-between">
                  <span className="text-parchment-300">Experience Progress</span>
                  <span className="font-mono text-parchment-100">
                    {character.xp.toLocaleString()} / {reqXp.toLocaleString()} XP
                  </span>
                </div>
                {needsMilestone && (
                  <label className="mt-2 flex items-center gap-2 text-amber-300 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={milestoneOverride}
                      onChange={(e) => setMilestoneOverride(e.target.checked)}
                      className="rounded border-obsidian-600 bg-obsidian-900 accent-amber-500"
                    />
                    <span>Apply Milestone Level-Up Override (bypasses XP threshold)</span>
                  </label>
                )}
              </div>
            )}

            {/* HP Gain Mode */}
            <div className="space-y-2">
              <label className="block text-xs font-semibold uppercase tracking-wider text-parchment-400">
                Hit Point Increase (d{classInfo.hitDie} {formatMod(conMod)} CON)
              </label>
              <div className="grid grid-cols-2 gap-2">
                <button
                  type="button"
                  onClick={() => setHpMode('fixed_average')}
                  className={`rounded-xl border p-3 text-left transition ${
                    hpMode === 'fixed_average'
                      ? 'border-amber-400 bg-amber-500/15 text-parchment-50'
                      : 'border-obsidian-700 bg-obsidian-950 text-parchment-300 hover:border-obsidian-500'
                  }`}
                >
                  <div className="text-xs font-semibold">Fixed Average (SRD)</div>
                  <div className="mt-0.5 font-mono text-sm font-bold text-amber-300">
                    +{fixedGain} HP
                  </div>
                </button>
                <button
                  type="button"
                  onClick={() => setHpMode('rolled')}
                  className={`rounded-xl border p-3 text-left transition ${
                    hpMode === 'rolled'
                      ? 'border-amber-400 bg-amber-500/15 text-parchment-50'
                      : 'border-obsidian-700 bg-obsidian-950 text-parchment-300 hover:border-obsidian-500'
                  }`}
                >
                  <div className="flex items-center gap-1 text-xs font-semibold">
                    <Dices className="h-3.5 w-3.5 text-amber-400" />
                    Roll Hit Die
                  </div>
                  <div className="mt-0.5 font-mono text-sm text-parchment-300">
                    1d{classInfo.hitDie} {formatMod(conMod)}
                  </div>
                </button>
              </div>
            </div>

            {/* Level 3 Subclass Selection */}
            {nextLevel === 3 && (
              <div className="space-y-2 rounded-xl border border-amber-500/35 bg-amber-500/5 p-3.5">
                <div className="flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider text-amber-300">
                  <Sparkles className="h-3.5 w-3.5" />
                  Level 3 Archetype / Subclass
                </div>
                <select
                  value={subclass}
                  onChange={(e) => setSubclass(e.target.value as Subclass)}
                  className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-sm text-parchment-100 focus:border-amber-500 focus:outline-none"
                >
                  <option value={classInfo.subclass.id}>{classInfo.subclass.label} (5e SRD)</option>
                </select>
              </div>
            )}

            {/* Level 4 Ability Score Improvement */}
            {nextLevel === 4 && (
              <div className="space-y-3 rounded-xl border border-sky-500/35 bg-sky-500/5 p-3.5">
                <div className="text-xs font-semibold uppercase tracking-wider text-sky-300">
                  Level 4 Ability Score Improvement (Cap 20)
                </div>
                <div className="grid grid-cols-2 gap-2 text-xs">
                  <button
                    type="button"
                    onClick={() => setAsiMode('single_plus_two')}
                    className={`rounded-lg border px-3 py-2 font-medium ${
                      asiMode === 'single_plus_two'
                        ? 'border-sky-400 bg-sky-500/20 text-sky-100'
                        : 'border-obsidian-700 bg-obsidian-950 text-parchment-300'
                    }`}
                  >
                    +2 to One Ability
                  </button>
                  <button
                    type="button"
                    onClick={() => setAsiMode('split_plus_one')}
                    className={`rounded-lg border px-3 py-2 font-medium ${
                      asiMode === 'split_plus_one'
                        ? 'border-sky-400 bg-sky-500/20 text-sky-100'
                        : 'border-obsidian-700 bg-obsidian-950 text-parchment-300'
                    }`}
                  >
                    +1 to Two Abilities
                  </button>
                </div>

                {asiMode === 'single_plus_two' ? (
                  <select
                    value={asiPrimary}
                    onChange={(e) => setAsiPrimary(e.target.value as Ability)}
                    className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-sm text-parchment-100"
                  >
                    {ABILITIES.map((a) => (
                      <option key={a} value={a} disabled={character.abilities[a] > 18}>
                        {ABILITY_LABEL[a]} ({character.abilities[a]} →{' '}
                        {Math.min(20, character.abilities[a] + 2)})
                      </option>
                    ))}
                  </select>
                ) : (
                  <div className="grid grid-cols-2 gap-2">
                    <select
                      value={asiPrimary}
                      onChange={(e) => setAsiPrimary(e.target.value as Ability)}
                      className="rounded-lg border border-obsidian-600 bg-obsidian-950 px-2.5 py-2 text-xs text-parchment-100"
                    >
                      {ABILITIES.map((a) => (
                        <option key={a} value={a} disabled={character.abilities[a] >= 20}>
                          {ABILITY_LABEL[a]} ({character.abilities[a]} → {character.abilities[a] + 1})
                        </option>
                      ))}
                    </select>
                    <select
                      value={asiSecondary}
                      onChange={(e) => setAsiSecondary(e.target.value as Ability)}
                      className="rounded-lg border border-obsidian-600 bg-obsidian-950 px-2.5 py-2 text-xs text-parchment-100"
                    >
                      {ABILITIES.map((a) => (
                        <option
                          key={a}
                          value={a}
                          disabled={a === asiPrimary || character.abilities[a] >= 20}
                        >
                          {ABILITY_LABEL[a]} ({character.abilities[a]} → {character.abilities[a] + 1})
                        </option>
                      ))}
                    </select>
                  </div>
                )}
              </div>
            )}

            {error && (
              <div className="rounded-lg border border-red-500/40 bg-red-950/60 px-3 py-2 text-xs text-red-200">
                {error}
              </div>
            )}

            <div className="flex justify-end gap-2 pt-2">
              <button
                type="button"
                onClick={onClose}
                className="rounded-xl border border-obsidian-700 px-4 py-2 text-xs font-medium text-parchment-300 hover:bg-obsidian-800"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={submitting || (needsMilestone && !milestoneOverride)}
                className="inline-flex items-center gap-1.5 rounded-xl bg-amber-500 px-5 py-2 text-xs font-semibold text-obsidian-950 transition hover:bg-amber-400 disabled:opacity-50"
              >
                <ArrowUpCircle className="h-4 w-4" />
                {submitting ? 'Leveling Up...' : `Advance to Level ${nextLevel}`}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
}
