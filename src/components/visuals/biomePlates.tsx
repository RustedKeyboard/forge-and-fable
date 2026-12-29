import { useId } from 'react';
import type { Biome, Lighting, TimeOfDay } from '../../types/ipc';

interface BiomePlateProps {
  biome: Biome;
  timeOfDay: TimeOfDay;
  lighting: Lighting;
}

interface SkyPalette {
  top: string;
  mid: string;
  horizon: string;
  far: string;
  midground: string;
  foreground: string;
  accent: string;
  celestial: string;
  showStars: boolean;
}

const OUTDOOR_TIME_PALETTES: Record<TimeOfDay, SkyPalette> = {
  dawn: {
    top: '#1c1833',
    mid: '#5a3250',
    horizon: '#d97757',
    far: '#34253e',
    midground: '#22192b',
    foreground: '#120e18',
    accent: '#fbbf24',
    celestial: '#fde68a',
    showStars: true,
  },
  day: {
    top: '#1b3556',
    mid: '#3b6487',
    horizon: '#88a9b8',
    far: '#2a4152',
    midground: '#1d2d39',
    foreground: '#111921',
    accent: '#e2e8f0',
    celestial: '#fef9c3',
    showStars: false,
  },
  sunset: {
    top: '#1b132b',
    mid: '#7c2d3a',
    horizon: '#ea7c3a',
    far: '#361d2e',
    midground: '#221320',
    foreground: '#110b13',
    accent: '#f59e0b',
    celestial: '#fed7aa',
    showStars: true,
  },
  night: {
    top: '#070912',
    mid: '#11182c',
    horizon: '#1e2c48',
    far: '#121a2d',
    midground: '#0c111f',
    foreground: '#070910',
    accent: '#93c5fd',
    celestial: '#e2e8f0',
    showStars: true,
  },
};

const INDOOR_PALETTES: Record<'tavern' | 'dungeon' | 'cavern' | 'crypt', SkyPalette> = {
  tavern: {
    top: '#1b110c',
    mid: '#321e13',
    horizon: '#52301b',
    far: '#26170f',
    midground: '#1b100a',
    foreground: '#100a07',
    accent: '#f59e0b',
    celestial: '#fbbf24',
    showStars: false,
  },
  dungeon: {
    top: '#0c0d13',
    mid: '#181a24',
    horizon: '#272937',
    far: '#161822',
    midground: '#10121a',
    foreground: '#090a0f',
    accent: '#f97316',
    celestial: '#fb923c',
    showStars: false,
  },
  cavern: {
    top: '#080c14',
    mid: '#111d2e',
    horizon: '#193247',
    far: '#0f1b29',
    midground: '#0b131e',
    foreground: '#070b12',
    accent: '#38bdf8',
    celestial: '#7dd3fc',
    showStars: false,
  },
  crypt: {
    top: '#090b10',
    mid: '#141923',
    horizon: '#1f2b36',
    far: '#121720',
    midground: '#0c1017',
    foreground: '#07090d',
    accent: '#34d399',
    celestial: '#6ee7b7',
    showStars: false,
  },
};

function isIndoorBiome(b: Biome): b is 'tavern' | 'dungeon' | 'cavern' | 'crypt' {
  return b === 'tavern' || b === 'dungeon' || b === 'cavern' || b === 'crypt';
}

/**
 * Layer 1 of `SceneBackdrop`: 100% offline reusable multi-plane SVG biome plates
 * covering all 12 `rpg-core` biomes with dynamic time-of-day sky & light fixtures.
 */
export function BiomePlate({ biome, timeOfDay, lighting }: BiomePlateProps) {
  const uid = useId().replace(/:/g, '_');
  const pal = isIndoorBiome(biome)
    ? INDOOR_PALETTES[biome]
    : OUTDOOR_TIME_PALETTES[timeOfDay];

  const skyId = `sky_${uid}`;
  const glowId = `glow_${uid}`;
  const waterId = `water_${uid}`;

  const lampColor =
    lighting === 'arcane_glow'
      ? '#c084fc'
      : lighting === 'moonlight'
        ? '#93c5fd'
        : lighting === 'pitch_dark'
          ? '#475569'
          : pal.accent;

  return (
    <svg
      viewBox="0 0 800 220"
      preserveAspectRatio="xMidYMid slice"
      className="h-full w-full block"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={skyId} x1="0%" y1="0%" x2="0%" y2="100%">
          <stop offset="0%" stopColor={pal.top} />
          <stop offset="58%" stopColor={pal.mid} />
          <stop offset="100%" stopColor={pal.horizon} />
        </linearGradient>

        <radialGradient id={glowId} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor={lampColor} stopOpacity="0.85" />
          <stop offset="50%" stopColor={lampColor} stopOpacity="0.25" />
          <stop offset="100%" stopColor={lampColor} stopOpacity="0" />
        </radialGradient>

        <linearGradient id={waterId} x1="0%" y1="0%" x2="0%" y2="100%">
          <stop offset="0%" stopColor={pal.horizon} stopOpacity="0.45" />
          <stop offset="100%" stopColor={pal.foreground} stopOpacity="0.95" />
        </linearGradient>
      </defs>

      {/* Base Sky / Vault Backdrop */}
      <rect x="0" y="0" width="800" height="220" fill={`url(#${skyId})`} />

      {/* Outdoor Celestial Body & Stars */}
      {!isIndoorBiome(biome) && (
        <g>
          {pal.showStars && (
            <g fill="#f8fafc" opacity={timeOfDay === 'night' ? 0.65 : 0.3}>
              <circle cx="84" cy="28" r="1.2" />
              <circle cx="162" cy="46" r="1" />
              <circle cx="245" cy="22" r="1.4" />
              <circle cx="338" cy="38" r="1" />
              <circle cx="470" cy="25" r="1.2" />
              <circle cx="566" cy="44" r="1.1" />
              <circle cx="648" cy="20" r="1.5" />
              <circle cx="728" cy="36" r="1" />
            </g>
          )}
          <circle
            cx={timeOfDay === 'dawn' ? 190 : timeOfDay === 'sunset' ? 610 : 620}
            cy={timeOfDay === 'day' ? 46 : timeOfDay === 'night' ? 50 : 96}
            r={timeOfDay === 'night' ? 16 : 22}
            fill={pal.celestial}
            opacity={timeOfDay === 'day' ? 0.38 : 0.72}
          />
          <circle
            cx={timeOfDay === 'dawn' ? 190 : timeOfDay === 'sunset' ? 610 : 620}
            cy={timeOfDay === 'day' ? 46 : timeOfDay === 'night' ? 50 : 96}
            r={timeOfDay === 'night' ? 46 : 64}
            fill={pal.celestial}
            opacity="0.12"
          />
        </g>
      )}

      {/* Biome-Specific Multi-Plane Silhouette Artwork */}
      {biome === 'tavern' && (
        <g>
          {/* Exposed timber ceiling rafters */}
          <g fill="#140c08">
            <rect x="0" y="0" width="800" height="22" />
            <polygon points="110,22 145,22 95,220 65,220" opacity="0.65" />
            <polygon points="655,22 690,22 735,220 705,220" opacity="0.65" />
          </g>
          {/* Stone hearth archway & crackling fire */}
          <path d="M315 220 L315 112 Q400 76 485 112 L485 220 Z" fill="#1e1512" stroke="#36241c" strokeWidth="4" />
          <path d="M342 220 L342 134 Q400 108 458 134 L458 220 Z" fill="#100a08" />
          <circle cx="400" cy="176" r="78" fill={`url(#${glowId})`} />
          <path
            d="M368 205 Q376 164 392 178 Q402 142 414 176 Q428 162 432 205 Z"
            fill={lampColor}
            opacity="0.82"
          />
          {/* Wall shelves, casks, hanging chandelier */}
          <line x1="400" y1="0" x2="400" y2="54" stroke="#2c1d15" strokeWidth="3" />
          <ellipse cx="400" cy="58" rx="76" ry="8" fill="none" stroke="#3b2618" strokeWidth="4" />
          {[338, 370, 400, 430, 462].map((cx) => (
            <g key={cx}>
              <rect x={cx - 2} y="48" width="4" height="10" fill="#e7d7bd" />
              <circle cx={cx} cy="45" r="9" fill={`url(#${glowId})`} />
              <circle cx={cx} cy="45" r="2.2" fill="#fef08a" />
            </g>
          ))}
          {/* Foreground tavern tables & barrels */}
          <ellipse cx="180" cy="194" rx="44" ry="30" fill={pal.midground} stroke="#311d13" strokeWidth="2" />
          <rect x="570" y="162" width="135" height="12" rx="3" fill={pal.foreground} />
          <rect x="595" y="174" width="14" height="46" fill={pal.foreground} />
          <rect x="670" y="174" width="14" height="46" fill={pal.foreground} />
          <rect x="615" y="148" width="11" height="14" rx="1.5" fill="#7c4a1d" />
          <rect x="634" y="151" width="9" height="11" rx="1.5" fill="#925924" />
        </g>
      )}

      {biome === 'village' && (
        <g>
          {/* Distant rolling hills */}
          <path d="M0 155 Q190 105 390 140 T800 132 L800 220 L0 220 Z" fill={pal.far} />
          {/* Timber-framed cottages & church spire */}
          <g fill={pal.midground}>
            <polygon points="80,175 80,126 125,96 170,126 170,175" />
            <polygon points="205,180 205,135 245,110 285,135 285,180" />
            <polygon points="480,178 480,115 512,56 544,115 544,178" />
            <polygon points="595,182 595,132 645,102 695,132 695,182" />
          </g>
          {/* Warm lit cottage windows */}
          <g fill={lampColor} opacity="0.85">
            <rect x="104" y="138" width="14" height="14" rx="1" />
            <rect x="134" y="138" width="14" height="14" rx="1" />
            <rect x="236" y="144" width="16" height="14" rx="1" />
            <rect x="626" y="142" width="16" height="15" rx="1" />
            <rect x="656" y="142" width="14" height="15" rx="1" />
          </g>
          {/* Lantern post & cobblestone lane */}
          <rect x="380" y="114" width="5" height="90" fill={pal.foreground} />
          <line x1="382" y1="116" x2="404" y2="116" stroke={pal.foreground} strokeWidth="4" />
          <circle cx="402" cy="124" r="36" fill={`url(#${glowId})`} />
          <rect x="398" y="119" width="8" height="10" rx="1.5" fill={lampColor} />
          <path d="M0 178 Q400 164 800 182 L800 220 L0 220 Z" fill={pal.foreground} />
        </g>
      )}

      {biome === 'forest' && (
        <g>
          {/* Far misty pine ridge */}
          <path
            d="M0 148 L35 112 L64 142 L98 96 L132 138 L178 104 L214 144 L260 98 L302 140 L356 108 L400 144 L452 96 L496 138 L545 102 L592 142 L644 95 L694 140 L748 105 L800 144 L800 220 L0 220 Z"
            fill={pal.far}
          />
          {/* Midground ancient canopy trunks */}
          <g fill={pal.midground}>
            {[72, 185, 312, 478, 615, 735].map((x, idx) => (
              <g key={x}>
                <rect x={x} y={32 + (idx % 2) * 18} width={16 + (idx % 3) * 4} height="190" />
                <ellipse cx={x + 9} cy={38 + (idx % 2) * 18} rx="58" ry="34" />
              </g>
            ))}
          </g>
          {/* Foreground gnarly roots & undergrowth */}
          <path
            d="M0 184 Q120 156 260 186 T560 176 T800 184 L800 220 L0 220 Z"
            fill={pal.foreground}
          />
          <circle cx="400" cy="146" r="60" fill={`url(#${glowId})`} opacity="0.45" />
        </g>
      )}

      {biome === 'dungeon' && (
        <g>
          {/* Stone masonry grid */}
          <g stroke="#2a2d3d" strokeWidth="1" opacity="0.35" fill="none">
            {[40, 80, 120, 160].map((y) => (
              <line key={y} x1="0" y1={y} x2="800" y2={y} />
            ))}
            {[100, 200, 300, 400, 500, 600, 700].map((x) => (
              <line key={x} x1={x} y1="0" x2={x} y2="220" />
            ))}
          </g>
          {/* Vaulted corridor arches */}
          <path d="M0 220 L0 0 L800 0 L800 220 L660 220 L660 94 Q400 -20 140 94 L140 220 Z" fill={pal.midground} />
          {/* Iron portcullis gate */}
          <path d="M290 220 L290 98 Q400 44 510 98 L510 220 Z" fill="#07080c" stroke="#2c3040" strokeWidth="5" />
          <g stroke="#34384a" strokeWidth="4">
            {[320, 352, 384, 416, 448, 480].map((x) => (
              <line key={x} x1={x} y1="74" x2={x} y2="220" />
            ))}
            <line x1="292" y1="126" x2="508" y2="126" />
            <line x1="292" y1="168" x2="508" y2="168" />
          </g>
          {/* Twin wall sconces */}
          {[215, 585].map((x) => (
            <g key={x}>
              <circle cx={x} cy="116" r="68" fill={`url(#${glowId})`} />
              <rect x={x - 3} y="122" width="6" height="24" fill="#3a2a1c" />
              <path d={`M${x - 7} 122 Q${x} 102 ${x + 7} 122 Z`} fill={lampColor} />
            </g>
          ))}
          <rect x="0" y="196" width="800" height="24" fill={pal.foreground} />
        </g>
      )}

      {biome === 'cavern' && (
        <g>
          {/* Ceiling stalactites */}
          <path
            d="M0 0 L800 0 L800 72 L742 36 L690 88 L636 42 L572 96 L514 34 L452 78 L398 30 L338 92 L274 38 L210 86 L146 40 L84 94 L32 48 L0 74 Z"
            fill={pal.midground}
          />
          {/* Deep cavern chasm & bioluminescent crystal clusters */}
          <path d="M0 158 Q210 132 420 156 T800 144 L800 220 L0 220 Z" fill={pal.far} />
          <g fill={lampColor} opacity="0.72">
            <polygon points="168,180 182,118 198,180" />
            <polygon points="192,184 208,136 220,184" opacity="0.8" />
            <polygon points="586,182 604,112 622,182" />
            <polygon points="618,186 632,142 644,186" opacity="0.75" />
          </g>
          <circle cx="192" cy="154" r="65" fill={`url(#${glowId})`} />
          <circle cx="608" cy="150" r="70" fill={`url(#${glowId})`} />
          {/* Foreground stalagmites */}
          <path
            d="M0 220 L0 162 L54 192 L114 146 L160 198 L252 178 L344 206 L444 176 L536 204 L648 156 L724 194 L800 160 L800 220 Z"
            fill={pal.foreground}
          />
        </g>
      )}

      {biome === 'ruins' && (
        <g>
          <path d="M0 168 Q220 130 460 156 T800 146 L800 220 L0 220 Z" fill={pal.far} />
          {/* Broken colonnade & shattered aqueduct arch */}
          <g fill={pal.midground}>
            <rect x="96" y="72" width="24" height="128" />
            <rect x="176" y="98" width="24" height="102" />
            <path d="M90 72 L206 72 L200 84 L96 84 Z" />
            <rect x="520" y="64" width="26" height="136" />
            <rect x="612" y="84" width="26" height="116" />
            <path d="M512 64 Q578 36 644 74 L636 86 Q578 54 520 78 Z" />
            <polygon points="344,186 382,126 420,186" />
          </g>
          {/* Glowing runic obelisk */}
          <circle cx="382" cy="146" r="46" fill={`url(#${glowId})`} opacity="0.6" />
          <path d="M0 184 Q400 172 800 188 L800 220 L0 220 Z" fill={pal.foreground} />
        </g>
      )}

      {biome === 'swamp' && (
        <g>
          <path d="M0 150 Q260 134 520 146 T800 140 L800 220 L0 220 Z" fill={pal.far} />
          {/* Bog water plane */}
          <rect x="0" y="160" width="800" height="60" fill={`url(#${waterId})`} />
          {/* Gnarled cypress silhouettes & hanging moss */}
          <g fill={pal.midground}>
            <path d="M110 220 L122 140 L114 48 L138 48 L132 140 L152 220 Z" />
            <ellipse cx="128" cy="54" rx="76" ry="26" />
            <path d="M620 220 L634 134 L626 42 L652 42 L646 134 L668 220 Z" />
            <ellipse cx="640" cy="48" rx="82" ry="28" />
          </g>
          {/* Hanging moss strands */}
          <g stroke={pal.midground} strokeWidth="3" opacity="0.8">
            {[74, 96, 152, 176, 584, 608, 670, 696].map((x) => (
              <line key={x} x1={x} y1="62" x2={x} y2="112" />
            ))}
          </g>
          {/* Will-o'-wisps over the marsh */}
          {[285, 455, 512].map((x, i) => (
            <g key={x}>
              <circle cx={x} cy={132 + i * 10} r="28" fill={`url(#${glowId})`} />
              <circle cx={x} cy={132 + i * 10} r="2.8" fill={lampColor} />
            </g>
          ))}
          <path d="M0 192 Q180 174 360 198 T800 186 L800 220 L0 220 Z" fill={pal.foreground} />
        </g>
      )}

      {biome === 'mountain' && (
        <g>
          {/* Far jagged alpine peaks */}
          <path
            d="M0 165 L95 72 L180 132 L292 42 L408 134 L526 52 L642 128 L734 66 L800 116 L800 220 L0 220 Z"
            fill={pal.far}
          />
          {/* Snow caps */}
          <g fill="#e2e8f0" opacity="0.28">
            <polygon points="292,42 254,84 282,76 300,92 326,76" />
            <polygon points="526,52 492,90 518,82 536,96 558,82" />
            <polygon points="95,72 68,104 94,96 118,106" />
          </g>
          {/* Midground crags */}
          <path
            d="M0 184 L132 118 L244 168 L392 104 L518 172 L670 112 L800 168 L800 220 L0 220 Z"
            fill={pal.midground}
          />
          <path d="M0 190 Q240 162 480 192 T800 178 L800 220 L0 220 Z" fill={pal.foreground} />
        </g>
      )}

      {biome === 'plains' && (
        <g>
          {/* Wide open rolling steppe */}
          <path d="M0 144 Q210 114 420 138 T800 128 L800 220 L0 220 Z" fill={pal.far} />
          <path d="M0 166 Q260 136 520 162 T800 152 L800 220 L0 220 Z" fill={pal.midground} />
          {/* Lone frontier windmill & road */}
          <g fill={pal.foreground}>
            <polygon points="592,158 602,102 618,102 628,158" />
            <line x1="582" y1="86" x2="638" y2="128" stroke={pal.foreground} strokeWidth="4" />
            <line x1="638" y1="86" x2="582" y2="128" stroke={pal.foreground} strokeWidth="4" />
          </g>
          <path d="M0 188 Q360 170 800 192 L800 220 L0 220 Z" fill={pal.foreground} />
        </g>
      )}

      {biome === 'castle' && (
        <g>
          <path d="M0 168 Q280 142 540 160 T800 150 L800 220 L0 220 Z" fill={pal.far} />
          {/* Citadel keep, spires & crenellated curtain wall */}
          <g fill={pal.midground}>
            <rect x="190" y="106" width="420" height="94" />
            {/* Crenellations */}
            {[196, 224, 252, 280, 496, 524, 552, 580].map((x) => (
              <rect key={x} x={x} y="94" width="16" height="14" />
            ))}
            {/* Towers */}
            <rect x="160" y="70" width="54" height="130" />
            <polygon points="154,70 187,32 220,70" />
            <rect x="586" y="70" width="54" height="130" />
            <polygon points="580,70 613,32 646,70" />
            {/* Central Keep */}
            <rect x="334" y="48" width="132" height="152" />
            <polygon points="326,48 400,12 474,48" />
          </g>
          {/* Lit arrow slits & gatehouse */}
          <g fill={lampColor} opacity="0.82">
            <rect x="372" y="82" width="10" height="22" rx="5" />
            <rect x="418" y="82" width="10" height="22" rx="5" />
            <rect x="182" y="96" width="8" height="18" rx="4" />
            <rect x="608" y="96" width="8" height="18" rx="4" />
            <path d="M380 200 L380 152 Q400 134 420 152 L420 200 Z" opacity="0.55" />
          </g>
          <path d="M0 190 Q400 176 800 190 L800 220 L0 220 Z" fill={pal.foreground} />
        </g>
      )}

      {biome === 'crypt' && (
        <g>
          {/* Gothic ribbed vault arches */}
          <g fill="none" stroke="#222a38" strokeWidth="6">
            <path d="M80 220 Q80 42 220 22 Q360 42 360 220" />
            <path d="M440 220 Q440 42 580 22 Q720 42 720 220" />
            <path d="M240 220 Q240 16 400 6 Q560 16 560 220" stroke="#18202c" strokeWidth="10" />
          </g>
          {/* Sarcophagus & spectral braziers */}
          <polygon points="315,198 338,162 462,162 485,198" fill={pal.midground} stroke="#2d3a4b" strokeWidth="2" />
          <rect x="348" y="152" width="104" height="12" rx="2" fill="#1e2736" />
          {[220, 580].map((x) => (
            <g key={x}>
              <circle cx={x} cy="134" r="64" fill={`url(#${glowId})`} />
              <polygon points={`${x - 16},152 ${x + 16},152 ${x + 10},196 ${x - 10},196`} fill={pal.foreground} />
              <path d={`M${x - 10} 150 Q${x} 118 ${x + 10} 150 Z`} fill={lampColor} opacity="0.85" />
            </g>
          ))}
          <rect x="0" y="196" width="800" height="24" fill={pal.foreground} />
        </g>
      )}

      {biome === 'coast' && (
        <g>
          {/* Ocean horizon & shimmer */}
          <rect x="0" y="138" width="800" height="82" fill={`url(#${waterId})`} />
          <g stroke={pal.celestial} strokeWidth="1.5" opacity="0.32">
            <line x1="480" y1="152" x2="680" y2="152" />
            <line x1="510" y1="164" x2="650" y2="164" />
            <line x1="540" y1="176" x2="620" y2="176" />
          </g>
          {/* Sea cliffs & headland lighthouse */}
          <path d="M0 112 L145 122 L248 164 L290 220 L0 220 Z" fill={pal.midground} />
          <polygon points="104,116 112,56 132,56 140,116" fill={pal.foreground} />
          <circle cx="122" cy="54" r="56" fill={`url(#${glowId})`} />
          <polygon points="122,54 440,18 440,78" fill={lampColor} opacity="0.12" />
          <circle cx="122" cy="54" r="5" fill="#fef08a" />
          {/* Foreground rocky shore */}
          <path d="M0 186 Q190 166 360 198 T800 184 L800 220 L0 220 Z" fill={pal.foreground} />
        </g>
      )}
    </svg>
  );
}
