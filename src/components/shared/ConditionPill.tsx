import type { Condition } from '../../types/ipc';
import { CONDITION_INFO } from '../../lib/srd';

interface ConditionPillProps {
  condition: Condition;
  compact?: boolean;
}

export function ConditionPill({ condition, compact = false }: ConditionPillProps) {
  const info = CONDITION_INFO[condition];
  return (
    <span
      title={info.rule}
      className={`inline-flex items-center gap-1 rounded-full border font-medium tracking-wide ${info.color} ${
        compact ? 'px-2 py-0.5 text-[10px]' : 'px-2.5 py-0.5 text-xs'
      }`}
    >
      <span className="h-1.5 w-1.5 rounded-full bg-current opacity-80" />
      {info.label}
    </span>
  );
}
