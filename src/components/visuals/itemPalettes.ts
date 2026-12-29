import type {
  ElementalAffinity,
  ItemRarity,
  MaterialFinish,
} from '../../types/ipc';

export interface MaterialPalette {
  highlight: string;
  mid: string;
  shadow: string;
  edge: string;
  trimAccent: string;
}

export const MATERIAL_PALETTES: Record<MaterialFinish, MaterialPalette> = {
  iron: {
    highlight: '#8c95a3',
    mid: '#525965',
    shadow: '#272b33',
    edge: '#b4bcc9',
    trimAccent: '#6b7280',
  },
  steel: {
    highlight: '#e2e8f0',
    mid: '#94a3b8',
    shadow: '#3f4b5b',
    edge: '#f8fafc',
    trimAccent: '#cbd5e1',
  },
  silver: {
    highlight: '#ffffff',
    mid: '#cbd5e1',
    shadow: '#64748b',
    edge: '#f8fafc',
    trimAccent: '#e2e8f0',
  },
  obsidian: {
    highlight: '#6d4aff',
    mid: '#201833',
    shadow: '#09070f',
    edge: '#a78bfa',
    trimAccent: '#4c1d95',
  },
  mithral: {
    highlight: '#f0f9ff',
    mid: '#7dd3fc',
    shadow: '#1e4b6e',
    edge: '#e0f2fe',
    trimAccent: '#bae6fd',
  },
  gold: {
    highlight: '#fef9c3',
    mid: '#eab308',
    shadow: '#78470a',
    edge: '#fef08a',
    trimAccent: '#f59e0b',
  },
  bone: {
    highlight: '#faf6ea',
    mid: '#d6c8ad',
    shadow: '#6e604b',
    edge: '#fffdf7',
    trimAccent: '#a89678',
  },
  wood: {
    highlight: '#c28344',
    mid: '#7c4a1d',
    shadow: '#3a1f0b',
    edge: '#d99e5b',
    trimAccent: '#925924',
  },
  leather: {
    highlight: '#a66232',
    mid: '#6b3617',
    shadow: '#2d1407',
    edge: '#c47b47',
    trimAccent: '#8c4b23',
  },
};

export interface RarityShaderSpec {
  label: string;
  frameColor: string;
  bgInner: string;
  bgOuter: string;
  glowColor: string;
  glowOpacity: number;
  shimmer: boolean;
  borderClass: string;
  badgeClass: string;
}

export const RARITY_SHADERS: Record<ItemRarity, RarityShaderSpec> = {
  common: {
    label: 'Common',
    frameColor: '#4b455b',
    bgInner: '#211d2b',
    bgOuter: '#0f0d14',
    glowColor: '#94a3b8',
    glowOpacity: 0.08,
    shimmer: false,
    borderClass: 'border-obsidian-600/90',
    badgeClass: 'border-obsidian-600 text-parchment-300 bg-obsidian-800',
  },
  uncommon: {
    label: 'Uncommon',
    frameColor: '#10b981',
    bgInner: '#102922',
    bgOuter: '#0b1412',
    glowColor: '#34d399',
    glowOpacity: 0.28,
    shimmer: false,
    borderClass: 'border-emerald-500/55',
    badgeClass: 'border-emerald-500/40 text-emerald-300 bg-emerald-500/10',
  },
  rare: {
    label: 'Rare',
    frameColor: '#38bdf8',
    bgInner: '#0e2438',
    bgOuter: '#09111c',
    glowColor: '#38bdf8',
    glowOpacity: 0.42,
    shimmer: true,
    borderClass: 'border-sky-400/60',
    badgeClass: 'border-sky-500/40 text-sky-300 bg-sky-500/10',
  },
  very_rare: {
    label: 'Very Rare',
    frameColor: '#a855f7',
    bgInner: '#251238',
    bgOuter: '#100919',
    glowColor: '#c084fc',
    glowOpacity: 0.54,
    shimmer: true,
    borderClass: 'border-purple-400/65',
    badgeClass: 'border-purple-500/40 text-purple-300 bg-purple-500/10',
  },
  legendary: {
    label: 'Legendary',
    frameColor: '#f59e0b',
    bgInner: '#362109',
    bgOuter: '#160d06',
    glowColor: '#fbbf24',
    glowOpacity: 0.68,
    shimmer: true,
    borderClass: 'border-amber-400/80 shadow-[0_0_16px_rgba(245,158,11,0.28)]',
    badgeClass: 'border-amber-400/50 text-amber-300 bg-amber-500/15',
  },
};

export interface ElementalShaderSpec {
  primary: string;
  secondary: string;
  core: string;
  glowStrength: number;
  pillClass: string;
}

export const ELEMENTAL_SHADERS: Record<ElementalAffinity, ElementalShaderSpec> = {
  none: {
    primary: 'transparent',
    secondary: 'transparent',
    core: '#ffffff',
    glowStrength: 0,
    pillClass: 'bg-obsidian-800 text-parchment-400',
  },
  fire: {
    primary: '#f97316',
    secondary: '#ef4444',
    core: '#fef08a',
    glowStrength: 4.5,
    pillClass: 'bg-orange-500/15 text-orange-300 border border-orange-500/35',
  },
  frost: {
    primary: '#38bdf8',
    secondary: '#06b6d4',
    core: '#e0f2fe',
    glowStrength: 4.2,
    pillClass: 'bg-cyan-500/15 text-cyan-200 border border-cyan-500/35',
  },
  lightning: {
    primary: '#818cf8',
    secondary: '#38bdf8',
    core: '#f0f9ff',
    glowStrength: 5.0,
    pillClass: 'bg-indigo-500/20 text-indigo-200 border border-indigo-400/40',
  },
  necrotic: {
    primary: '#10b981',
    secondary: '#14532d',
    core: '#a7f3d0',
    glowStrength: 4.4,
    pillClass: 'bg-emerald-950/80 text-emerald-300 border border-emerald-500/40',
  },
  radiant: {
    primary: '#fbbf24',
    secondary: '#fef08a',
    core: '#ffffff',
    glowStrength: 4.8,
    pillClass: 'bg-amber-400/15 text-amber-200 border border-amber-400/40',
  },
  poison: {
    primary: '#84cc16',
    secondary: '#16a34a',
    core: '#ecfccb',
    glowStrength: 4.0,
    pillClass: 'bg-lime-500/15 text-lime-300 border border-lime-500/35',
  },
  arcane: {
    primary: '#c084fc',
    secondary: '#6366f1',
    core: '#f5d0fe',
    glowStrength: 4.6,
    pillClass: 'bg-purple-500/15 text-purple-200 border border-purple-400/40',
  },
};
