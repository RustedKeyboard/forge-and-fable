import type {
  Ability,
  AbilityScores,
  Biome,
  ChallengeRating,
  CharacterSheet,
  Class,
  CodexCategory,
  Condition,
  Difficulty,
  EntityKind,
  GameEvent,
  Item,
  Lighting,
  Mood,
  Skill,
  Species,
  Subclass,
  TimeOfDay,
  Weather,
} from '../types/ipc';

export const ABILITIES: Ability[] = [
  'strength',
  'dexterity',
  'constitution',
  'intelligence',
  'wisdom',
  'charisma',
];

export const ABILITY_SHORT: Record<Ability, string> = {
  strength: 'STR',
  dexterity: 'DEX',
  constitution: 'CON',
  intelligence: 'INT',
  wisdom: 'WIS',
  charisma: 'CHA',
};

export const ABILITY_LABEL: Record<Ability, string> = {
  strength: 'Strength',
  dexterity: 'Dexterity',
  constitution: 'Constitution',
  intelligence: 'Intelligence',
  wisdom: 'Wisdom',
  charisma: 'Charisma',
};

export const STANDARD_ARRAY = [15, 14, 13, 12, 10, 8] as const;
export const POINT_BUY_BUDGET = 27;

export const POINT_BUY_COSTS: Record<number, number> = {
  8: 0,
  9: 1,
  10: 2,
  11: 3,
  12: 4,
  13: 5,
  14: 7,
  15: 9,
};

export function pointBuySpent(scores: AbilityScores): number {
  return ABILITIES.reduce((sum, a) => sum + (POINT_BUY_COSTS[scores[a]] ?? 0), 0);
}

export function abilityModifier(score: number): number {
  return Math.floor((score - 10) / 2);
}

export function formatMod(mod: number): string {
  return mod >= 0 ? `+${mod}` : `${mod}`;
}

export function proficiencyBonus(level: number): number {
  return level >= 5 ? 3 : 2;
}

export const XP_THRESHOLDS: Record<number, number> = {
  1: 0,
  2: 300,
  3: 900,
  4: 2700,
  5: 6500,
};

export function nextLevelXp(level: number): number | null {
  if (level >= 5) return null;
  return XP_THRESHOLDS[level + 1] ?? null;
}

export function canCharacterLevelUp(sheet: CharacterSheet): boolean {
  const req = nextLevelXp(sheet.level);
  return req !== null && sheet.xp >= req;
}

export interface SpeciesInfo {
  id: Species;
  label: string;
  speedFt: number;
  summary: string;
}

export const SPECIES_LIST: SpeciesInfo[] = [
  { id: 'human', label: 'Human', speedFt: 30, summary: 'Versatile frontier folk, 30 ft speed.' },
  { id: 'elf', label: 'Elf', speedFt: 30, summary: 'Keen senses and fey grace, 30 ft speed.' },
  { id: 'dwarf', label: 'Dwarf', speedFt: 25, summary: 'Stout resilience of stone halls, 25 ft speed.' },
  { id: 'halfling', label: 'Halfling', speedFt: 25, summary: 'Nimble and lucky wanderers, 25 ft speed.' },
  { id: 'dragonborn', label: 'Dragonborn', speedFt: 30, summary: 'Draconic lineage and proud bearing, 30 ft speed.' },
  { id: 'gnome', label: 'Gnome', speedFt: 25, summary: 'Inventive minds and keen curiosity, 25 ft speed.' },
  { id: 'half_elf', label: 'Half-Elf', speedFt: 30, summary: 'Diplomatic bridge between realms, 30 ft speed.' },
  { id: 'half_orc', label: 'Half-Orc', speedFt: 30, summary: 'Relentless endurance in battle, 30 ft speed.' },
  { id: 'tiefling', label: 'Tiefling', speedFt: 30, summary: 'Infernal heritage and sharp resolve, 30 ft speed.' },
];

export interface ClassInfo {
  id: Class;
  label: string;
  hitDie: number;
  saves: [Ability, Ability];
  spellcasting: 'none' | 'full' | 'half' | 'pact';
  spellAbility: Ability | null;
  subclass: { id: Subclass; label: string };
  recommendedAbilities: Ability[];
  recommendedSkills: Skill[];
  summary: string;
}

export const CLASS_LIST: ClassInfo[] = [
  {
    id: 'barbarian',
    label: 'Barbarian',
    hitDie: 12,
    saves: ['strength', 'constitution'],
    spellcasting: 'none',
    spellAbility: null,
    subclass: { id: 'berserker', label: 'Path of the Berserker' },
    recommendedAbilities: ['strength', 'constitution', 'dexterity', 'wisdom', 'charisma', 'intelligence'],
    recommendedSkills: ['athletics', 'intimidation', 'survival'],
    summary: 'd12 Hit Die · Primal fury & Unarmored Defense (10 + DEX + CON).',
  },
  {
    id: 'bard',
    label: 'Bard',
    hitDie: 8,
    saves: ['dexterity', 'charisma'],
    spellcasting: 'full',
    spellAbility: 'charisma',
    subclass: { id: 'college_of_lore', label: 'College of Lore' },
    recommendedAbilities: ['charisma', 'dexterity', 'constitution', 'wisdom', 'intelligence', 'strength'],
    recommendedSkills: ['persuasion', 'performance', 'insight'],
    summary: 'd8 Hit Die · Full CHA caster, inspiration & lore.',
  },
  {
    id: 'cleric',
    label: 'Cleric',
    hitDie: 8,
    saves: ['wisdom', 'charisma'],
    spellcasting: 'full',
    spellAbility: 'wisdom',
    subclass: { id: 'life_domain', label: 'Life Domain' },
    recommendedAbilities: ['wisdom', 'constitution', 'strength', 'dexterity', 'charisma', 'intelligence'],
    recommendedSkills: ['medicine', 'insight', 'religion'],
    summary: 'd8 Hit Die · Full WIS divine caster & armored healer.',
  },
  {
    id: 'druid',
    label: 'Druid',
    hitDie: 8,
    saves: ['intelligence', 'wisdom'],
    spellcasting: 'full',
    spellAbility: 'wisdom',
    subclass: { id: 'circle_of_the_land', label: 'Circle of the Land' },
    recommendedAbilities: ['wisdom', 'constitution', 'dexterity', 'intelligence', 'charisma', 'strength'],
    recommendedSkills: ['nature', 'survival', 'perception'],
    summary: 'd8 Hit Die · Full WIS primal caster attuned to wilds.',
  },
  {
    id: 'fighter',
    label: 'Fighter',
    hitDie: 10,
    saves: ['strength', 'constitution'],
    spellcasting: 'none',
    spellAbility: null,
    subclass: { id: 'champion', label: 'Champion' },
    recommendedAbilities: ['strength', 'constitution', 'dexterity', 'wisdom', 'charisma', 'intelligence'],
    recommendedSkills: ['athletics', 'perception', 'intimidation'],
    summary: 'd10 Hit Die · Master of weapons, shields, and battlefield tactics.',
  },
  {
    id: 'monk',
    label: 'Monk',
    hitDie: 8,
    saves: ['strength', 'dexterity'],
    spellcasting: 'none',
    spellAbility: null,
    subclass: { id: 'way_of_the_open_hand', label: 'Way of the Open Hand' },
    recommendedAbilities: ['dexterity', 'wisdom', 'constitution', 'strength', 'intelligence', 'charisma'],
    recommendedSkills: ['acrobatics', 'stealth', 'insight'],
    summary: 'd8 Hit Die · Disciplined strikes & Unarmored Defense (10 + DEX + WIS).',
  },
  {
    id: 'paladin',
    label: 'Paladin',
    hitDie: 10,
    saves: ['wisdom', 'charisma'],
    spellcasting: 'half',
    spellAbility: 'charisma',
    subclass: { id: 'oath_of_devotion', label: 'Oath of Devotion' },
    recommendedAbilities: ['strength', 'charisma', 'constitution', 'wisdom', 'dexterity', 'intelligence'],
    recommendedSkills: ['athletics', 'persuasion', 'insight'],
    summary: 'd10 Hit Die · Armored vanguard & half CHA divine caster (L2+).',
  },
  {
    id: 'ranger',
    label: 'Ranger',
    hitDie: 10,
    saves: ['strength', 'dexterity'],
    spellcasting: 'half',
    spellAbility: 'wisdom',
    subclass: { id: 'hunter', label: 'Hunter' },
    recommendedAbilities: ['dexterity', 'wisdom', 'constitution', 'strength', 'intelligence', 'charisma'],
    recommendedSkills: ['perception', 'stealth', 'survival'],
    summary: 'd10 Hit Die · Frontier tracker, bowman & half WIS caster (L2+).',
  },
  {
    id: 'rogue',
    label: 'Rogue',
    hitDie: 8,
    saves: ['dexterity', 'intelligence'],
    spellcasting: 'none',
    spellAbility: null,
    subclass: { id: 'thief', label: 'Thief' },
    recommendedAbilities: ['dexterity', 'constitution', 'intelligence', 'wisdom', 'charisma', 'strength'],
    recommendedSkills: ['stealth', 'sleight_of_hand', 'perception', 'investigation'],
    summary: 'd8 Hit Die · Precision strikes, stealth, and trap mastery.',
  },
  {
    id: 'sorcerer',
    label: 'Sorcerer',
    hitDie: 6,
    saves: ['constitution', 'charisma'],
    spellcasting: 'full',
    spellAbility: 'charisma',
    subclass: { id: 'draconic_bloodline', label: 'Draconic Bloodline' },
    recommendedAbilities: ['charisma', 'constitution', 'dexterity', 'wisdom', 'intelligence', 'strength'],
    recommendedSkills: ['arcana', 'persuasion', 'deception'],
    summary: 'd6 Hit Die · Innate CHA arcane bloodline caster.',
  },
  {
    id: 'warlock',
    label: 'Warlock',
    hitDie: 8,
    saves: ['wisdom', 'charisma'],
    spellcasting: 'pact',
    spellAbility: 'charisma',
    subclass: { id: 'the_fiend', label: 'The Fiend' },
    recommendedAbilities: ['charisma', 'constitution', 'dexterity', 'wisdom', 'intelligence', 'strength'],
    recommendedSkills: ['arcana', 'deception', 'intimidation'],
    summary: 'd8 Hit Die · Pact Magic CHA caster recovering slots on Short Rest.',
  },
  {
    id: 'wizard',
    label: 'Wizard',
    hitDie: 6,
    saves: ['intelligence', 'wisdom'],
    spellcasting: 'full',
    spellAbility: 'intelligence',
    subclass: { id: 'school_of_evocation', label: 'School of Evocation' },
    recommendedAbilities: ['intelligence', 'constitution', 'dexterity', 'wisdom', 'charisma', 'strength'],
    recommendedSkills: ['arcana', 'history', 'investigation'],
    summary: 'd6 Hit Die · Scholarly INT arcane spellcaster.',
  },
];

export function getClassInfo(cls: Class): ClassInfo {
  return CLASS_LIST.find((c) => c.id === cls) ?? CLASS_LIST[4];
}

export function getSpeciesInfo(sp: Species): SpeciesInfo {
  return SPECIES_LIST.find((s) => s.id === sp) ?? SPECIES_LIST[0];
}

export const SKILLS: Array<{ id: Skill; label: string; ability: Ability }> = [
  { id: 'acrobatics', label: 'Acrobatics', ability: 'dexterity' },
  { id: 'animal_handling', label: 'Animal Handling', ability: 'wisdom' },
  { id: 'arcana', label: 'Arcana', ability: 'intelligence' },
  { id: 'athletics', label: 'Athletics', ability: 'strength' },
  { id: 'deception', label: 'Deception', ability: 'charisma' },
  { id: 'history', label: 'History', ability: 'intelligence' },
  { id: 'insight', label: 'Insight', ability: 'wisdom' },
  { id: 'intimidation', label: 'Intimidation', ability: 'charisma' },
  { id: 'investigation', label: 'Investigation', ability: 'intelligence' },
  { id: 'medicine', label: 'Medicine', ability: 'wisdom' },
  { id: 'nature', label: 'Nature', ability: 'intelligence' },
  { id: 'perception', label: 'Perception', ability: 'wisdom' },
  { id: 'performance', label: 'Performance', ability: 'charisma' },
  { id: 'persuasion', label: 'Persuasion', ability: 'charisma' },
  { id: 'religion', label: 'Religion', ability: 'intelligence' },
  { id: 'sleight_of_hand', label: 'Sleight of Hand', ability: 'dexterity' },
  { id: 'stealth', label: 'Stealth', ability: 'dexterity' },
  { id: 'survival', label: 'Survival', ability: 'wisdom' },
];

export const BACKGROUNDS = [
  'Soldier',
  'Acolyte',
  'Folk Hero',
  'Sage',
  'Criminal',
  'Outlander',
  'Noble',
  'Guild Artisan',
  'Urchin',
  'Hermit',
];

export interface DifficultyInfo {
  id: Difficulty;
  label: string;
  tagline: string;
  enemyHpMult: string;
  enemyDmgMult: string;
  dcOffset: string;
  ironmanLocked: boolean;
}

export const DIFFICULTIES: DifficultyInfo[] = [
  {
    id: 'story',
    label: 'Story',
    tagline: 'Forgiving pacing, generous loot & rest recovery.',
    enemyHpMult: '0.75×',
    enemyDmgMult: '0.75×',
    dcOffset: '-2 DC',
    ironmanLocked: false,
  },
  {
    id: 'adventurer',
    label: 'Adventurer',
    tagline: 'Authentic 5e SRD stakes; fair tactical balance.',
    enemyHpMult: '1.0×',
    enemyDmgMult: '1.0×',
    dcOffset: '+0 DC',
    ironmanLocked: false,
  },
  {
    id: 'heroic',
    label: 'Heroic',
    tagline: 'Deadlier foes and sharper DCs for veteran parties.',
    enemyHpMult: '1.25×',
    enemyDmgMult: '1.25×',
    dcOffset: '+1 DC',
    ironmanLocked: false,
  },
  {
    id: 'ironman',
    label: 'Ironman',
    tagline: 'Permadeath active. Rewind & Regenerate permanently locked.',
    enemyHpMult: '1.25×',
    enemyDmgMult: '1.25×',
    dcOffset: '+1 DC',
    ironmanLocked: true,
  },
];

export const CONDITION_INFO: Record<
  Condition,
  { label: string; color: string; rule: string }
> = {
  prone: {
    label: 'Prone',
    color: 'bg-amber-500/20 text-amber-300 border-amber-500/40',
    rule: 'Disadvantage on attacks; melee foes within 5 ft have advantage. Standing costs half movement.',
  },
  poisoned: {
    label: 'Poisoned',
    color: 'bg-emerald-500/20 text-emerald-300 border-emerald-500/40',
    rule: 'Disadvantage on attack rolls and ability checks.',
  },
  stunned: {
    label: 'Stunned',
    color: 'bg-purple-500/20 text-purple-300 border-purple-500/40',
    rule: 'Incapacitated (no actions/reactions), auto-fails STR/DEX saves, attacks against have advantage.',
  },
  concentrating: {
    label: 'Concentrating',
    color: 'bg-sky-500/20 text-sky-300 border-sky-500/40',
    rule: 'Taking damage triggers a CON save (DC max(10, floor(damage / 2))).',
  },
  unconscious: {
    label: 'Unconscious',
    color: 'bg-red-500/25 text-red-300 border-red-500/50',
    rule: 'Incapacitated, 0 ft speed, auto-fails STR/DEX saves, rolling death saves at 0 HP.',
  },
};

export const BIOMES: Biome[] = [
  'tavern',
  'village',
  'forest',
  'dungeon',
  'cavern',
  'ruins',
  'swamp',
  'mountain',
  'plains',
  'castle',
  'crypt',
  'coast',
];

export const TIMES_OF_DAY: TimeOfDay[] = ['dawn', 'day', 'sunset', 'night'];
export const WEATHERS: Weather[] = ['clear', 'fog', 'rain', 'storm', 'snow', 'embers', 'dust'];
export const LIGHTINGS: Lighting[] = [
  'daylight',
  'torchlight_flicker',
  'moonlight',
  'arcane_glow',
  'pitch_dark',
];
export const MOODS: Mood[] = ['calm', 'mysterious', 'tense', 'combat', 'triumphant', 'grim'];

export const CODEX_CATEGORIES: CodexCategory[] = [
  'npc',
  'location',
  'faction',
  'quest',
  'lore',
  'item',
  'monster',
];

export const ENTITY_KINDS: EntityKind[] = ['monster', 'npc', 'boss', 'companion'];

export interface CrInfo {
  id: ChallengeRating;
  label: string;
  xp: number;
  ac: [number, number];
  hp: [number, number];
  atk: [number, number];
  dpr: [number, number];
  dc: [number, number];
}

export const CR_LIST: CrInfo[] = [
  { id: 'cr0', label: 'CR 0', xp: 10, ac: [10, 13], hp: [1, 6], atk: [0, 3], dpr: [0, 2], dc: [10, 13] },
  { id: 'cr1_8', label: 'CR 1/8', xp: 25, ac: [11, 13], hp: [7, 35], atk: [2, 4], dpr: [2, 4], dc: [10, 13] },
  { id: 'cr1_4', label: 'CR 1/4', xp: 50, ac: [11, 14], hp: [15, 49], atk: [2, 4], dpr: [4, 6], dc: [11, 13] },
  { id: 'cr1_2', label: 'CR 1/2', xp: 100, ac: [12, 14], hp: [25, 70], atk: [3, 5], dpr: [6, 9], dc: [11, 13] },
  { id: 'cr1', label: 'CR 1', xp: 200, ac: [12, 15], hp: [35, 85], atk: [3, 5], dpr: [9, 14], dc: [12, 13] },
  { id: 'cr2', label: 'CR 2', xp: 450, ac: [12, 15], hp: [55, 100], atk: [3, 5], dpr: [15, 20], dc: [12, 14] },
  { id: 'cr3', label: 'CR 3', xp: 700, ac: [13, 16], hp: [70, 115], atk: [4, 6], dpr: [21, 26], dc: [12, 14] },
  { id: 'cr4', label: 'CR 4', xp: 1100, ac: [13, 16], hp: [85, 130], atk: [4, 6], dpr: [27, 32], dc: [13, 15] },
  { id: 'cr5', label: 'CR 5', xp: 1800, ac: [14, 17], hp: [100, 145], atk: [5, 7], dpr: [33, 38], dc: [13, 15] },
  { id: 'cr6', label: 'CR 6', xp: 2300, ac: [14, 17], hp: [115, 160], atk: [5, 7], dpr: [39, 44], dc: [14, 16] },
  { id: 'cr7', label: 'CR 7', xp: 2900, ac: [15, 17], hp: [130, 175], atk: [6, 8], dpr: [45, 50], dc: [14, 16] },
  { id: 'cr8', label: 'CR 8', xp: 3900, ac: [15, 18], hp: [145, 190], atk: [6, 8], dpr: [51, 56], dc: [15, 17] },
  { id: 'cr9', label: 'CR 9', xp: 5000, ac: [15, 18], hp: [160, 205], atk: [6, 8], dpr: [57, 62], dc: [15, 17] },
  { id: 'cr10', label: 'CR 10', xp: 5900, ac: [16, 19], hp: [175, 220], atk: [7, 9], dpr: [63, 68], dc: [16, 18] },
];

export function crLabel(cr: ChallengeRating): string {
  return CR_LIST.find((c) => c.id === cr)?.label ?? cr.toUpperCase();
}

export function formatSnakeLabel(raw: string): string {
  return raw
    .split('_')
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(' ');
}

/** Computes authoritative 5e SRD AC matching `rpg_core::CharacterSheet::armor_class()`. */
export function computeArmorClass(sheet: Pick<
  CharacterSheet,
  'abilities' | 'class' | 'inventory' | 'equipped_armor_id' | 'equipped_shield_id'
>): number {
  const dexMod = abilityModifier(sheet.abilities.dexterity);
  const armorItem = sheet.equipped_armor_id
    ? sheet.inventory.find((i) => i.id === sheet.equipped_armor_id)
    : undefined;
  const shieldItem = sheet.equipped_shield_id
    ? sheet.inventory.find((i) => i.id === sheet.equipped_shield_id)
    : undefined;

  const armor =
    armorItem && armorItem.kind.type === 'armor' && armorItem.kind.category !== 'shield'
      ? armorItem.kind
      : null;
  const shield =
    shieldItem && shieldItem.kind.type === 'armor' && shieldItem.kind.category === 'shield'
      ? shieldItem.kind
      : null;

  let baseAc: number;
  if (armor) {
    const dexPart =
      armor.category === 'light'
        ? dexMod
        : armor.category === 'medium'
          ? Math.min(dexMod, 2)
          : 0;
    baseAc = armor.base_ac + dexPart + armor.magic_bonus;
  } else {
    const standard = 10 + dexMod;
    if (sheet.class === 'barbarian') {
      baseAc = Math.max(standard, 10 + dexMod + abilityModifier(sheet.abilities.constitution));
    } else if (sheet.class === 'monk' && !shield) {
      baseAc = Math.max(standard, 10 + dexMod + abilityModifier(sheet.abilities.wisdom));
    } else {
      baseAc = standard;
    }
  }

  const shieldBonus = shield ? shield.base_ac + shield.magic_bonus : 0;
  return Math.max(1, Math.min(35, baseAc + shieldBonus));
}

export function computeSkillModifier(sheet: CharacterSheet, skill: Skill): number {
  const meta = SKILLS.find((s) => s.id === skill);
  const base = meta ? abilityModifier(sheet.abilities[meta.ability]) : 0;
  return sheet.skill_proficiencies.includes(skill)
    ? base + proficiencyBonus(sheet.level)
    : base;
}

export function computeSaveModifier(sheet: CharacterSheet, ability: Ability): number {
  const base = abilityModifier(sheet.abilities[ability]);
  return sheet.save_proficiencies.includes(ability)
    ? base + proficiencyBonus(sheet.level)
    : base;
}

export function computeSpellSaveDc(sheet: CharacterSheet): number | null {
  const info = getClassInfo(sheet.class);
  if (!info.spellAbility) return null;
  return 8 + proficiencyBonus(sheet.level) + abilityModifier(sheet.abilities[info.spellAbility]);
}

export function computeSpellAttackBonus(sheet: CharacterSheet): number | null {
  const info = getClassInfo(sheet.class);
  if (!info.spellAbility) return null;
  return proficiencyBonus(sheet.level) + abilityModifier(sheet.abilities[info.spellAbility]);
}

/** Client-side filter matching `rpg_core::active_timeline()` so rewound branches stay hidden. */
export function resolveActiveTimeline(events: GameEvent[]): GameEvent[] {
  const active: GameEvent[] = [];
  for (const ev of events) {
    if (ev.payload.type === 'turn_rewound') {
      const targetSeq = ev.payload.restored_to_seq;
      while (active.length > 0 && active[active.length - 1].seq > targetSeq) {
        active.pop();
      }
    } else {
      active.push(ev);
    }
  }
  return active;
}

export interface StarterPack {
  items: Item[];
  equippedWeaponId: string | null;
  equippedArmorId: string | null;
  equippedShieldId: string | null;
}

/** Curated 5e SRD Level-1 starting gear packs with full ItemVisualSpec metadata. */
export function starterPackForClass(cls: Class): StarterPack {
  const healingPotion: Item = {
    id: 'item_potion_healing',
    name: 'Potion of Healing',
    weight_lb: 0.5,
    value_gp: 50,
    kind: {
      type: 'consumable',
      heal_dice: { count: 2, die: 'd4', modifier: 2 },
      charges: 1,
    },
    visual: {
      rarity: 'common',
      material: 'gold',
      elemental: 'radiant',
      blade: null,
      guard: null,
      hilt: null,
      armor_trim: null,
    },
  };

  const torchPack: Item = {
    id: 'item_explorer_pack',
    name: "Explorer's Pack & Torches",
    weight_lb: 10,
    value_gp: 10,
    kind: { type: 'gear' },
    visual: {
      rarity: 'common',
      material: 'leather',
      elemental: 'none',
      blade: null,
      guard: null,
      hilt: null,
      armor_trim: null,
    },
  };

  switch (cls) {
    case 'fighter':
    case 'paladin': {
      const sword: Item = {
        id: 'item_longsword',
        name: 'Steel Longsword',
        weight_lb: 3,
        value_gp: 15,
        kind: {
          type: 'weapon',
          category: 'martial_melee',
          damage: { count: 1, die: 'd8', modifier: 0 },
          finesse: false,
          ranged: false,
          versatile_damage: { count: 1, die: 'd10', modifier: 0 },
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'steel',
          elemental: 'none',
          blade: 'straight',
          guard: 'simple_cross',
          hilt: 'leather_wrapped',
          armor_trim: null,
        },
      };
      const mail: Item = {
        id: 'item_chain_mail',
        name: 'Chain Mail',
        weight_lb: 55,
        value_gp: 75,
        kind: {
          type: 'armor',
          category: 'heavy',
          base_ac: 16,
          stealth_disadvantage: true,
          min_strength: 13,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'iron',
          elemental: 'none',
          blade: null,
          guard: null,
          hilt: null,
          armor_trim: 'plate_fluted',
        },
      };
      const shield: Item = {
        id: 'item_heater_shield',
        name: 'Heater Shield',
        weight_lb: 6,
        value_gp: 10,
        kind: {
          type: 'armor',
          category: 'shield',
          base_ac: 2,
          stealth_disadvantage: false,
          min_strength: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'steel',
          elemental: 'none',
          blade: null,
          guard: null,
          hilt: null,
          armor_trim: 'plain',
        },
      };
      return {
        items: [sword, mail, shield, healingPotion, torchPack],
        equippedWeaponId: sword.id,
        equippedArmorId: mail.id,
        equippedShieldId: shield.id,
      };
    }
    case 'barbarian': {
      const axe: Item = {
        id: 'item_greataxe',
        name: 'Frontier Greataxe',
        weight_lb: 7,
        value_gp: 30,
        kind: {
          type: 'weapon',
          category: 'martial_melee',
          damage: { count: 1, die: 'd12', modifier: 0 },
          finesse: false,
          ranged: false,
          versatile_damage: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'iron',
          elemental: 'none',
          blade: 'greataxe',
          guard: 'none',
          hilt: 'bone_grip',
          armor_trim: null,
        },
      };
      return {
        items: [axe, healingPotion, torchPack],
        equippedWeaponId: axe.id,
        equippedArmorId: null,
        equippedShieldId: null,
      };
    }
    case 'rogue':
    case 'bard': {
      const rapier: Item = {
        id: 'item_rapier',
        name: 'Balanced Rapier',
        weight_lb: 2,
        value_gp: 25,
        kind: {
          type: 'weapon',
          category: 'martial_melee',
          damage: { count: 1, die: 'd8', modifier: 0 },
          finesse: true,
          ranged: false,
          versatile_damage: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'steel',
          elemental: 'none',
          blade: 'straight',
          guard: 'basket',
          hilt: 'wire_bound',
          armor_trim: null,
        },
      };
      const leather: Item = {
        id: 'item_leather_armor',
        name: 'Supple Leather Armor',
        weight_lb: 10,
        value_gp: 10,
        kind: {
          type: 'armor',
          category: 'light',
          base_ac: 11,
          stealth_disadvantage: false,
          min_strength: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'leather',
          elemental: 'none',
          blade: null,
          guard: null,
          hilt: null,
          armor_trim: 'studded',
        },
      };
      return {
        items: [rapier, leather, healingPotion, torchPack],
        equippedWeaponId: rapier.id,
        equippedArmorId: leather.id,
        equippedShieldId: null,
      };
    }
    case 'ranger': {
      const longbow: Item = {
        id: 'item_longbow',
        name: 'Yew Longbow',
        weight_lb: 2,
        value_gp: 50,
        kind: {
          type: 'weapon',
          category: 'martial_ranged',
          damage: { count: 1, die: 'd8', modifier: 0 },
          finesse: false,
          ranged: true,
          versatile_damage: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'wood',
          elemental: 'none',
          blade: 'bow',
          guard: 'none',
          hilt: 'leather_wrapped',
          armor_trim: null,
        },
      };
      const scale: Item = {
        id: 'item_scale_mail',
        name: 'Ranger Scale Mail',
        weight_lb: 45,
        value_gp: 50,
        kind: {
          type: 'armor',
          category: 'medium',
          base_ac: 14,
          stealth_disadvantage: true,
          min_strength: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'steel',
          elemental: 'none',
          blade: null,
          guard: null,
          hilt: null,
          armor_trim: 'cloaked',
        },
      };
      return {
        items: [longbow, scale, healingPotion, torchPack],
        equippedWeaponId: longbow.id,
        equippedArmorId: scale.id,
        equippedShieldId: null,
      };
    }
    case 'cleric': {
      const mace: Item = {
        id: 'item_mace',
        name: 'Sanctified Warhammer',
        weight_lb: 4,
        value_gp: 15,
        kind: {
          type: 'weapon',
          category: 'simple_melee',
          damage: { count: 1, die: 'd6', modifier: 0 },
          finesse: false,
          ranged: false,
          versatile_damage: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'silver',
          elemental: 'radiant',
          blade: 'warhammer',
          guard: 'none',
          hilt: 'gilded',
          armor_trim: null,
        },
      };
      const scale: Item = {
        id: 'item_cleric_scale',
        name: 'Temple Scale Mail',
        weight_lb: 45,
        value_gp: 50,
        kind: {
          type: 'armor',
          category: 'medium',
          base_ac: 14,
          stealth_disadvantage: true,
          min_strength: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'steel',
          elemental: 'none',
          blade: null,
          guard: null,
          hilt: null,
          armor_trim: 'runic',
        },
      };
      const shield: Item = {
        id: 'item_cleric_shield',
        name: 'Emblem Shield',
        weight_lb: 6,
        value_gp: 10,
        kind: {
          type: 'armor',
          category: 'shield',
          base_ac: 2,
          stealth_disadvantage: false,
          min_strength: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'silver',
          elemental: 'none',
          blade: null,
          guard: null,
          hilt: null,
          armor_trim: 'runic',
        },
      };
      return {
        items: [mace, scale, shield, healingPotion, torchPack],
        equippedWeaponId: mace.id,
        equippedArmorId: scale.id,
        equippedShieldId: shield.id,
      };
    }
    case 'monk': {
      const spear: Item = {
        id: 'item_monk_spear',
        name: 'Ashwood Spear',
        weight_lb: 3,
        value_gp: 1,
        kind: {
          type: 'weapon',
          category: 'simple_melee',
          damage: { count: 1, die: 'd6', modifier: 0 },
          finesse: true,
          ranged: false,
          versatile_damage: { count: 1, die: 'd8', modifier: 0 },
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'wood',
          elemental: 'none',
          blade: 'spear',
          guard: 'none',
          hilt: 'leather_wrapped',
          armor_trim: null,
        },
      };
      return {
        items: [spear, healingPotion, torchPack],
        equippedWeaponId: spear.id,
        equippedArmorId: null,
        equippedShieldId: null,
      };
    }
    case 'druid': {
      const staff: Item = {
        id: 'item_druid_staff',
        name: 'Oaken Quarterstaff',
        weight_lb: 4,
        value_gp: 5,
        kind: {
          type: 'weapon',
          category: 'simple_melee',
          damage: { count: 1, die: 'd6', modifier: 0 },
          finesse: false,
          ranged: false,
          versatile_damage: { count: 1, die: 'd8', modifier: 0 },
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'wood',
          elemental: 'none',
          blade: 'staff',
          guard: 'none',
          hilt: 'runed_wood',
          armor_trim: null,
        },
      };
      const leather: Item = {
        id: 'item_druid_leather',
        name: 'Bark-Stitched Leather',
        weight_lb: 10,
        value_gp: 10,
        kind: {
          type: 'armor',
          category: 'light',
          base_ac: 11,
          stealth_disadvantage: false,
          min_strength: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'leather',
          elemental: 'none',
          blade: null,
          guard: null,
          hilt: null,
          armor_trim: 'cloaked',
        },
      };
      return {
        items: [staff, leather, healingPotion, torchPack],
        equippedWeaponId: staff.id,
        equippedArmorId: leather.id,
        equippedShieldId: null,
      };
    }
    default: {
      // Wizard, Sorcerer, Warlock
      const staff: Item = {
        id: 'item_arcane_staff',
        name: 'Runed Arcane Staff',
        weight_lb: 4,
        value_gp: 10,
        kind: {
          type: 'weapon',
          category: 'simple_melee',
          damage: { count: 1, die: 'd6', modifier: 0 },
          finesse: false,
          ranged: false,
          versatile_damage: { count: 1, die: 'd8', modifier: 0 },
          magic_bonus: 0,
        },
        visual: {
          rarity: 'uncommon',
          material: 'wood',
          elemental: 'arcane',
          blade: 'staff',
          guard: 'ring',
          hilt: 'runed_wood',
          armor_trim: null,
        },
      };
      const dagger: Item = {
        id: 'item_silver_dagger',
        name: 'Silvered Dagger',
        weight_lb: 1,
        value_gp: 12,
        kind: {
          type: 'weapon',
          category: 'simple_melee',
          damage: { count: 1, die: 'd4', modifier: 0 },
          finesse: true,
          ranged: false,
          versatile_damage: null,
          magic_bonus: 0,
        },
        visual: {
          rarity: 'common',
          material: 'silver',
          elemental: 'none',
          blade: 'dagger',
          guard: 'simple_cross',
          hilt: 'wire_bound',
          armor_trim: null,
        },
      };
      const items = [staff, dagger, healingPotion, torchPack];
      if (cls === 'warlock') {
        const leather: Item = {
          id: 'item_warlock_leather',
          name: 'Dusk Leather Armor',
          weight_lb: 10,
          value_gp: 10,
          kind: {
            type: 'armor',
            category: 'light',
            base_ac: 11,
            stealth_disadvantage: false,
            min_strength: null,
            magic_bonus: 0,
          },
          visual: {
            rarity: 'common',
            material: 'leather',
            elemental: 'none',
            blade: null,
            guard: null,
            hilt: null,
            armor_trim: 'runic',
          },
        };
        items.push(leather);
        return {
          items,
          equippedWeaponId: staff.id,
          equippedArmorId: leather.id,
          equippedShieldId: null,
        };
      }
      return {
        items,
        equippedWeaponId: staff.id,
        equippedArmorId: null,
        equippedShieldId: null,
      };
    }
  }
}

export function formatError(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object') {
    const obj = err as { code?: string; message?: string };
    if (obj.message && obj.code) return `[${obj.code}] ${obj.message}`;
    if (obj.message) return obj.message;
  }
  return 'An unexpected error occurred.';
}
