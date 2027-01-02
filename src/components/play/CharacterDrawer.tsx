import { useState } from 'react';
import {
  ArrowUpCircle,
  Backpack,
  BookOpen,
  CheckCircle2,
  Coins,
  Heart,
  ImagePlus,
  Plus,
  Search,
  Shield,
  Sparkles,
  User,
  X,
} from 'lucide-react';
import type {
  CampaignState,
  CharacterSheet,
  CodexCategory,
  CodexEntry,
  Item,
} from '../../types/ipc';
import {
  ABILITIES,
  ABILITY_SHORT,
  CODEX_CATEGORIES,
  SKILLS,
  abilityModifier,
  canCharacterLevelUp,
  computeArmorClass,
  computeSaveModifier,
  computeSkillModifier,
  computeSpellAttackBonus,
  computeSpellSaveDc,
  formatMod,
  formatSnakeLabel,
  getClassInfo,
  getSpeciesInfo,
  nextLevelXp,
  proficiencyBonus,
} from '../../lib/srd';
import { ConditionPill } from '../shared/ConditionPill';
import { ItemRenderer } from '../visuals/ItemRenderer';
import { ItemInspectModal } from '../visuals/ItemInspectModal';
import { ELEMENTAL_SHADERS, RARITY_SHADERS } from '../visuals/itemPalettes';
import { NpcTokenPortrait, type TokenFrameShape } from '../visuals/NpcTokenPortrait';
import { NpcCreatorModal, type NpcPortraitSavePayload } from '../modals/NpcCreatorModal';

interface CharacterDrawerProps {
  campaign: CampaignState;
  codex: CodexEntry[];
  activeCharacterId: string;
  isGuest?: boolean;
  onSelectCharacter: (id: string) => void;
  onOpenLevelUp: (character: CharacterSheet) => void;
  onUpsertCodex: (entry: CodexEntry) => Promise<void>;
  onCloseMobile?: () => void;
}

type DrawerTab = 'character' | 'inventory' | 'codex';

export function CharacterDrawer({
  campaign,
  codex,
  activeCharacterId,
  isGuest = false,
  onSelectCharacter,
  onOpenLevelUp,
  onUpsertCodex,
  onCloseMobile,
}: CharacterDrawerProps) {
  const [tab, setTab] = useState<DrawerTab>('character');
  const [codexCategory, setCodexCategory] = useState<CodexCategory | 'all'>('all');
  const [codexSearch, setCodexSearch] = useState('');
  const [addingCodex, setAddingCodex] = useState(false);
  const [newCodexName, setNewCodexName] = useState('');
  const [newCodexCategory, setNewCodexCategory] = useState<CodexCategory>('npc');
  const [newCodexSummary, setNewCodexSummary] = useState('');
  const [savingCodex, setSavingCodex] = useState(false);
  const [inspectedItem, setInspectedItem] = useState<Item | null>(null);
  const [portraitTarget, setPortraitTarget] = useState<CodexEntry | 'new' | null>(null);

  const sheet =
    campaign.party.find((p) => p.id === activeCharacterId) ?? campaign.party[0];

  if (!sheet) return null;

  const ac = computeArmorClass(sheet);
  const prof = proficiencyBonus(sheet.level);
  const initMod = abilityModifier(sheet.abilities.dexterity);
  const spellDc = computeSpellSaveDc(sheet);
  const spellAtk = computeSpellAttackBonus(sheet);
  const nextXp = nextLevelXp(sheet.level);
  const readyToLevel = canCharacterLevelUp(sheet);
  const classInfo = getClassInfo(sheet.class);
  const speciesInfo = getSpeciesInfo(sheet.species);
  const isMobileOverlay = Boolean(onCloseMobile);

  const filteredCodex = codex.filter((entry) => {
    if (codexCategory !== 'all' && entry.category !== codexCategory) return false;
    if (!codexSearch.trim()) return true;
    const q = codexSearch.trim().toLowerCase();
    return (
      entry.name.toLowerCase().includes(q) ||
      entry.summary.toLowerCase().includes(q) ||
      entry.tags.some((t) => t.toLowerCase().includes(q))
    );
  });

  async function handleAddCodex(e: React.FormEvent) {
    e.preventDefault();
    if (!newCodexName.trim() || !newCodexSummary.trim()) return;
    setSavingCodex(true);
    try {
      const slug = newCodexName
        .trim()
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '_');
      await onUpsertCodex({
        id: `codex_${newCodexCategory}_${slug}_${Date.now().toString(36)}`,
        campaign_id: campaign.campaign_id,
        category: newCodexCategory,
        name: newCodexName.trim(),
        summary: newCodexSummary.trim(),
        tags: [],
        status: 'active',
        first_seen_turn: campaign.turn_index,
        last_updated_turn: campaign.turn_index,
        metadata: {},
      });
      setNewCodexName('');
      setNewCodexSummary('');
      setAddingCodex(false);
    } finally {
      setSavingCodex(false);
    }
  }

  async function handleSavePortrait(payload: NpcPortraitSavePayload) {
    if (!portraitTarget) return;
    if (portraitTarget === 'new') {
      const slug = payload.name
        .trim()
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '_') || 'npc';
      await onUpsertCodex({
        id: `codex_npc_${slug}_${Date.now().toString(36)}`,
        campaign_id: campaign.campaign_id,
        category: 'npc',
        name: payload.name,
        summary: payload.description || 'NPC with generated token portrait.',
        tags: ['portrait'],
        status: 'active',
        first_seen_turn: campaign.turn_index,
        last_updated_turn: campaign.turn_index,
        metadata: {
          portrait_path: payload.persistedPath,
          token_frame: payload.frameShape,
        },
      });
    } else {
      await onUpsertCodex({
        ...portraitTarget,
        last_updated_turn: campaign.turn_index,
        metadata: {
          ...portraitTarget.metadata,
          portrait_path: payload.persistedPath,
          token_frame: payload.frameShape,
        },
      });
    }
  }

  return (
    <aside className="flex h-full flex-col border-l border-obsidian-700/80 bg-obsidian-900/95">
      {/* Drawer Header & Party Selector */}
      <div
        className={`flex items-center justify-between gap-2 border-b border-obsidian-700/80 px-3.5 py-2.5 ${
          isMobileOverlay ? 'safe-top safe-right' : ''
        }`}
      >
        <div className="flex items-center gap-2 min-w-0">
          {campaign.party.length > 1 ? (
            <select
              value={sheet.id}
              onChange={(e) => onSelectCharacter(e.target.value)}
              className="rounded-md border border-obsidian-600 bg-obsidian-800 px-2 py-1 text-xs font-semibold text-parchment-50 focus:border-amber-500 focus:outline-none"
            >
              {campaign.party.map((pc) => (
                <option key={pc.id} value={pc.id}>
                  {pc.name} (L{pc.level} {formatSnakeLabel(pc.class)})
                </option>
              ))}
            </select>
          ) : (
            <div className="min-w-0">
              <div className="truncate text-sm font-semibold text-parchment-50">
                {sheet.name}
              </div>
              <div className="truncate text-[11px] text-parchment-400">
                L{sheet.level} {speciesInfo.label} {classInfo.label}
                {sheet.subclass ? ` · ${formatSnakeLabel(sheet.subclass)}` : ''}
              </div>
            </div>
          )}
        </div>

        {onCloseMobile && (
          <button
            type="button"
            onClick={onCloseMobile}
            className="touch-target flex items-center justify-center rounded-lg p-1.5 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100 lg:hidden"
            aria-label="Close drawer"
          >
            <X className="h-4 w-4" />
          </button>
        )}
      </div>

      {/* Sub-Tabs */}
      <div
        className={`grid grid-cols-3 border-b border-obsidian-700/80 bg-obsidian-950/60 p-1 text-xs ${
          isMobileOverlay ? 'safe-right' : ''
        }`}
      >
        {(
          [
            { id: 'character', label: 'Hero', icon: User },
            { id: 'inventory', label: `Gear (${sheet.inventory.length})`, icon: Backpack },
            { id: 'codex', label: `Codex (${codex.length})`, icon: BookOpen },
          ] as const
        ).map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            type="button"
            onClick={() => setTab(id)}
            className={`flex items-center justify-center gap-1.5 rounded-md py-1.5 font-medium transition ${
              tab === id
                ? 'bg-obsidian-800 text-amber-300 shadow-sm'
                : 'text-parchment-400 hover:text-parchment-200'
            }`}
          >
            <Icon className="h-3.5 w-3.5" />
            <span>{label}</span>
          </button>
        ))}
      </div>

      {/* Body */}
      <div
        className={`flex-1 overflow-y-auto p-3.5 space-y-4 ${
          isMobileOverlay ? 'safe-bottom-lg safe-right' : ''
        }`}
      >
        {tab === 'character' && (
          <>
            {/* Vitals Grid */}
            <div className="grid grid-cols-4 gap-2 text-center">
              <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-2">
                <div className="text-[10px] uppercase text-parchment-400">HP</div>
                <div className="mt-0.5 flex items-center justify-center gap-1 font-mono text-sm font-bold text-rose-300">
                  <Heart className="h-3 w-3" />
                  {sheet.current_hp}/{sheet.max_hp}
                </div>
                {sheet.temp_hp > 0 && (
                  <div className="text-[10px] text-sky-300">+{sheet.temp_hp} tmp</div>
                )}
              </div>
              <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-2">
                <div className="text-[10px] uppercase text-parchment-400">AC</div>
                <div className="mt-0.5 flex items-center justify-center gap-1 font-mono text-sm font-bold text-sky-300">
                  <Shield className="h-3 w-3" />
                  {ac}
                </div>
              </div>
              <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-2">
                <div className="text-[10px] uppercase text-parchment-400">Init</div>
                <div className="mt-0.5 font-mono text-sm font-bold text-parchment-100">
                  {formatMod(initMod)}
                </div>
              </div>
              <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-2">
                <div className="text-[10px] uppercase text-parchment-400">Prof</div>
                <div className="mt-0.5 font-mono text-sm font-bold text-amber-300">
                  +{prof}
                </div>
              </div>
            </div>

            {/* XP + Level-Up Bar */}
            <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-2.5">
              <div className="flex items-center justify-between text-xs">
                <span className="text-parchment-300">
                  Level {sheet.level} ·{' '}
                  <span className="font-mono text-parchment-100">
                    {sheet.xp.toLocaleString()} XP
                  </span>
                  {nextXp !== null && (
                    <span className="text-parchment-400"> / {nextXp.toLocaleString()}</span>
                  )}
                </span>
                {sheet.level < 5 && (
                  <button
                    type="button"
                    onClick={() => onOpenLevelUp(sheet)}
                    className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] font-semibold transition ${
                      readyToLevel
                        ? 'bg-amber-500 text-obsidian-950 hover:bg-amber-400 animate-pulse'
                        : 'border border-obsidian-600 bg-obsidian-800 text-parchment-300 hover:border-amber-500/50 hover:text-amber-200'
                    }`}
                  >
                    <ArrowUpCircle className="h-3 w-3" />
                    {readyToLevel ? 'Level Up!' : 'Level Up'}
                  </button>
                )}
              </div>
              <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-obsidian-800">
                <div
                  className="h-full bg-amber-400 transition-all"
                  style={{
                    width: `${
                      nextXp === null
                        ? 100
                        : Math.min(100, Math.round((sheet.xp / Math.max(1, nextXp)) * 100))
                    }%`,
                  }}
                />
              </div>
              <div className="mt-1.5 flex items-center justify-between text-[11px] text-parchment-400">
                <span>
                  Hit Dice: {sheet.hit_dice_remaining}/{sheet.hit_dice_total} d{classInfo.hitDie}
                </span>
                <span>Speed: {sheet.speed_ft} ft</span>
              </div>
            </div>

            {/* Active Conditions */}
            {sheet.conditions.length > 0 && (
              <div className="rounded-lg border border-amber-500/30 bg-amber-500/5 p-2.5">
                <div className="mb-1.5 text-[11px] font-semibold uppercase tracking-wider text-amber-300">
                  Active Conditions
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {sheet.conditions.map((c) => (
                    <ConditionPill key={c} condition={c} />
                  ))}
                </div>
              </div>
            )}

            {/* Spell Slots (if caster) */}
            {sheet.spell_slots.max.some((m) => m > 0) && (
              <div className="rounded-lg border border-indigo-500/30 bg-indigo-500/5 p-2.5">
                <div className="flex items-center justify-between text-xs">
                  <span className="inline-flex items-center gap-1 font-semibold text-indigo-300">
                    <Sparkles className="h-3.5 w-3.5" />
                    Spellcasting
                  </span>
                  {spellDc !== null && spellAtk !== null && (
                    <span className="font-mono text-[11px] text-parchment-300">
                      DC {spellDc} · Atk {formatMod(spellAtk)}
                    </span>
                  )}
                </div>
                <div className="mt-2 grid grid-cols-3 gap-2">
                  {[0, 1, 2].map((lvlIdx) => {
                    const max = sheet.spell_slots.max[lvlIdx];
                    if (max === 0) return null;
                    return (
                      <div
                        key={lvlIdx}
                        className="rounded border border-obsidian-700 bg-obsidian-950/70 px-2 py-1 text-center"
                      >
                        <div className="text-[10px] text-parchment-400">Lvl {lvlIdx + 1}</div>
                        <div className="font-mono text-xs font-bold text-indigo-200">
                          {sheet.spell_slots.current[lvlIdx]}/{max}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}

            {/* Ability Scores + Saving Throws */}
            <div>
              <h4 className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-parchment-400">
                Abilities &amp; Saves
              </h4>
              <div className="grid grid-cols-3 gap-2">
                {ABILITIES.map((ability) => {
                  const score = sheet.abilities[ability];
                  const mod = abilityModifier(score);
                  const saveMod = computeSaveModifier(sheet, ability);
                  const profSave = sheet.save_proficiencies.includes(ability);
                  return (
                    <div
                      key={ability}
                      className="rounded-lg border border-obsidian-700/90 bg-obsidian-950/70 p-2 text-center"
                    >
                      <div className="text-[10px] font-semibold tracking-wider text-parchment-400">
                        {ABILITY_SHORT[ability]}
                      </div>
                      <div className="font-mono text-base font-bold text-parchment-50">
                        {formatMod(mod)}
                      </div>
                      <div className="text-[11px] text-parchment-400">{score}</div>
                      <div
                        className={`mt-1 border-t border-obsidian-800 pt-1 text-[10px] font-mono ${
                          profSave ? 'text-amber-300 font-semibold' : 'text-parchment-400'
                        }`}
                      >
                        Save {formatMod(saveMod)}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>

            {/* Skills List */}
            <div>
              <h4 className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-parchment-400">
                Skills
              </h4>
              <div className="divide-y divide-obsidian-800/80 rounded-lg border border-obsidian-700/80 bg-obsidian-950/60">
                {SKILLS.map((sk) => {
                  const isProf = sheet.skill_proficiencies.includes(sk.id);
                  const mod = computeSkillModifier(sheet, sk.id);
                  return (
                    <div
                      key={sk.id}
                      className="flex items-center justify-between px-2.5 py-1.5 text-xs"
                    >
                      <div className="flex items-center gap-2">
                        <span
                          className={`h-2 w-2 rounded-full ${
                            isProf
                              ? 'bg-amber-400'
                              : 'border border-obsidian-600 bg-transparent'
                          }`}
                        />
                        <span className={isProf ? 'text-parchment-100 font-medium' : 'text-parchment-300'}>
                          {sk.label}
                        </span>
                        <span className="text-[10px] text-parchment-400">
                          ({ABILITY_SHORT[sk.ability]})
                        </span>
                      </div>
                      <span
                        className={`font-mono ${
                          isProf ? 'font-semibold text-amber-300' : 'text-parchment-300'
                        }`}
                      >
                        {formatMod(mod)}
                      </span>
                    </div>
                  );
                })}
              </div>
            </div>
          </>
        )}

        {tab === 'inventory' && (
          <>
            <div className="flex items-center justify-between rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2">
              <span className="inline-flex items-center gap-1.5 text-xs font-medium text-amber-200">
                <Coins className="h-4 w-4 text-amber-400" />
                Coin Purse
              </span>
              <span className="font-mono text-sm font-bold text-amber-300">
                {sheet.gold.toLocaleString()} gp
              </span>
            </div>

            {/* Equipped Modular Loadout Showcase */}
            {(() => {
              const eqWeapon = sheet.inventory.find((i) => i.id === sheet.equipped_weapon_id);
              const eqArmor = sheet.inventory.find((i) => i.id === sheet.equipped_armor_id);
              const eqShield = sheet.inventory.find((i) => i.id === sheet.equipped_shield_id);
              if (!eqWeapon && !eqArmor && !eqShield) return null;
              return (
                <div className="rounded-xl border border-obsidian-700/80 bg-obsidian-950/75 p-2.5 space-y-2">
                  <div className="flex items-center justify-between text-[10px] font-semibold uppercase tracking-wider text-parchment-400">
                    <span>Equipped Loadout</span>
                    <span className="text-parchment-400/80">Click item to inspect</span>
                  </div>
                  <div className="grid grid-cols-3 gap-2">
                    {[
                      { slot: 'Weapon', item: eqWeapon },
                      { slot: 'Armor', item: eqArmor },
                      { slot: 'Shield', item: eqShield },
                    ].map(({ slot, item }) => (
                      <div
                        key={slot}
                        className="flex flex-col items-center gap-1 rounded-lg border border-obsidian-800 bg-obsidian-900/70 p-2 text-center"
                      >
                        <span className="text-[9px] uppercase tracking-wider text-parchment-400">
                          {slot}
                        </span>
                        {item ? (
                          <button
                            type="button"
                            onClick={() => setInspectedItem(item)}
                            className="group flex flex-col items-center gap-1 focus:outline-none"
                          >
                            <ItemRenderer
                              item={item}
                              size="md"
                              equipped
                              className="transition-transform group-hover:scale-105"
                            />
                            <span className="line-clamp-1 text-[10px] font-medium text-parchment-200 group-hover:text-amber-200">
                              {item.name}
                            </span>
                          </button>
                        ) : (
                          <div className="flex h-16 w-16 items-center justify-center rounded-xl border border-dashed border-obsidian-700 text-[10px] text-parchment-400/60">
                            Empty
                          </div>
                        )}
                      </div>
                    ))}
                  </div>
                </div>
              );
            })()}

            {sheet.inventory.length === 0 ? (
              <p className="rounded-lg border border-dashed border-obsidian-700 p-4 text-center text-xs text-parchment-400">
                Your pack is currently empty.
              </p>
            ) : (
              <div className="space-y-2">
                {sheet.inventory.map((item) => (
                  <InventoryItemCard
                    key={item.id}
                    item={item}
                    equipped={
                      item.id === sheet.equipped_weapon_id ||
                      item.id === sheet.equipped_armor_id ||
                      item.id === sheet.equipped_shield_id
                    }
                    onInspect={() => setInspectedItem(item)}
                  />
                ))}
              </div>
            )}
          </>
        )}

        {tab === 'codex' && (
          <>
            {/* Quests Summary */}
            <div className="rounded-lg border border-obsidian-700 bg-obsidian-950/70 p-2.5 space-y-2">
              <h4 className="text-[11px] font-semibold uppercase tracking-wider text-amber-300">
                Quests
              </h4>
              {campaign.active_quests.length === 0 && campaign.completed_quests.length === 0 ? (
                <p className="text-xs text-parchment-400">No quests recorded yet.</p>
              ) : (
                <ul className="space-y-1 text-xs">
                  {campaign.active_quests.map((q) => (
                    <li key={q} className="flex items-start gap-1.5 text-parchment-100">
                      <span className="mt-1 h-1.5 w-1.5 rounded-full bg-amber-400 shrink-0" />
                      <span>{q}</span>
                    </li>
                  ))}
                  {campaign.completed_quests.map((q) => (
                    <li
                      key={q}
                      className="flex items-start gap-1.5 text-parchment-400 line-through"
                    >
                      <CheckCircle2 className="mt-0.5 h-3 w-3 text-emerald-400 shrink-0" />
                      <span>{q}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>

            {/* Codex Search + Filter + Add */}
            <div className="space-y-2">
              <div className="flex items-center gap-1.5">
                <div className="relative flex-1">
                  <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-parchment-400" />
                  <input
                    type="text"
                    value={codexSearch}
                    onChange={(e) => setCodexSearch(e.target.value)}
                    placeholder="Filter codex..."
                    className="w-full rounded-lg border border-obsidian-700 bg-obsidian-950 py-1.5 pl-8 pr-2.5 text-xs text-parchment-100 placeholder:text-parchment-400 focus:border-amber-500 focus:outline-none"
                  />
                </div>
                {!isGuest && (
                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      onClick={() => setPortraitTarget('new')}
                      title="Create NPC Portrait"
                      className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2 py-1.5 text-xs font-medium text-amber-200 hover:bg-amber-500/25"
                    >
                      <ImagePlus className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => setAddingCodex((v) => !v)}
                      className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2.5 py-1.5 text-xs font-medium text-amber-200 hover:bg-amber-500/25"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      Add
                    </button>
                  </div>
                )}
              </div>

              <div className="flex flex-wrap gap-1">
                <button
                  type="button"
                  onClick={() => setCodexCategory('all')}
                  className={`rounded-full px-2 py-0.5 text-[11px] ${
                    codexCategory === 'all'
                      ? 'bg-amber-500/20 text-amber-200'
                      : 'bg-obsidian-800 text-parchment-400 hover:text-parchment-200'
                  }`}
                >
                  All
                </button>
                {CODEX_CATEGORIES.map((cat) => (
                  <button
                    key={cat}
                    type="button"
                    onClick={() => setCodexCategory(cat)}
                    className={`rounded-full px-2 py-0.5 text-[11px] ${
                      codexCategory === cat
                        ? 'bg-amber-500/20 text-amber-200'
                        : 'bg-obsidian-800 text-parchment-400 hover:text-parchment-200'
                    }`}
                  >
                    {formatSnakeLabel(cat)}
                  </button>
                ))}
              </div>

              {addingCodex && (
                <form
                  onSubmit={handleAddCodex}
                  className="space-y-2 rounded-lg border border-amber-500/30 bg-obsidian-950 p-2.5"
                >
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={newCodexName}
                      onChange={(e) => setNewCodexName(e.target.value)}
                      placeholder="Entry title (e.g., Captain Vale)"
                      className="flex-1 rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-xs text-parchment-100 focus:border-amber-500 focus:outline-none"
                      required
                    />
                    <select
                      value={newCodexCategory}
                      onChange={(e) => setNewCodexCategory(e.target.value as CodexCategory)}
                      className="rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-xs text-parchment-100"
                    >
                      {CODEX_CATEGORIES.map((cat) => (
                        <option key={cat} value={cat}>
                          {formatSnakeLabel(cat)}
                        </option>
                      ))}
                    </select>
                  </div>
                  <textarea
                    rows={2}
                    value={newCodexSummary}
                    onChange={(e) => setNewCodexSummary(e.target.value)}
                    placeholder="Concise lore notes..."
                    className="w-full rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-xs text-parchment-100 focus:border-amber-500 focus:outline-none"
                    required
                  />
                  <div className="flex justify-end gap-2">
                    <button
                      type="button"
                      onClick={() => setAddingCodex(false)}
                      className="rounded px-2 py-1 text-xs text-parchment-400 hover:text-parchment-200"
                    >
                      Cancel
                    </button>
                    <button
                      type="submit"
                      disabled={savingCodex}
                      className="rounded bg-amber-500 px-2.5 py-1 text-xs font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
                    >
                      {savingCodex ? 'Saving...' : 'Save Entry'}
                    </button>
                  </div>
                </form>
              )}

              <div className="space-y-2">
                {filteredCodex.length === 0 ? (
                  <p className="rounded-lg border border-dashed border-obsidian-700 p-4 text-center text-xs text-parchment-400">
                    No matching codex entries.
                  </p>
                ) : (
                  filteredCodex.map((entry) => {
                    const portraitPath =
                      typeof entry.metadata?.portrait_path === 'string'
                        ? entry.metadata.portrait_path
                        : null;
                    const frameShape: TokenFrameShape =
                      entry.metadata?.token_frame === 'hex' ? 'hex' : 'circle';
                    return (
                      <div
                        key={entry.id}
                        className="rounded-lg border border-obsidian-700/80 bg-obsidian-950/60 p-2.5"
                      >
                        <div className="flex items-start gap-2.5">
                          {(portraitPath || entry.category === 'npc') && (
                            <NpcTokenPortrait
                              src={portraitPath}
                              name={entry.name}
                              shape={frameShape}
                              size={38}
                            />
                          )}
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center justify-between gap-2">
                              <span className="truncate text-xs font-semibold text-parchment-100">
                                {entry.name}
                              </span>
                              <div className="flex items-center gap-1 shrink-0">
                                {!isGuest && entry.category === 'npc' && (
                                  <button
                                    type="button"
                                    onClick={() => setPortraitTarget(entry)}
                                    title="Generate NPC portrait cutout"
                                    className="rounded border border-obsidian-700 bg-obsidian-900 p-0.5 text-parchment-300 hover:border-amber-500/40 hover:text-amber-200"
                                  >
                                    <ImagePlus className="h-3 w-3" />
                                  </button>
                                )}
                                <span className="rounded bg-obsidian-800 px-1.5 py-0.5 text-[10px] uppercase tracking-wider text-parchment-300">
                                  {entry.category}
                                </span>
                              </div>
                            </div>
                            <p className="mt-1 text-xs leading-relaxed text-parchment-300">
                              {entry.summary}
                            </p>
                            <div className="mt-1.5 text-[10px] text-parchment-400">
                              Turn {entry.first_seen_turn} → {entry.last_updated_turn} ·{' '}
                              {entry.status}
                            </div>
                          </div>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>
            </div>
          </>
        )}
      </div>

      {inspectedItem && (
        <ItemInspectModal
          item={inspectedItem}
          equipped={
            inspectedItem.id === sheet.equipped_weapon_id ||
            inspectedItem.id === sheet.equipped_armor_id ||
            inspectedItem.id === sheet.equipped_shield_id
          }
          onClose={() => setInspectedItem(null)}
        />
      )}

      {portraitTarget && (
        <NpcCreatorModal
          targetId={
            portraitTarget === 'new' ? `codex_npc_${Date.now().toString(36)}` : portraitTarget.id
          }
          initialName={portraitTarget === 'new' ? '' : portraitTarget.name}
          initialDescription={portraitTarget === 'new' ? '' : portraitTarget.summary}
          initialRole="npc"
          initialFrame={
            portraitTarget !== 'new' && portraitTarget.metadata?.token_frame === 'hex'
              ? 'hex'
              : 'circle'
          }
          onSave={handleSavePortrait}
          onClose={() => setPortraitTarget(null)}
        />
      )}
    </aside>
  );
}

function InventoryItemCard({
  item,
  equipped,
  onInspect,
}: {
  item: Item;
  equipped: boolean;
  onInspect: () => void;
}) {
  const rarityClass = (RARITY_SHADERS[item.visual.rarity] ?? RARITY_SHADERS.common).badgeClass;
  const elemPill = (ELEMENTAL_SHADERS[item.visual.elemental] ?? ELEMENTAL_SHADERS.none).pillClass;

  let statLine = 'Adventuring Gear';
  if (item.kind.type === 'weapon') {
    const d = item.kind.damage;
    statLine = `${d.count}${d.die}${d.modifier ? formatMod(d.modifier) : ''}${
      item.kind.magic_bonus ? ` (+${item.kind.magic_bonus})` : ''
    }${item.kind.finesse ? ' · Finesse' : ''}${item.kind.ranged ? ' · Ranged' : ''}`;
  } else if (item.kind.type === 'armor') {
    statLine =
      item.kind.category === 'shield'
        ? `+${item.kind.base_ac + item.kind.magic_bonus} AC Shield`
        : `AC ${item.kind.base_ac}${item.kind.magic_bonus ? ` (+${item.kind.magic_bonus})` : ''} · ${formatSnakeLabel(item.kind.category)}`;
  } else if (item.kind.type === 'consumable') {
    statLine = `Consumable (${item.kind.charges}×)${
      item.kind.heal_dice
        ? ` · Heals ${item.kind.heal_dice.count}${item.kind.heal_dice.die}+${item.kind.heal_dice.modifier}`
        : ''
    }`;
  }

  return (
    <button
      type="button"
      onClick={onInspect}
      className="w-full rounded-lg border border-obsidian-700/80 bg-obsidian-950/70 p-2.5 text-left transition hover:border-amber-500/45 hover:bg-obsidian-900/90"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2.5 min-w-0">
          <ItemRenderer item={item} size="sm" equipped={equipped} />
          <div className="min-w-0">
            <div className="flex items-center gap-1.5">
              <span className="truncate text-xs font-semibold text-parchment-100">
                {item.name}
              </span>
              {equipped && (
                <span className="rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
                  Equipped
                </span>
              )}
            </div>
            <div className="text-[11px] text-parchment-400">{statLine}</div>
          </div>
        </div>
        <span className={`shrink-0 rounded border px-1.5 py-0.5 text-[10px] capitalize ${rarityClass}`}>
          {formatSnakeLabel(item.visual.rarity)}
        </span>
      </div>

      <div className="mt-2 flex flex-wrap items-center justify-between gap-1 text-[10px] text-parchment-400">
        <div className="flex items-center gap-1.5">
          <span>{formatSnakeLabel(item.visual.material)}</span>
          {item.visual.elemental !== 'none' && (
            <span className={`rounded px-1.5 py-0.5 ${elemPill}`}>
              {formatSnakeLabel(item.visual.elemental)}
            </span>
          )}
        </div>
        <span className="font-mono">
          {item.weight_lb} lb · {item.value_gp} gp
        </span>
      </div>
    </button>
  );
}
