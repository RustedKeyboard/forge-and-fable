import { Sparkles, X } from 'lucide-react';
import type { Item } from '../../types/ipc';
import { formatMod, formatSnakeLabel } from '../../lib/srd';
import { ELEMENTAL_SHADERS, RARITY_SHADERS } from './itemPalettes';
import { ItemRenderer } from './ItemRenderer';

interface ItemInspectModalProps {
  item: Item;
  equipped: boolean;
  onClose: () => void;
}

export function ItemInspectModal({
  item,
  equipped,
  onClose,
}: ItemInspectModalProps) {
  const rarity = RARITY_SHADERS[item.visual.rarity] ?? RARITY_SHADERS.common;
  const elem = ELEMENTAL_SHADERS[item.visual.elemental] ?? ELEMENTAL_SHADERS.none;

  const partTags: Array<{ label: string; value: string }> = [
    { label: 'Material', value: formatSnakeLabel(item.visual.material) },
    { label: 'Element', value: formatSnakeLabel(item.visual.elemental) },
  ];
  if (item.visual.blade) {
    partTags.push({ label: 'Blade / Form', value: formatSnakeLabel(item.visual.blade) });
  }
  if (item.visual.guard) {
    partTags.push({ label: 'Guard', value: formatSnakeLabel(item.visual.guard) });
  }
  if (item.visual.hilt) {
    partTags.push({ label: 'Hilt', value: formatSnakeLabel(item.visual.hilt) });
  }
  if (item.visual.armor_trim) {
    partTags.push({ label: 'Trim', value: formatSnakeLabel(item.visual.armor_trim) });
  }

  return (
    <div
      className="safe-modal-overlay fixed inset-0 z-50 flex items-center justify-center bg-black/75 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="flex max-h-full w-full max-w-md flex-col overflow-hidden rounded-2xl border border-obsidian-700 bg-obsidian-900 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-obsidian-800 px-4 py-3">
          <div className="flex items-center gap-2 min-w-0">
            <Sparkles className="h-4 w-4 text-amber-400 shrink-0" />
            <h3 className="truncate font-serif text-base font-bold text-parchment-50">
              {item.name}
            </h3>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="touch-target flex items-center justify-center rounded-lg p-1.5 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
            aria-label="Close item inspection"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-5 space-y-4">
          {/* Large Modular Visual Showcase */}
          <div className="flex flex-col items-center gap-3">
            <ItemRenderer item={item} size="lg" equipped={equipped} />
            <div className="flex flex-wrap items-center justify-center gap-1.5 text-[11px]">
              <span className={`rounded-full border px-2.5 py-0.5 font-semibold ${rarity.badgeClass}`}>
                {rarity.label}
              </span>
              {equipped && (
                <span className="rounded-full border border-amber-400/40 bg-amber-500/15 px-2.5 py-0.5 font-semibold text-amber-200">
                  Equipped
                </span>
              )}
              {item.visual.elemental !== 'none' && (
                <span className={`rounded-full px-2.5 py-0.5 font-medium ${elem.pillClass}`}>
                  {formatSnakeLabel(item.visual.elemental)} Affinity
                </span>
              )}
            </div>
          </div>

          {/* 5e SRD Mechanical Summary */}
          <div className="rounded-xl border border-obsidian-800 bg-obsidian-950/75 p-3 text-xs space-y-1.5">
            {item.kind.type === 'weapon' && (
              <>
                <div className="flex justify-between">
                  <span className="text-parchment-400">Category</span>
                  <span className="text-parchment-100">
                    {formatSnakeLabel(item.kind.category)}
                  </span>
                </div>
                <div className="flex justify-between">
                  <span className="text-parchment-400">Damage</span>
                  <span className="font-mono font-semibold text-amber-300">
                    {item.kind.damage.count}
                    {item.kind.damage.die}
                    {item.kind.damage.modifier ? formatMod(item.kind.damage.modifier) : ''}
                    {item.kind.magic_bonus ? ` (+${item.kind.magic_bonus})` : ''}
                  </span>
                </div>
                {item.kind.versatile_damage && (
                  <div className="flex justify-between">
                    <span className="text-parchment-400">Versatile (2H)</span>
                    <span className="font-mono text-parchment-200">
                      {item.kind.versatile_damage.count}
                      {item.kind.versatile_damage.die}
                    </span>
                  </div>
                )}
                <div className="flex justify-between">
                  <span className="text-parchment-400">Properties</span>
                  <span className="text-parchment-200">
                    {[
                      item.kind.finesse ? 'Finesse' : null,
                      item.kind.ranged ? 'Ranged' : 'Melee',
                    ]
                      .filter(Boolean)
                      .join(' · ')}
                  </span>
                </div>
              </>
            )}

            {item.kind.type === 'armor' && (
              <>
                <div className="flex justify-between">
                  <span className="text-parchment-400">Armor Class</span>
                  <span className="font-mono font-semibold text-sky-300">
                    {item.kind.category === 'shield'
                      ? `+${item.kind.base_ac + item.kind.magic_bonus} AC`
                      : `${item.kind.base_ac}${item.kind.magic_bonus ? ` (+${item.kind.magic_bonus})` : ''} (${formatSnakeLabel(item.kind.category)})`}
                  </span>
                </div>
                {item.kind.min_strength && (
                  <div className="flex justify-between">
                    <span className="text-parchment-400">Strength Req.</span>
                    <span className="font-mono text-parchment-200">
                      STR {item.kind.min_strength}
                    </span>
                  </div>
                )}
                {item.kind.stealth_disadvantage && (
                  <div className="flex justify-between">
                    <span className="text-parchment-400">Stealth</span>
                    <span className="text-amber-300">Disadvantage</span>
                  </div>
                )}
              </>
            )}

            {item.kind.type === 'consumable' && (
              <>
                <div className="flex justify-between">
                  <span className="text-parchment-400">Charges</span>
                  <span className="font-mono text-parchment-100">{item.kind.charges}</span>
                </div>
                {item.kind.heal_dice && (
                  <div className="flex justify-between">
                    <span className="text-parchment-400">Healing</span>
                    <span className="font-mono text-emerald-300">
                      {item.kind.heal_dice.count}
                      {item.kind.heal_dice.die}
                      {formatMod(item.kind.heal_dice.modifier)}
                    </span>
                  </div>
                )}
              </>
            )}

            {item.kind.type === 'gear' && (
              <div className="flex justify-between">
                <span className="text-parchment-400">Type</span>
                <span className="text-parchment-200">Adventuring Gear</span>
              </div>
            )}

            <div className="flex justify-between border-t border-obsidian-800 pt-1.5">
              <span className="text-parchment-400">Weight &amp; Value</span>
              <span className="font-mono text-parchment-200">
                {item.weight_lb} lb · {item.value_gp} gp
              </span>
            </div>
          </div>

          {/* Modular Craft Breakdown */}
          <div>
            <div className="mb-1.5 text-[10px] font-semibold uppercase tracking-wider text-parchment-400">
              Modular Visual Layers
            </div>
            <div className="grid grid-cols-2 gap-1.5 text-[11px]">
              {partTags.map((tag) => (
                <div
                  key={tag.label}
                  className="flex items-center justify-between rounded-lg border border-obsidian-800 bg-obsidian-950/60 px-2.5 py-1"
                >
                  <span className="text-parchment-400">{tag.label}</span>
                  <span className="font-medium text-parchment-100">{tag.value}</span>
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
