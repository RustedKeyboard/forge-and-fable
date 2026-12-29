import { useId } from 'react';
import type {
  ArmorCategory,
  ArmorTrim,
  BladeStyle,
  ElementalAffinity,
  GuardStyle,
  HiltStyle,
  Item,
} from '../../types/ipc';
import {
  ELEMENTAL_SHADERS,
  MATERIAL_PALETTES,
  RARITY_SHADERS,
} from './itemPalettes';

export type ItemRendererSize = 'xs' | 'sm' | 'md' | 'lg';

interface ItemRendererProps {
  item: Item;
  size?: ItemRendererSize;
  equipped?: boolean;
  className?: string;
}

const SIZE_CLASSES: Record<ItemRendererSize, string> = {
  xs: 'h-8 w-8 rounded-md',
  sm: 'h-11 w-11 rounded-lg',
  md: 'h-16 w-16 rounded-xl',
  lg: 'h-36 w-36 rounded-2xl',
};

/**
 * 100% offline layered modular SVG/Shader renderer for 5e SRD weapons, armor, shields,
 * consumables, and adventuring gear driven strictly by `ItemKind` + `ItemVisualSpec`.
 */
export function ItemRenderer({
  item,
  size = 'sm',
  equipped = false,
  className = '',
}: ItemRendererProps) {
  const uid = useId().replace(/:/g, '_');
  const { visual, kind } = item;

  const mat = MATERIAL_PALETTES[visual.material] ?? MATERIAL_PALETTES.steel;
  const rarity = RARITY_SHADERS[visual.rarity] ?? RARITY_SHADERS.common;
  const elem = ELEMENTAL_SHADERS[visual.elemental] ?? ELEMENTAL_SHADERS.none;

  const hasElemental = visual.elemental !== 'none';
  const magicBonus =
    kind.type === 'weapon' || kind.type === 'armor' ? kind.magic_bonus : 0;
  const showShimmer = rarity.shimmer || magicBonus > 0;

  const matGradId = `mat_${uid}`;
  const matVertId = `matv_${uid}`;
  const bgGradId = `bg_${uid}`;
  const elemGlowId = `eglow_${uid}`;
  const elemGradId = `egrad_${uid}`;
  const trimGradId = `trim_${uid}`;

  return (
    <div
      className={`relative shrink-0 overflow-hidden border bg-obsidian-950 select-none ${
        SIZE_CLASSES[size]
      } ${rarity.borderClass} ${equipped ? 'ring-1 ring-amber-400/70' : ''} ${className}`}
      title={`${item.name} (${rarity.label})`}
    >
      <svg
        viewBox="0 0 100 100"
        className="h-full w-full block"
        role="img"
        aria-label={item.name}
      >
        <defs>
          {/* Background rarity vignette */}
          <radialGradient id={bgGradId} cx="50%" cy="46%" r="62%">
            <stop offset="0%" stopColor={rarity.bgInner} />
            <stop offset="100%" stopColor={rarity.bgOuter} />
          </radialGradient>

          {/* Diagonal forged metallic/material gradient */}
          <linearGradient id={matGradId} x1="15%" y1="10%" x2="85%" y2="90%">
            <stop offset="0%" stopColor={mat.highlight} />
            <stop offset="48%" stopColor={mat.mid} />
            <stop offset="100%" stopColor={mat.shadow} />
          </linearGradient>

          {/* Vertical material specular gradient */}
          <linearGradient id={matVertId} x1="0%" y1="0%" x2="100%" y2="0%">
            <stop offset="0%" stopColor={mat.shadow} />
            <stop offset="35%" stopColor={mat.highlight} />
            <stop offset="65%" stopColor={mat.mid} />
            <stop offset="100%" stopColor={mat.shadow} />
          </linearGradient>

          {/* Ornate accent / trim metallic gradient */}
          <linearGradient id={trimGradId} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#fef08a" />
            <stop offset="50%" stopColor={mat.trimAccent} />
            <stop offset="100%" stopColor={mat.shadow} />
          </linearGradient>

          {/* Elemental aura gradient */}
          {hasElemental && (
            <radialGradient id={elemGradId} cx="50%" cy="45%" r="50%">
              <stop offset="0%" stopColor={elem.core} stopOpacity="0.85" />
              <stop offset="45%" stopColor={elem.primary} stopOpacity="0.55" />
              <stop offset="100%" stopColor={elem.secondary} stopOpacity="0" />
            </radialGradient>
          )}

          {/* SVG elemental glow filter shader */}
          {hasElemental && (
            <filter id={elemGlowId} x="-35%" y="-35%" width="170%" height="170%">
              <feGaussianBlur
                in="SourceGraphic"
                stdDeviation={elem.glowStrength}
                result="blur1"
              />
              <feColorMatrix
                in="blur1"
                type="matrix"
                values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 1.4 0"
                result="boost"
              />
              <feMerge>
                <feMergeNode in="boost" />
                <feMergeNode in="SourceGraphic" />
              </feMerge>
            </filter>
          )}
        </defs>

        {/* Layer 0: Background Plate & Etched Rarity Corner Brackets */}
        <rect x="0" y="0" width="100" height="100" fill={`url(#${bgGradId})`} />
        <circle
          cx="50"
          cy="50"
          r="38"
          fill={rarity.glowColor}
          opacity={rarity.glowOpacity}
        />

        {/* Subtle etched corner filigree for uncommon+ */}
        {visual.rarity !== 'common' && (
          <g stroke={rarity.frameColor} strokeWidth="1.2" opacity="0.55" fill="none">
            <path d="M8 18 L8 8 L18 8" />
            <path d="M82 8 L92 8 L92 18" />
            <path d="M8 82 L8 92 L18 92" />
            <path d="M82 92 L92 92 L92 82" />
          </g>
        )}

        {/* Layer 1: Elemental Under-Glow Shader */}
        {hasElemental && (
          <g className="ff-anim-elemental">
            <circle cx="50" cy="46" r="36" fill={`url(#${elemGradId})`} />
          </g>
        )}

        {/* Layer 2–4: Layered Modular Geometry */}
        <g filter={hasElemental ? `url(#${elemGlowId})` : undefined}>
          {kind.type === 'weapon' && (
            <WeaponAssembly
              blade={visual.blade ?? (kind.ranged ? 'bow' : 'straight')}
              guard={visual.guard ?? 'simple_cross'}
              hilt={visual.hilt ?? 'leather_wrapped'}
              matGrad={`url(#${matGradId})`}
              matVert={`url(#${matVertId})`}
              trimGrad={`url(#${trimGradId})`}
              edgeColor={mat.edge}
              shadowColor={mat.shadow}
              elementalColor={hasElemental ? elem.primary : null}
              elementalCore={hasElemental ? elem.core : null}
            />
          )}

          {kind.type === 'armor' && (
            <ArmorAssembly
              category={kind.category}
              trim={visual.armor_trim ?? 'plain'}
              matGrad={`url(#${matGradId})`}
              matVert={`url(#${matVertId})`}
              trimGrad={`url(#${trimGradId})`}
              edgeColor={mat.edge}
              shadowColor={mat.shadow}
              elementalColor={hasElemental ? elem.primary : null}
            />
          )}

          {kind.type === 'consumable' && (
            <ConsumableAssembly
              isHealing={Boolean(kind.heal_dice)}
              elementalColor={hasElemental ? elem.primary : null}
              elementalCore={hasElemental ? elem.core : null}
              edgeColor={mat.edge}
            />
          )}

          {kind.type === 'gear' && (
            <GearAssembly
              matGrad={`url(#${matGradId})`}
              edgeColor={mat.edge}
              shadowColor={mat.shadow}
            />
          )}
        </g>

        {/* Layer 5: Elemental Vector VFX Overlay */}
        {hasElemental && (
          <ElementalOverlay
            affinity={visual.elemental}
            primary={elem.primary}
            secondary={elem.secondary}
            core={elem.core}
          />
        )}
      </svg>

      {/* Enchantment / Rare+ Animated Metallic Sheen */}
      {showShimmer && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 overflow-hidden"
        >
          <div
            className="ff-anim-sheen h-full w-1/2"
            style={{
              background:
                'linear-gradient(90deg, transparent 0%, rgba(255,255,255,0.28) 50%, transparent 100%)',
            }}
          />
        </div>
      )}

      {/* Magic Bonus Pill (+1 / +2 / +3) */}
      {magicBonus > 0 && size !== 'xs' && (
        <span className="pointer-events-none absolute bottom-0.5 right-0.5 rounded bg-obsidian-950/90 px-1 py-px font-mono text-[9px] font-bold text-amber-300 border border-amber-400/50">
          +{magicBonus}
        </span>
      )}
    </div>
  );
}

/* ============================================================================
 * Layered Weapon Assembly (Hilt + Blade/Head + Guard)
 * Oriented diagonally (-40 deg) for classic RPG inventory silhouette clarity
 * ========================================================================== */

interface WeaponAssemblyProps {
  blade: BladeStyle;
  guard: GuardStyle;
  hilt: HiltStyle;
  matGrad: string;
  matVert: string;
  trimGrad: string;
  edgeColor: string;
  shadowColor: string;
  elementalColor: string | null;
  elementalCore: string | null;
}

function WeaponAssembly({
  blade,
  guard,
  hilt,
  matGrad,
  matVert,
  trimGrad,
  edgeColor,
  shadowColor,
  elementalColor,
  elementalCore,
}: WeaponAssemblyProps) {
  const isBow = blade === 'bow';
  const isPolearm = blade === 'spear' || blade === 'staff';
  const isHeavyHead = blade === 'greataxe' || blade === 'warhammer';

  return (
    <g transform={isBow ? 'translate(50 50) rotate(-18) translate(-50 -50)' : 'translate(50 50) rotate(42) translate(-50 -50)'}>
      {/* Layer 2: Hilt / Haft */}
      {!isBow && (
        <HiltPart
          style={hilt}
          isLongShaft={isPolearm || isHeavyHead}
          trimGrad={trimGrad}
          shadowColor={shadowColor}
          elementalColor={elementalColor}
        />
      )}

      {/* Layer 3: Blade / Weapon Head */}
      <BladePart
        style={blade}
        matGrad={matGrad}
        matVert={matVert}
        edgeColor={edgeColor}
        shadowColor={shadowColor}
        elementalColor={elementalColor}
        elementalCore={elementalCore}
      />

      {/* Layer 4: Guard (drawn over hilt-blade junction) */}
      {!isBow && !isHeavyHead && (
        <GuardPart
          style={guard}
          y={isPolearm ? 34 : 66}
          trimGrad={trimGrad}
          edgeColor={edgeColor}
          shadowColor={shadowColor}
          elementalColor={elementalColor}
        />
      )}
    </g>
  );
}

function HiltPart({
  style,
  isLongShaft,
  trimGrad,
  shadowColor,
  elementalColor,
}: {
  style: HiltStyle;
  isLongShaft: boolean;
  trimGrad: string;
  shadowColor: string;
  elementalColor: string | null;
}) {
  const topY = isLongShaft ? 26 : 66;
  const bottomY = isLongShaft ? 91 : 88;
  const height = bottomY - topY;

  const baseFill =
    style === 'leather_wrapped'
      ? '#6b3617'
      : style === 'wire_bound'
        ? '#475569'
        : style === 'bone_grip'
          ? '#e5dcc5'
          : style === 'runed_wood'
            ? '#713f12'
            : '#ca8a04';

  return (
    <g>
      {/* Shaft core */}
      <rect
        x="47.2"
        y={topY}
        width="5.6"
        height={height}
        rx="2"
        fill={baseFill}
        stroke={shadowColor}
        strokeWidth="1.1"
      />

      {/* Hilt texture details */}
      {style === 'leather_wrapped' && (
        <g stroke="#3a1807" strokeWidth="1.1" opacity="0.85">
          {Array.from({ length: isLongShaft ? 7 : 4 }).map((_, i) => {
            const y = topY + 4 + i * (isLongShaft ? 8.5 : 4.6);
            return <line key={i} x1="47.4" y1={y} x2="52.6" y2={y + 2.5} />;
          })}
        </g>
      )}

      {style === 'wire_bound' && (
        <g stroke="#cbd5e1" strokeWidth="0.9" opacity="0.9">
          {Array.from({ length: isLongShaft ? 9 : 5 }).map((_, i) => {
            const y = topY + 3 + i * (isLongShaft ? 6.5 : 3.5);
            return <line key={i} x1="47.3" y1={y} x2="52.7" y2={y} />;
          })}
        </g>
      )}

      {style === 'bone_grip' && (
        <g stroke="#928268" strokeWidth="1">
          <circle cx="48.4" cy={bottomY + 1} r="2.2" fill="#efe7d4" />
          <circle cx="51.6" cy={bottomY + 1} r="2.2" fill="#efe7d4" />
          <line x1="48" y1={topY + 5} x2="52" y2={topY + 7} />
          <line x1="48" y1={topY + 11} x2="52" y2={topY + 13} />
        </g>
      )}

      {style === 'runed_wood' && (
        <g
          stroke={elementalColor ?? '#f59e0b'}
          strokeWidth="1.1"
          fill="none"
          opacity="0.9"
        >
          <path d={`M48.5 ${topY + 5} L51.5 ${topY + 8} L48.5 ${topY + 11}`} />
          <path d={`M51.5 ${topY + 14} L48.5 ${topY + 17} L51.5 ${topY + 20}`} />
        </g>
      )}

      {style === 'gilded' && (
        <g stroke="#fef08a" strokeWidth="0.9" opacity="0.95">
          <line x1="49" y1={topY + 2} x2="49" y2={bottomY - 2} />
          <line x1="51" y1={topY + 2} x2="51" y2={bottomY - 2} />
        </g>
      )}

      {/* Pommel */}
      {style !== 'bone_grip' && (
        <g>
          <polygon
            points={`50,${bottomY + 5.5} 54.5,${bottomY + 1.2} 50,${bottomY - 2.5} 45.5,${bottomY + 1.2}`}
            fill={style === 'gilded' ? '#f59e0b' : trimGrad}
            stroke={shadowColor}
            strokeWidth="1.1"
          />
          {style === 'gilded' && (
            <circle
              cx="50"
              cy={bottomY + 1.2}
              r="1.6"
              fill={elementalColor ?? '#ef4444'}
            />
          )}
        </g>
      )}
    </g>
  );
}

function BladePart({
  style,
  matGrad,
  matVert,
  edgeColor,
  shadowColor,
  elementalColor,
  elementalCore,
}: {
  style: BladeStyle;
  matGrad: string;
  matVert: string;
  edgeColor: string;
  shadowColor: string;
  elementalColor: string | null;
  elementalCore: string | null;
}) {
  switch (style) {
    case 'straight':
      return (
        <g>
          <path
            d="M50 8 L55.5 21 L54.5 66 L45.5 66 L44.5 21 Z"
            fill={matVert}
            stroke={shadowColor}
            strokeWidth="1.2"
          />
          {/* Central fuller & crisp bevel */}
          <line x1="50" y1="12" x2="50" y2="62" stroke={edgeColor} strokeWidth="1.2" opacity="0.85" />
          <path d="M50 8 L55.5 21 L54.5 66" fill="none" stroke={edgeColor} strokeWidth="0.9" opacity="0.7" />
        </g>
      );

    case 'curved':
      return (
        <g>
          <path
            d="M54 9 C64 24 63 48 53.5 66 L46.2 66 C52 49 52 29 48.5 16 Z"
            fill={matGrad}
            stroke={shadowColor}
            strokeWidth="1.2"
          />
          <path
            d="M54 9 C63 24 62 46 53 64"
            fill="none"
            stroke={edgeColor}
            strokeWidth="1.1"
            opacity="0.85"
          />
        </g>
      );

    case 'dagger':
      return (
        <g>
          <path
            d="M50 25 L55 44 L53.5 66 L46.5 66 L45 44 Z"
            fill={matVert}
            stroke={shadowColor}
            strokeWidth="1.2"
          />
          <line x1="50" y1="28" x2="50" y2="64" stroke={edgeColor} strokeWidth="1.1" />
        </g>
      );

    case 'greataxe':
      return (
        <g>
          {/* Twin bearded axe blades */}
          <path
            d="M47 22 C35 12 24 14 21 28 C23 41 34 45 47 36 Z"
            fill={matGrad}
            stroke={shadowColor}
            strokeWidth="1.3"
          />
          <path
            d="M53 22 C65 12 76 14 79 28 C77 41 66 45 53 36 Z"
            fill={matGrad}
            stroke={shadowColor}
            strokeWidth="1.3"
          />
          {/* Razor edge highlights */}
          <path
            d="M23 18 C19 25 19 33 24 39"
            fill="none"
            stroke={edgeColor}
            strokeWidth="1.4"
          />
          <path
            d="M77 18 C81 25 81 33 76 39"
            fill="none"
            stroke={edgeColor}
            strokeWidth="1.4"
          />
          {/* Top spike & collar */}
          <polygon points="50,10 53.5,24 46.5,24" fill={matVert} stroke={shadowColor} strokeWidth="1.1" />
          <rect x="45.5" y="22" width="9" height="15" rx="1.5" fill={shadowColor} stroke={edgeColor} strokeWidth="0.8" />
        </g>
      );

    case 'warhammer':
      return (
        <g>
          {/* Heavy flanged head */}
          <path
            d="M32 21 L64 21 L67 28 L64 36 L32 36 L29 28.5 Z"
            fill={matGrad}
            stroke={shadowColor}
            strokeWidth="1.3"
          />
          {/* Back armor-piercing spike */}
          <polygon points="65,24 79,28.5 65,33" fill={matVert} stroke={shadowColor} strokeWidth="1.1" />
          {/* Top finial & forged bands */}
          <polygon points="50,12 54,21 46,21" fill={matVert} stroke={shadowColor} strokeWidth="1" />
          <line x1="36" y1="22" x2="36" y2="35" stroke={edgeColor} strokeWidth="1.2" opacity="0.8" />
          <line x1="59" y1="22" x2="59" y2="35" stroke={edgeColor} strokeWidth="1.2" opacity="0.8" />
          <rect x="46" y="20" width="8" height="17" rx="1" fill={shadowColor} stroke={edgeColor} strokeWidth="0.7" />
        </g>
      );

    case 'spear':
      return (
        <g>
          <path
            d="M50 7 L57 25 L52.8 35 L47.2 35 L43 25 Z"
            fill={matVert}
            stroke={shadowColor}
            strokeWidth="1.2"
          />
          <line x1="50" y1="10" x2="50" y2="34" stroke={edgeColor} strokeWidth="1.1" />
          {/* Shaft ferrule */}
          <rect x="46.2" y="33" width="7.6" height="4.5" rx="1" fill={edgeColor} stroke={shadowColor} strokeWidth="0.8" />
        </g>
      );

    case 'staff':
      return (
        <g>
          {/* Arcane cradle prongs */}
          <path
            d="M47 30 C39 24 38 14 46 9 M53 30 C61 24 62 14 54 9"
            fill="none"
            stroke={edgeColor}
            strokeWidth="2.4"
            strokeLinecap="round"
          />
          {/* Focus crystal orb */}
          <circle
            cx="50"
            cy="19"
            r="6.5"
            fill={elementalColor ?? '#a855f7'}
            stroke={elementalCore ?? '#f5d0fe'}
            strokeWidth="1.4"
          />
          <circle cx="48" cy="17" r="2.1" fill="#ffffff" opacity="0.8" />
          {/* Binding collar */}
          <rect x="45.8" y="28" width="8.4" height="4.5" rx="1.2" fill={matGrad} stroke={shadowColor} strokeWidth="0.9" />
        </g>
      );

    case 'bow':
      return (
        <g>
          {/* Bowstring */}
          <line x1="42" y1="13" x2="42" y2="87" stroke="#e2e8f0" strokeWidth="1.2" opacity="0.85" />
          {/* Recurve limbs */}
          <path
            d="M42 13 C64 18 71 36 62 50 C71 64 64 82 42 87"
            fill="none"
            stroke={matGrad}
            strokeWidth="5.4"
            strokeLinecap="round"
          />
          <path
            d="M42 13 C64 18 71 36 62 50 C71 64 64 82 42 87"
            fill="none"
            stroke={edgeColor}
            strokeWidth="1.1"
            opacity="0.7"
          />
          {/* Leather grip at riser */}
          <rect x="59" y="44" width="6" height="12" rx="2" fill="#5c2d12" stroke={shadowColor} strokeWidth="1" />
          {/* Nocked arrow silhouette */}
          <line x1="34" y1="50" x2="77" y2="50" stroke="#cbd5e1" strokeWidth="1.8" />
          <polygon points="82,50 74,46.5 75.5,50 74,53.5" fill={elementalColor ?? edgeColor} />
          <path d="M34 50 L30 46.5 M34 50 L30 53.5" stroke="#f59e0b" strokeWidth="1.4" />
        </g>
      );
  }
}

function GuardPart({
  style,
  y,
  trimGrad,
  edgeColor,
  shadowColor,
  elementalColor,
}: {
  style: GuardStyle;
  y: number;
  trimGrad: string;
  edgeColor: string;
  shadowColor: string;
  elementalColor: string | null;
}) {
  switch (style) {
    case 'none':
      return (
        <rect
          x="45"
          y={y - 2}
          width="10"
          height="4"
          rx="1.2"
          fill={trimGrad}
          stroke={shadowColor}
          strokeWidth="0.9"
        />
      );

    case 'simple_cross':
      return (
        <g>
          <path
            d={`M34 ${y - 2} L66 ${y - 2} L68 ${y} L66 ${y + 2.5} L34 ${y + 2.5} L32 ${y} Z`}
            fill={trimGrad}
            stroke={shadowColor}
            strokeWidth="1.1"
          />
          <line x1="35" y1={y} x2="65" y2={y} stroke={edgeColor} strokeWidth="0.8" opacity="0.8" />
        </g>
      );

    case 'ornate':
      return (
        <g>
          <path
            d={`M30 ${y - 4} Q40 ${y + 4} 50 ${y + 3} Q60 ${y + 4} 70 ${y - 4} Q62 ${y - 1} 50 ${y - 3} Q38 ${y - 1} 30 ${y - 4} Z`}
            fill={trimGrad}
            stroke={shadowColor}
            strokeWidth="1.1"
          />
          <circle
            cx="50"
            cy={y}
            r="2.4"
            fill={elementalColor ?? '#f59e0b'}
            stroke={edgeColor}
            strokeWidth="0.8"
          />
        </g>
      );

    case 'ring':
      return (
        <g>
          <rect
            x="35"
            y={y - 1.8}
            width="30"
            height="3.6"
            rx="1.4"
            fill={trimGrad}
            stroke={shadowColor}
            strokeWidth="1"
          />
          <ellipse
            cx="50"
            cy={y + 4.5}
            rx="8.5"
            ry="5"
            fill="none"
            stroke={edgeColor}
            strokeWidth="1.8"
          />
        </g>
      );

    case 'basket':
      return (
        <g>
          <rect
            x="36"
            y={y - 1.8}
            width="28"
            height="3.6"
            rx="1.5"
            fill={trimGrad}
            stroke={shadowColor}
            strokeWidth="1"
          />
          <path
            d={`M39 ${y + 1.5} C35 ${y + 12} 41 ${y + 20} 47 ${y + 21} M61 ${y + 1.5} C65 ${y + 12} 59 ${y + 20} 53 ${y + 21}`}
            fill="none"
            stroke={edgeColor}
            strokeWidth="1.6"
          />
          <path
            d={`M43 ${y + 1.5} C40 ${y + 10} 44 ${y + 16} 50 ${y + 17} C56 ${y + 16} 60 ${y + 10} 57 ${y + 1.5}`}
            fill="none"
            stroke={trimGrad}
            strokeWidth="1.2"
          />
        </g>
      );
  }
}

/* ============================================================================
 * Layered Armor & Shield Assembly (Category Base + Trim Overlay)
 * ========================================================================== */

interface ArmorAssemblyProps {
  category: ArmorCategory;
  trim: ArmorTrim;
  matGrad: string;
  matVert: string;
  trimGrad: string;
  edgeColor: string;
  shadowColor: string;
  elementalColor: string | null;
}

function ArmorAssembly({
  category,
  trim,
  matGrad,
  matVert,
  trimGrad,
  edgeColor,
  shadowColor,
  elementalColor,
}: ArmorAssemblyProps) {
  if (category === 'shield') {
    return (
      <g>
        {/* Cloaked trim drapes behind shield */}
        {trim === 'cloaked' && (
          <path
            d="M22 24 L14 82 L32 76 M78 24 L86 82 L68 76"
            fill="#3b2640"
            stroke={shadowColor}
            strokeWidth="1.2"
            opacity="0.85"
          />
        )}

        {/* Heater / Kite Shield Silhouette */}
        <path
          d="M23 18 L50 13 L77 18 L75 50 C73 69 62 81 50 88 C38 81 27 69 25 50 Z"
          fill={matGrad}
          stroke={shadowColor}
          strokeWidth="1.8"
        />
        {/* Inner beveled border */}
        <path
          d="M28 22.5 L50 18.5 L72 22.5 L70 49 C68.5 65 59.5 75.5 50 81.5 C40.5 75.5 31.5 65 30 49 Z"
          fill="none"
          stroke={edgeColor}
          strokeWidth="1.3"
          opacity="0.8"
        />

        {/* Shield boss */}
        <circle cx="50" cy="48" r="8.5" fill={trimGrad} stroke={shadowColor} strokeWidth="1.3" />
        <circle cx="48" cy="46" r="2.5" fill={edgeColor} opacity="0.8" />

        {/* Trim Layer */}
        <ArmorTrimOverlay
          trim={trim}
          isShield
          edgeColor={edgeColor}
          trimGrad={trimGrad}
          elementalColor={elementalColor}
        />
      </g>
    );
  }

  // Body Armor (Light / Medium / Heavy)
  return (
    <g>
      {/* Cloaked mantle sits behind cuirass */}
      {trim === 'cloaked' && (
        <path
          d="M24 22 L12 85 L34 80 L50 84 L66 80 L88 85 L76 22 Q50 12 24 22 Z"
          fill="#352242"
          stroke={shadowColor}
          strokeWidth="1.4"
        />
      )}

      {/* Pauldrons for medium/heavy */}
      {(category === 'medium' || category === 'heavy') && (
        <g>
          <path
            d="M16 34 C16 22 28 18 37 22 L35 38 C27 40 18 40 16 34 Z"
            fill={matGrad}
            stroke={shadowColor}
            strokeWidth="1.4"
          />
          <path
            d="M84 34 C84 22 72 18 63 22 L65 38 C73 40 82 40 84 34 Z"
            fill={matGrad}
            stroke={shadowColor}
            strokeWidth="1.4"
          />
        </g>
      )}

      {/* Main Cuirass / Jerkin Torso */}
      {category === 'light' ? (
        <path
          d="M31 21 L42 18 L50 25 L58 18 L69 21 L74 36 L68 78 L50 84 L32 78 L26 36 Z"
          fill={matGrad}
          stroke={shadowColor}
          strokeWidth="1.5"
        />
      ) : category === 'medium' ? (
        <path
          d="M30 22 L42 18 L50 23 L58 18 L70 22 L72 64 L66 81 L50 85 L34 81 L28 64 Z"
          fill={matVert}
          stroke={shadowColor}
          strokeWidth="1.5"
        />
      ) : (
        /* Heavy Gothic Plate */
        <g>
          <path
            d="M29 21 L41 16 L50 20 L59 16 L71 21 L73 56 L66 66 L71 81 L50 87 L29 81 L34 66 L27 56 Z"
            fill={matVert}
            stroke={shadowColor}
            strokeWidth="1.6"
          />
          {/* Gorget collar */}
          <path
            d="M39 18 Q50 26 61 18"
            fill="none"
            stroke={edgeColor}
            strokeWidth="2.2"
          />
        </g>
      )}

      {/* Belt & Buckle */}
      <rect x="31" y="61" width="38" height="6" rx="1.5" fill="#3a2010" stroke={shadowColor} strokeWidth="1" />
      <rect x="46" y="60" width="8" height="8" rx="1" fill={trimGrad} stroke={shadowColor} strokeWidth="1" />

      {/* Center seam / pectoral plates */}
      <line x1="50" y1="24" x2="50" y2="60" stroke={edgeColor} strokeWidth="1.1" opacity="0.7" />
      {category !== 'light' && (
        <path
          d="M32 39 Q41 44 50 39 Q59 44 68 39"
          fill="none"
          stroke={shadowColor}
          strokeWidth="1.2"
          opacity="0.75"
        />
      )}

      {/* Trim Layer */}
      <ArmorTrimOverlay
        trim={trim}
        isShield={false}
        edgeColor={edgeColor}
        trimGrad={trimGrad}
        elementalColor={elementalColor}
      />
    </g>
  );
}

function ArmorTrimOverlay({
  trim,
  isShield,
  edgeColor,
  trimGrad,
  elementalColor,
}: {
  trim: ArmorTrim;
  isShield: boolean;
  edgeColor: string;
  trimGrad: string;
  elementalColor: string | null;
}) {
  switch (trim) {
    case 'plain':
      return null;

    case 'studded': {
      const pts = isShield
        ? [
            [30, 26],
            [70, 26],
            [29, 48],
            [71, 48],
            [37, 68],
            [63, 68],
            [50, 79],
          ]
        : [
            [36, 30],
            [64, 30],
            [35, 42],
            [65, 42],
            [37, 54],
            [63, 54],
            [42, 74],
            [58, 74],
          ];
      return (
        <g fill={edgeColor}>
          {pts.map(([x, y], i) => (
            <circle key={i} cx={x} cy={y} r="1.9" />
          ))}
        </g>
      );
    }

    case 'plate_fluted':
      return isShield ? (
        <g stroke={edgeColor} strokeWidth="1.1" opacity="0.75">
          <line x1="50" y1="20" x2="50" y2="39" />
          <line x1="50" y1="57" x2="50" y2="80" />
          <line x1="30" y1="48" x2="41" y2="48" />
          <line x1="59" y1="48" x2="70" y2="48" />
        </g>
      ) : (
        <g stroke={edgeColor} strokeWidth="1.1" opacity="0.75">
          <path d="M36 27 L41 58 M43 26 L46 58 M57 26 L54 58 M64 27 L59 58" />
        </g>
      );

    case 'runic': {
      const stroke = elementalColor ?? '#fbbf24';
      return isShield ? (
        <g stroke={stroke} strokeWidth="1.4" fill="none" opacity="0.92">
          <path d="M50 25 L54 31 L50 37 L46 31 Z" />
          <path d="M35 45 L39 48 L35 51 M65 45 L61 48 L65 51" />
          <path d="M46 65 L50 72 L54 65" />
        </g>
      ) : (
        <g stroke={stroke} strokeWidth="1.4" fill="none" opacity="0.92">
          <path d="M38 30 L42 35 L38 40 M62 30 L58 35 L62 40" />
          <path d="M47 46 L50 53 L53 46" />
          <circle cx="50" cy="33" r="3.2" />
        </g>
      );
    }

    case 'spiked':
      return isShield ? (
        <g fill={trimGrad} stroke="#111" strokeWidth="0.9">
          <polygon points="22,22 14,17 20,30" />
          <polygon points="78,22 86,17 80,30" />
          <polygon points="50,88 46,96 54,96" />
        </g>
      ) : (
        <g fill={trimGrad} stroke="#111" strokeWidth="0.9">
          <polygon points="20,24 13,15 26,20" />
          <polygon points="80,24 87,15 74,20" />
          <polygon points="16,32 9,29 17,37" />
          <polygon points="84,32 91,29 83,37" />
        </g>
      );

    case 'cloaked':
      return (
        <path
          d={isShield ? 'M26 20 Q50 26 74 20' : 'M28 23 Q50 32 72 23'}
          fill="none"
          stroke={trimGrad}
          strokeWidth="2.2"
          opacity="0.9"
        />
      );
  }
}

/* ============================================================================
 * Consumable Flask & Adventuring Gear Assemblies
 * ========================================================================== */

function ConsumableAssembly({
  isHealing,
  elementalColor,
  elementalCore,
  edgeColor,
}: {
  isHealing: boolean;
  elementalColor: string | null;
  elementalCore: string | null;
  edgeColor: string;
}) {
  const liquid = isHealing ? '#ef4444' : (elementalColor ?? '#38bdf8');
  const liquidLight = isHealing ? '#fca5a5' : (elementalCore ?? '#bae6fd');

  return (
    <g>
      {/* Cork stopper */}
      <rect x="44" y="13" width="12" height="9" rx="2" fill="#a16207" stroke="#3f2108" strokeWidth="1.2" />
      {/* Flask neck */}
      <rect x="42" y="21" width="16" height="12" rx="2" fill="#1e293b" stroke={edgeColor} strokeWidth="1.4" opacity="0.9" />
      {/* Glass body */}
      <path
        d="M42 32 L25 56 C21 63 23 76 31 82 C38 87 62 87 69 82 C77 76 79 63 75 56 L58 32 Z"
        fill="#0f172a"
        stroke={edgeColor}
        strokeWidth="1.6"
      />
      {/* Glowing liquid inside */}
      <path
        d="M32 54 C42 50 58 58 68 54 L73 61 C75 68 72 76 66 80 C59 84 41 84 34 80 C28 76 25 68 27 61 Z"
        fill={liquid}
        opacity="0.9"
      />
      {/* Liquid meniscus & bubbles */}
      <path d="M32 54 Q50 59 68 54" fill="none" stroke={liquidLight} strokeWidth="1.8" opacity="0.85" />
      <circle cx="42" cy="67" r="2.6" fill={liquidLight} opacity="0.7" />
      <circle cx="56" cy="72" r="1.9" fill={liquidLight} opacity="0.6" />
      <circle cx="49" cy="61" r="1.5" fill="#ffffff" opacity="0.8" />
      {/* Glass specular highlight */}
      <path d="M35 45 L29 58" stroke="#ffffff" strokeWidth="2.2" strokeLinecap="round" opacity="0.45" />
    </g>
  );
}

function GearAssembly({
  matGrad,
  edgeColor,
  shadowColor,
}: {
  matGrad: string;
  edgeColor: string;
  shadowColor: string;
}) {
  return (
    <g>
      {/* Bedroll strapped on top */}
      <rect x="26" y="18" width="48" height="12" rx="6" fill="#475569" stroke={shadowColor} strokeWidth="1.4" />
      {/* Main leather satchel body */}
      <rect x="22" y="29" width="56" height="53" rx="10" fill={matGrad} stroke={shadowColor} strokeWidth="1.6" />
      {/* Flap */}
      <path
        d="M22 33 C22 29 26 27 30 27 L70 27 C74 27 78 29 78 33 L75 51 C74 55 70 57 65 57 L35 57 C30 57 26 55 25 51 Z"
        fill={matGrad}
        stroke={edgeColor}
        strokeWidth="1.1"
      />
      {/* Straps & brass buckles */}
      <rect x="33" y="20" width="6" height="45" rx="1.5" fill="#3a1c0b" />
      <rect x="61" y="20" width="6" height="45" rx="1.5" fill="#3a1c0b" />
      <rect x="32" y="51" width="8" height="7" rx="1" fill="#eab308" stroke={shadowColor} strokeWidth="1" />
      <rect x="60" y="51" width="8" height="7" rx="1" fill="#eab308" stroke={shadowColor} strokeWidth="1" />
      {/* Center compass/clasp */}
      <circle cx="50" cy="44" r="4.5" fill="#f59e0b" stroke={shadowColor} strokeWidth="1.2" />
    </g>
  );
}

/* ============================================================================
 * Layer 5: Elemental Vector Shader Overlays
 * ========================================================================== */

function ElementalOverlay({
  affinity,
  primary,
  secondary,
  core,
}: {
  affinity: ElementalAffinity;
  primary: string;
  secondary: string;
  core: string;
}) {
  switch (affinity) {
    case 'none':
      return null;

    case 'fire':
      return (
        <g className="ff-anim-elemental" opacity="0.88">
          <path
            d="M26 70 Q21 56 29 48 Q26 58 32 62 Q30 70 26 70 Z"
            fill={primary}
          />
          <path
            d="M72 44 Q80 31 73 20 Q72 30 66 34 Q68 42 72 44 Z"
            fill={secondary}
          />
          <circle cx="67" cy="24" r="2.2" fill={core} />
          <circle cx="30" cy="42" r="1.6" fill={core} />
          <circle cx="77" cy="56" r="1.8" fill={primary} />
        </g>
      );

    case 'frost':
      return (
        <g stroke={core} strokeWidth="1.3" opacity="0.9">
          <path d="M24 26 L32 26 M28 22 L28 30 M25 23 L31 29 M31 23 L25 29" />
          <path d="M72 68 L80 68 M76 64 L76 72 M73 65 L79 71 M79 65 L73 71" />
          <polygon points="74,24 77,31 71,31" fill={primary} stroke="none" opacity="0.85" />
          <polygon points="24,72 28,79 20,79" fill={secondary} stroke="none" opacity="0.8" />
        </g>
      );

    case 'lightning':
      return (
        <g fill="none" strokeLinecap="round" strokeLinejoin="round" className="ff-anim-elemental">
          <polyline
            points="24,28 34,36 29,43 40,51"
            stroke={core}
            strokeWidth="1.7"
          />
          <polyline
            points="75,30 65,42 72,48 61,62"
            stroke={primary}
            strokeWidth="1.8"
          />
          <polyline
            points="28,74 39,65 36,60 44,54"
            stroke={secondary}
            strokeWidth="1.4"
          />
        </g>
      );

    case 'necrotic':
      return (
        <g fill="none" strokeLinecap="round" className="ff-anim-elemental" opacity="0.85">
          <path d="M22 76 C18 60 32 54 26 38" stroke={primary} strokeWidth="2.2" />
          <path d="M78 72 C82 56 68 48 74 30" stroke={secondary} strokeWidth="2.4" />
          <circle cx="27" cy="34" r="2.1" fill={core} stroke="none" />
          <circle cx="75" cy="27" r="1.8" fill={primary} stroke="none" />
        </g>
      );

    case 'radiant':
      return (
        <g className="ff-anim-elemental" opacity="0.9">
          <path
            d="M28 24 L30 30 L36 32 L30 34 L28 40 L26 34 L20 32 L26 30 Z"
            fill={core}
          />
          <path
            d="M74 58 L75.5 62.5 L80 64 L75.5 65.5 L74 70 L72.5 65.5 L68 64 L72.5 62.5 Z"
            fill={primary}
          />
          <circle
            cx="50"
            cy="50"
            r="35"
            fill="none"
            stroke={secondary}
            strokeWidth="0.9"
            strokeDasharray="3 5"
            opacity="0.65"
          />
        </g>
      );

    case 'poison':
      return (
        <g className="ff-anim-elemental" opacity="0.88">
          <path d="M28 62 Q32 70 28 74 Q24 70 28 62 Z" fill={primary} />
          <path d="M72 48 Q76 56 72 60 Q68 56 72 48 Z" fill={secondary} />
          <circle cx="34" cy="32" r="2.4" fill="none" stroke={core} strokeWidth="1.2" />
          <circle cx="69" cy="72" r="2.8" fill="none" stroke={primary} strokeWidth="1.2" />
        </g>
      );

    case 'arcane':
      return (
        <g className="ff-anim-arcane" opacity="0.85">
          <circle
            cx="50"
            cy="50"
            r="37"
            fill="none"
            stroke={primary}
            strokeWidth="1.1"
            strokeDasharray="6 4 2 4"
          />
          <circle cx="24" cy="26" r="2" fill={core} />
          <circle cx="78" cy="34" r="1.8" fill={secondary} />
          <circle cx="70" cy="78" r="2.2" fill={core} />
        </g>
      );
  }
}
