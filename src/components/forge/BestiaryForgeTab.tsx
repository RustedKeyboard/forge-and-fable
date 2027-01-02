import { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Flame,
  ImagePlus,
  Plus,
  RefreshCw,
  Shield,
  Skull,
  Sparkles,
  ToggleLeft,
  ToggleRight,
} from 'lucide-react';
import type {
  Biome,
  CampaignState,
  ChallengeRating,
  CustomEntity,
  EntityKind,
  GeneratedEntityResult,
} from '../../types/ipc';
import {
  BIOMES,
  CR_LIST,
  ENTITY_KINDS,
  crLabel,
  formatError,
  formatSnakeLabel,
} from '../../lib/srd';
import { api } from '../../lib/tauri';
import { NpcTokenPortrait, type TokenFrameShape } from '../visuals/NpcTokenPortrait';
import { NpcCreatorModal, type NpcPortraitSavePayload } from '../modals/NpcCreatorModal';

function extractTagValue(tags: string[], prefix: string): string | null {
  const hit = tags.find((t) => t.startsWith(prefix));
  return hit ? hit.slice(prefix.length) : null;
}

function upsertTag(tags: string[], prefix: string, value: string): string[] {
  return [...tags.filter((t) => !t.startsWith(prefix)), `${prefix}${value}`];
}

interface BestiaryForgeTabProps {
  activeCampaign: CampaignState | null;
}

export function BestiaryForgeTab({ activeCampaign }: BestiaryForgeTabProps) {
  const [entities, setEntities] = useState<CustomEntity[]>([]);
  const [loading, setLoading] = useState(false);
  const [filterKind, setFilterKind] = useState<EntityKind | 'all'>('all');
  const [filterBiome, setFilterBiome] = useState<Biome | 'all'>('all');
  const [enabledOnly, setEnabledOnly] = useState(false);

  // AI Forge Form
  const [concept, setConcept] = useState('');
  const [kind, setKind] = useState<EntityKind>('monster');
  const [targetCr, setTargetCr] = useState<ChallengeRating>('cr1');
  const [selectedBiomes, setSelectedBiomes] = useState<Biome[]>(['dungeon']);
  const [enableForPool, setEnableForPool] = useState(true);
  const [forging, setForging] = useState(false);
  const [lastResult, setLastResult] = useState<GeneratedEntityResult | null>(null);

  // Manual Creation Toggle
  const [showManual, setShowManual] = useState(false);
  const [manualName, setManualName] = useState('');
  const [manualAc, setManualAc] = useState(13);
  const [manualHp, setManualHp] = useState(45);
  const [manualAtk, setManualAtk] = useState(4);
  const [manualDpr, setManualDpr] = useState(10);
  const [manualDc, setManualDc] = useState(12);
  const [manualLore, setManualLore] = useState('');

  const [error, setError] = useState<string | null>(null);
  const [portraitTarget, setPortraitTarget] = useState<CustomEntity | 'new' | null>(null);

  const selectedBand = CR_LIST.find((c) => c.id === targetCr) ?? CR_LIST[4];

  async function loadEntities() {
    setLoading(true);
    try {
      const list = await api.listCustomEntities({
        kind: filterKind === 'all' ? null : filterKind,
        biome: filterBiome === 'all' ? null : filterBiome,
        max_cr: null,
        enabled_only: enabledOnly,
      });
      setEntities(list);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void loadEntities();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [filterKind, filterBiome, enabledOnly]);

  function toggleBiome(b: Biome) {
    setSelectedBiomes((prev) =>
      prev.includes(b) ? prev.filter((x) => x !== b) : [...prev, b],
    );
  }

  async function handleAiForge(e: React.FormEvent) {
    e.preventDefault();
    if (!concept.trim()) return;
    setError(null);
    setForging(true);
    try {
      const res = await api.generateCustomEntity({
        concept: concept.trim(),
        kind,
        target_cr: targetCr,
        preferred_biomes: selectedBiomes,
        campaign_id: activeCampaign?.campaign_id ?? null,
        enabled_for_encounters: enableForPool,
        party_levels: activeCampaign ? activeCampaign.party.map((p) => p.level) : null,
        difficulty: activeCampaign?.difficulty ?? null,
        persist: true,
      });
      setLastResult(res);
      setConcept('');
      await loadEntities();
    } catch (err) {
      setError(formatError(err));
    } finally {
      setForging(false);
    }
  }

  async function handleManualSave(e: React.FormEvent) {
    e.preventDefault();
    if (!manualName.trim()) return;
    setError(null);
    try {
      const entity: CustomEntity = {
        id: `ent_${Date.now().toString(36)}`,
        name: manualName.trim(),
        kind,
        cr: targetCr,
        ac: manualAc,
        max_hp: manualHp,
        attack_bonus: manualAtk,
        dpr: manualDpr,
        save_dc: manualDc,
        traits: [],
        lore: manualLore.trim() || 'Hand-forged encounter entry.',
        biomes: selectedBiomes.length > 0 ? selectedBiomes : ['dungeon'],
        tags: [kind, 'manual'],
        visual_hint: null,
        enabled_for_encounters: enableForPool,
        source_campaign_id: activeCampaign?.campaign_id ?? null,
        created_at: Math.floor(Date.now() / 1000),
      };
      await api.upsertCustomEntity(entity);
      setManualName('');
      setManualLore('');
      setShowManual(false);
      await loadEntities();
    } catch (err) {
      setError(formatError(err));
    }
  }

  async function handleToggleEnabled(entity: CustomEntity) {
    try {
      await api.setCustomEntityEnabled(entity.id, !entity.enabled_for_encounters);
      await loadEntities();
    } catch (err) {
      setError(formatError(err));
    }
  }

  async function handleSavePortrait(payload: NpcPortraitSavePayload) {
    if (!portraitTarget) return;
    if (portraitTarget === 'new') {
      const entity: CustomEntity = {
        id: `npc_${Date.now().toString(36)}`,
        name: payload.name,
        kind: 'npc',
        cr: targetCr,
        ac: selectedBand.ac[0],
        max_hp: selectedBand.hp[0],
        attack_bonus: selectedBand.atk[0],
        dpr: selectedBand.dpr[0],
        save_dc: selectedBand.dc[0],
        traits: [],
        lore: payload.description || 'NPC crafted with on-device portrait.',
        biomes: selectedBiomes.length > 0 ? selectedBiomes : ['tavern'],
        tags: [
          'npc',
          `portrait:${payload.persistedPath}`,
          `frame:${payload.frameShape}`,
        ],
        visual_hint: payload.description || null,
        enabled_for_encounters: enableForPool,
        source_campaign_id: activeCampaign?.campaign_id ?? null,
        created_at: Math.floor(Date.now() / 1000),
      };
      await api.upsertCustomEntity(entity);
    } else {
      const nextTags = upsertTag(
        upsertTag(portraitTarget.tags, 'portrait:', payload.persistedPath),
        'frame:',
        payload.frameShape,
      );
      await api.upsertCustomEntity({
        ...portraitTarget,
        tags: nextTags,
        visual_hint: portraitTarget.visual_hint ?? (payload.description || null),
      });
    }
    await loadEntities();
  }

  return (
    <div className="mx-auto grid h-full max-w-6xl grid-cols-1 gap-5 overflow-y-auto p-4 lg:grid-cols-12 lg:p-6">
      {/* Left Column: Forge Creator */}
      <div className="lg:col-span-5 space-y-4">
        <div className="rounded-2xl border border-obsidian-700/80 bg-obsidian-900/90 p-4 space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Flame className="h-5 w-5 text-amber-400" />
              <div>
                <h2 className="font-serif text-lg font-bold text-parchment-50">
                  Bestiary &amp; NPC Forge
                </h2>
                <p className="text-[11px] text-parchment-400">
                  Stats strictly clamped to 5e SRD CR bands by Rust
                </p>
              </div>
            </div>
            <button
              type="button"
              onClick={() => setPortraitTarget('new')}
              className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2.5 py-1 text-xs font-medium text-amber-200 hover:bg-amber-500/25"
            >
              <ImagePlus className="h-3.5 w-3.5" />
              NPC Portrait
            </button>
            <button
              type="button"
              onClick={() => setShowManual((v) => !v)}
              className="inline-flex items-center gap-1 rounded-lg border border-obsidian-600 bg-obsidian-800 px-2.5 py-1 text-xs text-parchment-200 hover:border-amber-500/40"
            >
              <Plus className="h-3.5 w-3.5" />
              {showManual ? 'AI Forge' : 'Manual'}
            </button>
          </div>

          {/* Common Kind / CR / Biomes */}
          <div className="grid grid-cols-2 gap-2.5 text-xs">
            <div>
              <label className="text-[11px] text-parchment-400">Entity Kind</label>
              <select
                value={kind}
                onChange={(e) => setKind(e.target.value as EntityKind)}
                className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
              >
                {ENTITY_KINDS.map((k) => (
                  <option key={k} value={k}>
                    {formatSnakeLabel(k)}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label className="text-[11px] text-parchment-400">Target CR</label>
              <select
                value={targetCr}
                onChange={(e) => setTargetCr(e.target.value as ChallengeRating)}
                className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
              >
                {CR_LIST.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.label} ({c.xp} XP)
                  </option>
                ))}
              </select>
            </div>
          </div>

          {/* SRD Band Preview */}
          <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-2.5 font-mono text-[11px] text-parchment-300">
            <div className="text-[10px] font-sans uppercase tracking-wider text-amber-300 mb-1">
              {selectedBand.label} Authoritative Clamp Band
            </div>
            AC {selectedBand.ac[0]}–{selectedBand.ac[1]} · HP {selectedBand.hp[0]}–
            {selectedBand.hp[1]} · Atk +{selectedBand.atk[0]}–+{selectedBand.atk[1]} · DPR{' '}
            {selectedBand.dpr[0]}–{selectedBand.dpr[1]} · DC {selectedBand.dc[0]}–
            {selectedBand.dc[1]}
          </div>

          {/* Biomes */}
          <div className="space-y-1.5">
            <label className="text-[11px] text-parchment-400">Preferred Biomes</label>
            <div className="flex flex-wrap gap-1">
              {BIOMES.map((b) => {
                const active = selectedBiomes.includes(b);
                return (
                  <button
                    key={b}
                    type="button"
                    onClick={() => toggleBiome(b)}
                    className={`rounded-full px-2 py-0.5 text-[11px] transition ${
                      active
                        ? 'bg-amber-500/20 text-amber-200 border border-amber-500/50'
                        : 'bg-obsidian-950 text-parchment-400 border border-obsidian-700 hover:text-parchment-200'
                    }`}
                  >
                    {formatSnakeLabel(b)}
                  </button>
                );
              })}
            </div>
          </div>

          <label className="flex items-center gap-2 text-xs text-parchment-200 cursor-pointer">
            <input
              type="checkbox"
              checked={enableForPool}
              onChange={(e) => setEnableForPool(e.target.checked)}
              className="accent-amber-500"
            />
            Enable immediately for DM encounter pool
          </label>

          {!showManual ? (
            <form onSubmit={handleAiForge} className="space-y-3">
              <div>
                <label className="text-[11px] text-parchment-400">
                  Creature / NPC Concept
                </label>
                <textarea
                  rows={3}
                  value={concept}
                  onChange={(e) => setConcept(e.target.value)}
                  placeholder="e.g., A moss-covered clockwork sentinel guarding sunken dwarven sluice gates..."
                  className="mt-1 w-full rounded-xl border border-obsidian-700 bg-obsidian-950 px-3 py-2 text-xs text-parchment-100 placeholder:text-parchment-400 focus:border-amber-500 focus:outline-none"
                  required
                />
              </div>
              <button
                type="submit"
                disabled={forging || !concept.trim()}
                className="inline-flex w-full items-center justify-center gap-2 rounded-xl bg-amber-500 px-4 py-2.5 text-xs font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
              >
                <Sparkles className={`h-4 w-4 ${forging ? 'animate-spin' : ''}`} />
                {forging ? 'Forging & Clamping...' : 'Forge with AI + CR Clamping'}
              </button>
            </form>
          ) : (
            <form onSubmit={handleManualSave} className="space-y-2.5 text-xs">
              <input
                type="text"
                value={manualName}
                onChange={(e) => setManualName(e.target.value)}
                placeholder="Entity Name"
                className="w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-3 py-1.5 text-parchment-100"
                required
              />
              <div className="grid grid-cols-5 gap-1.5">
                {[
                  { label: 'AC', val: manualAc, set: setManualAc },
                  { label: 'HP', val: manualHp, set: setManualHp },
                  { label: 'Atk', val: manualAtk, set: setManualAtk },
                  { label: 'DPR', val: manualDpr, set: setManualDpr },
                  { label: 'DC', val: manualDc, set: setManualDc },
                ].map((f) => (
                  <div key={f.label}>
                    <label className="block text-[10px] text-parchment-400">{f.label}</label>
                    <input
                      type="number"
                      value={f.val}
                      onChange={(e) => f.set(Number(e.target.value))}
                      className="mt-0.5 w-full rounded border border-obsidian-700 bg-obsidian-950 px-1.5 py-1 font-mono text-xs text-parchment-100"
                    />
                  </div>
                ))}
              </div>
              <textarea
                rows={2}
                value={manualLore}
                onChange={(e) => setManualLore(e.target.value)}
                placeholder="Lore, behavior, or hooks..."
                className="w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
              />
              <button
                type="submit"
                className="w-full rounded-xl bg-amber-500 px-4 py-2 font-bold text-obsidian-950 hover:bg-amber-400"
              >
                Save Clamped Entity
              </button>
            </form>
          )}

          {error && (
            <div className="rounded-lg border border-red-500/40 bg-red-950/60 px-3 py-2 text-xs text-red-200">
              {error}
            </div>
          )}

          {/* Last Forge Result Report */}
          {lastResult && (
            <div className="rounded-xl border border-emerald-500/35 bg-emerald-500/10 p-3 text-xs space-y-1.5">
              <div className="flex items-center justify-between font-semibold text-emerald-200">
                <span className="inline-flex items-center gap-1">
                  <CheckCircle2 className="h-4 w-4" />
                  Forged: {lastResult.entity.name}
                </span>
                <span className="font-mono">{crLabel(lastResult.entity.cr)}</span>
              </div>
              {lastResult.clamp_report.was_clamped && (
                <div className="flex items-center gap-1 text-amber-300">
                  <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                  <span>
                    Clamped to CR band: {lastResult.clamp_report.clamped_fields.join(', ')}
                  </span>
                </div>
              )}
              {lastResult.encounter_evaluation && (
                <div className="text-parchment-200">
                  Party Budget Tier:{' '}
                  <strong className="uppercase text-amber-300">
                    {formatSnakeLabel(lastResult.encounter_evaluation.tier)}
                  </strong>{' '}
                  ({lastResult.encounter_evaluation.adjusted_xp} adj XP)
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Right Column: Encounter Pool Browser */}
      <div className="lg:col-span-7 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-obsidian-700/80 bg-obsidian-900/90 px-4 py-3 text-xs">
          <div className="flex flex-wrap items-center gap-2">
            <select
              value={filterKind}
              onChange={(e) => setFilterKind(e.target.value as EntityKind | 'all')}
              className="rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1 text-parchment-200"
            >
              <option value="all">All Kinds</option>
              {ENTITY_KINDS.map((k) => (
                <option key={k} value={k}>
                  {formatSnakeLabel(k)}
                </option>
              ))}
            </select>
            <select
              value={filterBiome}
              onChange={(e) => setFilterBiome(e.target.value as Biome | 'all')}
              className="rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1 text-parchment-200"
            >
              <option value="all">All Biomes</option>
              {BIOMES.map((b) => (
                <option key={b} value={b}>
                  {formatSnakeLabel(b)}
                </option>
              ))}
            </select>
            <label className="flex items-center gap-1.5 text-parchment-300 cursor-pointer">
              <input
                type="checkbox"
                checked={enabledOnly}
                onChange={(e) => setEnabledOnly(e.target.checked)}
                className="accent-amber-500"
              />
              Enabled Only
            </label>
          </div>
          <button
            type="button"
            onClick={() => void loadEntities()}
            className="inline-flex items-center gap-1 text-parchment-400 hover:text-parchment-100"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
            {entities.length} entries
          </button>
        </div>

        {entities.length === 0 ? (
          <div className="rounded-2xl border border-dashed border-obsidian-700 bg-obsidian-900/50 p-10 text-center text-sm text-parchment-400">
            <Skull className="mx-auto mb-2 h-7 w-7 opacity-60" />
            No custom monsters or NPCs yet. Forge one on the left to populate your encounter pool.
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            {entities.map((ent) => (
              <div
                key={ent.id}
                className={`rounded-2xl border p-3.5 space-y-2 transition ${
                  ent.enabled_for_encounters
                    ? 'border-obsidian-700 bg-obsidian-900/90'
                    : 'border-obsidian-800 bg-obsidian-950/60 opacity-65'
                }`}
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="flex items-center gap-2.5 min-w-0">
                    <NpcTokenPortrait
                      src={extractTagValue(ent.tags, 'portrait:')}
                      name={ent.name}
                      shape={
                        extractTagValue(ent.tags, 'frame:') === 'hex' ? 'hex' : 'circle'
                      }
                      size={44}
                    />
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <h3 className="truncate text-sm font-semibold text-parchment-50">
                          {ent.name}
                        </h3>
                        <span className="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-amber-300">
                          {crLabel(ent.cr)}
                        </span>
                      </div>
                      <div className="text-[11px] uppercase tracking-wider text-parchment-400">
                        {ent.kind}
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      onClick={() => setPortraitTarget(ent)}
                      title="Generate / update NPC portrait cutout"
                      className="rounded-lg border border-obsidian-700 bg-obsidian-950 p-1 text-parchment-300 hover:border-amber-500/40 hover:text-amber-200"
                    >
                      <ImagePlus className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleToggleEnabled(ent)}
                      title={
                        ent.enabled_for_encounters
                          ? 'Active in DM encounter pool (click to disable)'
                          : 'Disabled from encounter pool (click to enable)'
                      }
                      className="text-amber-400 hover:text-amber-300"
                    >
                      {ent.enabled_for_encounters ? (
                        <ToggleRight className="h-6 w-6" />
                      ) : (
                        <ToggleLeft className="h-6 w-6 text-parchment-400" />
                      )}
                    </button>
                  </div>
                </div>

                <div className="flex flex-wrap gap-2 font-mono text-[11px] text-parchment-200">
                  <span className="inline-flex items-center gap-1 rounded bg-obsidian-800 px-2 py-0.5">
                    <Shield className="h-3 w-3 text-sky-400" /> AC {ent.ac}
                  </span>
                  <span className="rounded bg-obsidian-800 px-2 py-0.5 text-rose-300">
                    HP {ent.max_hp}
                  </span>
                  <span className="rounded bg-obsidian-800 px-2 py-0.5">
                    Atk +{ent.attack_bonus}
                  </span>
                  <span className="rounded bg-obsidian-800 px-2 py-0.5">DPR {ent.dpr}</span>
                  <span className="rounded bg-obsidian-800 px-2 py-0.5">DC {ent.save_dc}</span>
                </div>

                <p className="text-xs leading-relaxed text-parchment-300">{ent.lore}</p>

                {ent.traits.length > 0 && (
                  <div className="flex flex-wrap gap-1">
                    {ent.traits.map((t) => (
                      <span
                        key={t}
                        className="rounded border border-obsidian-700 bg-obsidian-950 px-1.5 py-0.5 text-[10px] text-parchment-300"
                      >
                        {t}
                      </span>
                    ))}
                  </div>
                )}

                <div className="flex flex-wrap gap-1 pt-1">
                  {ent.biomes.map((b) => (
                    <span
                      key={b}
                      className="rounded-full bg-obsidian-800 px-2 py-0.5 text-[10px] text-amber-200/90"
                    >
                      {formatSnakeLabel(b)}
                    </span>
                  ))}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {portraitTarget && (
        <NpcCreatorModal
          targetId={
            portraitTarget === 'new' ? `npc_${Date.now().toString(36)}` : portraitTarget.id
          }
          initialName={portraitTarget === 'new' ? '' : portraitTarget.name}
          initialDescription={
            portraitTarget === 'new'
              ? ''
              : portraitTarget.visual_hint ?? portraitTarget.lore
          }
          initialRole={portraitTarget === 'new' ? kind : portraitTarget.kind}
          initialFrame={
            portraitTarget !== 'new' &&
            extractTagValue(portraitTarget.tags, 'frame:') === 'hex'
              ? 'hex'
              : ('circle' as TokenFrameShape)
          }
          onSave={handleSavePortrait}
          onClose={() => setPortraitTarget(null)}
        />
      )}
    </div>
  );
}
