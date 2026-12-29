import { useEffect, useState } from 'react';
import {
  Award,
  BookMarked,
  Check,
  ScrollText,
  Sparkles,
  Square,
  Users,
} from 'lucide-react';
import type {
  CampaignState,
  CharacterLegacy,
  ChronicleProgress,
  ContinuitySeed,
  LegacyOutcome,
  WorldChronicle,
} from '../../types/ipc';
import { formatError, formatSnakeLabel } from '../../lib/srd';
import { api } from '../../lib/tauri';

interface ChronicleLegacyTabProps {
  activeCampaign: CampaignState | null;
  chronicles: WorldChronicle[];
  selectedContinuityId: string | null;
  onSelectContinuityId: (id: string | null) => void;
  onChroniclesChanged: () => Promise<void>;
}

const OUTCOME_BADGE: Record<LegacyOutcome, string> = {
  active: 'border-emerald-500/40 bg-emerald-500/15 text-emerald-300',
  retired: 'border-amber-500/40 bg-amber-500/15 text-amber-200',
  fallen: 'border-red-500/40 bg-red-500/15 text-red-300',
  ascended: 'border-purple-500/40 bg-purple-500/15 text-purple-200',
};

export function ChronicleLegacyTab({
  activeCampaign,
  chronicles,
  selectedContinuityId,
  onSelectContinuityId,
  onChroniclesChanged,
}: ChronicleLegacyTabProps) {
  const [legacies, setLegacies] = useState<CharacterLegacy[]>([]);
  const [generating, setGenerating] = useState(false);
  const [progress, setProgress] = useState<ChronicleProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expandedChronicleId, setExpandedChronicleId] = useState<string | null>(null);

  // Immortalize Hero form
  const [legacyCharId, setLegacyCharId] = useState('');
  const [legacyOutcome, setLegacyOutcome] = useState<LegacyOutcome>('retired');
  const [legacyDeeds, setLegacyDeeds] = useState('');
  const [savingLegacy, setSavingLegacy] = useState(false);

  async function loadLegacies() {
    try {
      const list = await api.listCharacterLegacies(null);
      setLegacies(list);
    } catch (err) {
      setError(formatError(err));
    }
  }

  useEffect(() => {
    void loadLegacies();
  }, []);

  useEffect(() => {
    if (activeCampaign?.party[0] && !legacyCharId) {
      setLegacyCharId(activeCampaign.party[0].id);
    }
  }, [activeCampaign, legacyCharId]);

  async function handleGenerateChronicle() {
    if (!activeCampaign) return;
    setError(null);
    setGenerating(true);
    setProgress({
      stage: { stage: 'chunking' },
      fraction: 0.05,
      message: 'Starting Map-Reduce Chronicle synthesis...',
    });
    try {
      const result = await api.generateWorldChronicle(
        {
          campaign_id: activeCampaign.campaign_id,
          persist: true,
        },
        (ev) => {
          if (ev.event === 'progress') {
            setProgress(ev.data);
          } else if (ev.event === 'error') {
            setError(`[${ev.data.code}] ${ev.data.message}`);
          }
        },
      );
      setExpandedChronicleId(result.chronicle.id);
      await onChroniclesChanged();
    } catch (err) {
      setError(formatError(err));
    } finally {
      setGenerating(false);
    }
  }

  async function handleCancelChronicle() {
    if (!activeCampaign) return;
    await api.cancelGeneration(`chronicle:${activeCampaign.campaign_id}`);
  }

  async function handleSaveLegacy(e: React.FormEvent) {
    e.preventDefault();
    if (!activeCampaign || !legacyCharId || !legacyDeeds.trim()) return;
    setError(null);
    setSavingLegacy(true);
    try {
      const hero = activeCampaign.party.find((p) => p.id === legacyCharId);
      const sigItems = hero ? hero.inventory.slice(0, 2) : [];
      await api.saveCharacterLegacy({
        campaign_id: activeCampaign.campaign_id,
        character_id: legacyCharId,
        outcome: legacyOutcome,
        deeds_summary: legacyDeeds.trim(),
        signature_items: sigItems,
      });
      setLegacyDeeds('');
      await loadLegacies();
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSavingLegacy(false);
    }
  }

  return (
    <div className="mx-auto grid h-full max-w-6xl grid-cols-1 gap-5 overflow-y-auto p-4 lg:grid-cols-12 lg:p-6">
      {/* Left: World Chronicles */}
      <div className="lg:col-span-7 space-y-4">
        <div className="rounded-2xl border border-obsidian-700/80 bg-obsidian-900/90 p-4 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <ScrollText className="h-5 w-5 text-amber-400" />
              <div>
                <h2 className="font-serif text-lg font-bold text-parchment-50">
                  World Chronicles &amp; Continuity Seeds
                </h2>
                <p className="text-[11px] text-parchment-400">
                  Two-pass Map-Reduce epilogue + ~300-token seed for future campaigns
                </p>
              </div>
            </div>

            {activeCampaign &&
              (generating ? (
                <button
                  type="button"
                  onClick={handleCancelChronicle}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-red-600 px-3.5 py-2 text-xs font-semibold text-white hover:bg-red-500"
                >
                  <Square className="h-3.5 w-3.5 fill-current" />
                  Cancel
                </button>
              ) : (
                <button
                  type="button"
                  onClick={handleGenerateChronicle}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-amber-500 px-3.5 py-2 text-xs font-bold text-obsidian-950 hover:bg-amber-400"
                >
                  <Sparkles className="h-3.5 w-3.5" />
                  Synthesize Chronicle
                </button>
              ))}
          </div>

          {/* Live Map-Reduce Progress Bar */}
          {generating && progress && (
            <div className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-3 space-y-1.5 text-xs">
              <div className="flex items-center justify-between text-amber-200">
                <span>{progress.message}</span>
                <span className="font-mono font-semibold">
                  {Math.round(progress.fraction * 100)}%
                </span>
              </div>
              <div className="h-2 overflow-hidden rounded-full bg-obsidian-950">
                <div
                  className="h-full bg-amber-400 transition-all duration-300"
                  style={{ width: `${Math.max(5, Math.round(progress.fraction * 100))}%` }}
                />
              </div>
            </div>
          )}

          {error && (
            <div className="rounded-lg border border-red-500/40 bg-red-950/60 px-3 py-2 text-xs text-red-200">
              {error}
            </div>
          )}
        </div>

        {chronicles.length === 0 ? (
          <div className="rounded-2xl border border-dashed border-obsidian-700 bg-obsidian-900/50 p-8 text-center text-sm text-parchment-400">
            <BookMarked className="mx-auto mb-2 h-7 w-7 opacity-60" />
            No World Chronicles archived yet. Synthesize one from your active campaign to preserve
            its epilogue and continuity seed.
          </div>
        ) : (
          <div className="space-y-3">
            {chronicles.map((ch) => {
              const seed = ch.continuity_seed_json as Partial<ContinuitySeed>;
              const isSelectedSeed = selectedContinuityId === ch.id;
              const isExpanded = expandedChronicleId === ch.id || chronicles.length === 1;
              return (
                <article
                  key={ch.id}
                  className="rounded-2xl border border-obsidian-700/80 bg-obsidian-900/90 p-4 space-y-3"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2">
                    <div>
                      <h3 className="font-serif text-base font-bold text-parchment-50">
                        {ch.campaign_title}
                      </h3>
                      <div className="text-[11px] text-parchment-400">
                        {formatSnakeLabel(ch.difficulty)} · {ch.total_turns} turns
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() =>
                          onSelectContinuityId(isSelectedSeed ? null : ch.id)
                        }
                        className={`inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-xs font-medium transition ${
                          isSelectedSeed
                            ? 'border-emerald-400 bg-emerald-500/20 text-emerald-200'
                            : 'border-obsidian-600 bg-obsidian-800 text-parchment-200 hover:border-amber-500/50'
                        }`}
                      >
                        {isSelectedSeed && <Check className="h-3.5 w-3.5" />}
                        {isSelectedSeed ? 'Active Continuity Seed' : 'Use as World Seed'}
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          setExpandedChronicleId(isExpanded ? null : ch.id)
                        }
                        className="rounded-lg border border-obsidian-700 px-2.5 py-1 text-xs text-parchment-300 hover:bg-obsidian-800"
                      >
                        {isExpanded ? 'Collapse' : 'Read'}
                      </button>
                    </div>
                  </div>

                  {seed.era_summary && (
                    <div className="rounded-xl border border-amber-500/25 bg-obsidian-950/70 p-3 text-xs space-y-2">
                      <div className="text-[10px] font-semibold uppercase tracking-wider text-amber-300">
                        Continuity Seed (~300-token budget)
                      </div>
                      <p className="text-parchment-200">{seed.era_summary}</p>
                      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 text-[11px] text-parchment-300">
                        {seed.world_changes && seed.world_changes.length > 0 && (
                          <div>
                            <strong className="text-parchment-100">World Changes:</strong>{' '}
                            {seed.world_changes.join('; ')}
                          </div>
                        )}
                        {seed.unresolved_hooks && seed.unresolved_hooks.length > 0 && (
                          <div>
                            <strong className="text-parchment-100">Unresolved Hooks:</strong>{' '}
                            {seed.unresolved_hooks.join('; ')}
                          </div>
                        )}
                      </div>
                    </div>
                  )}

                  {isExpanded && (
                    <div className="narrative-prose whitespace-pre-wrap rounded-xl border border-obsidian-800 bg-obsidian-950/60 p-4 text-sm text-parchment-100">
                      {ch.epilogue_markdown}
                    </div>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </div>

      {/* Right: Hall of Legacies */}
      <div className="lg:col-span-5 space-y-4">
        {activeCampaign && (
          <form
            onSubmit={handleSaveLegacy}
            className="rounded-2xl border border-obsidian-700/80 bg-obsidian-900/90 p-4 space-y-3 text-xs"
          >
            <div className="flex items-center gap-2">
              <Award className="h-5 w-5 text-amber-400" />
              <div>
                <h2 className="font-serif text-base font-bold text-parchment-50">
                  Immortalize Hero in Hall of Legacies
                </h2>
                <p className="text-[11px] text-parchment-400">
                  Preserve a retiring, ascended, or fallen hero across campaigns
                </p>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="text-[11px] text-parchment-400">Party Hero</label>
                <select
                  value={legacyCharId}
                  onChange={(e) => setLegacyCharId(e.target.value)}
                  className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                >
                  {activeCampaign.party.map((pc) => (
                    <option key={pc.id} value={pc.id}>
                      {pc.name} (L{pc.level} {formatSnakeLabel(pc.class)})
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="text-[11px] text-parchment-400">Outcome</label>
                <select
                  value={legacyOutcome}
                  onChange={(e) => setLegacyOutcome(e.target.value as LegacyOutcome)}
                  className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                >
                  <option value="retired">Retired</option>
                  <option value="fallen">Fallen</option>
                  <option value="ascended">Ascended</option>
                  <option value="active">Active</option>
                </select>
              </div>
            </div>

            <textarea
              rows={2}
              value={legacyDeeds}
              onChange={(e) => setLegacyDeeds(e.target.value)}
              placeholder="Summarize their defining deeds, sacrifices, or legacy..."
              className="w-full rounded-xl border border-obsidian-700 bg-obsidian-950 px-3 py-2 text-parchment-100 placeholder:text-parchment-400 focus:border-amber-500 focus:outline-none"
              required
            />

            <button
              type="submit"
              disabled={savingLegacy || !legacyDeeds.trim()}
              className="w-full rounded-xl bg-amber-500 px-4 py-2 font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
            >
              {savingLegacy ? 'Recording Legacy...' : 'Record Hero Legacy'}
            </button>
          </form>
        )}

        <div className="space-y-2.5">
          <h3 className="flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider text-parchment-400">
            <Users className="h-3.5 w-3.5" />
            Hall of Legacies ({legacies.length})
          </h3>
          {legacies.length === 0 ? (
            <div className="rounded-2xl border border-dashed border-obsidian-700 bg-obsidian-900/40 p-6 text-center text-xs text-parchment-400">
              No character legacies recorded yet.
            </div>
          ) : (
            legacies.map((leg) => (
              <div
                key={leg.id}
                className="rounded-xl border border-obsidian-700/80 bg-obsidian-900/90 p-3.5 space-y-1.5 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <div>
                    <span className="text-sm font-semibold text-parchment-50">
                      {leg.character_name}
                    </span>
                    <span className="ml-2 text-parchment-400">
                      L{leg.final_level} {formatSnakeLabel(leg.species)}{' '}
                      {formatSnakeLabel(leg.class)}
                    </span>
                  </div>
                  <span
                    className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold uppercase ${OUTCOME_BADGE[leg.outcome]}`}
                  >
                    {leg.outcome}
                  </span>
                </div>
                <p className="text-parchment-300 leading-relaxed">{leg.deeds_summary}</p>
                {leg.signature_items.length > 0 && (
                  <div className="flex flex-wrap gap-1 pt-1">
                    {leg.signature_items.map((it) => (
                      <span
                        key={it.id}
                        className="rounded bg-obsidian-800 px-2 py-0.5 text-[10px] text-amber-200"
                      >
                        {it.name}
                      </span>
                    ))}
                  </div>
                )}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
