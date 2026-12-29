import { Coins, Cpu } from 'lucide-react';
import type { TieredMemoryView, UsageStats } from '../../types/ipc';

interface TokenBudgetMeterProps {
  usage: UsageStats;
  memory: TieredMemoryView | null;
  maxPromptBudget?: number;
}

export function TokenBudgetMeter({
  usage,
  memory,
  maxPromptBudget = 8000,
}: TokenBudgetMeterProps) {
  const memTokens = memory?.estimated_tokens ?? 0;
  const pct = Math.min(100, Math.round((memTokens / maxPromptBudget) * 100));
  const barColor =
    pct >= 85 ? 'bg-red-500' : pct >= 60 ? 'bg-amber-500' : 'bg-emerald-500';

  const costLabel =
    usage.estimated_cost_usd !== null && usage.estimated_cost_usd !== undefined
      ? `$${usage.estimated_cost_usd.toFixed(4)}`
      : 'Local / N/A';

  return (
    <div
      className="flex items-center gap-3 rounded-lg border border-obsidian-700 bg-obsidian-900/90 px-3 py-1.5 text-xs"
      title={`Session: ${usage.prompt_tokens.toLocaleString()} prompt + ${usage.completion_tokens.toLocaleString()} completion = ${usage.total_tokens.toLocaleString()} tokens (${usage.usage_estimated ? 'estimated' : 'reported'}). Context memory: ~${memTokens.toLocaleString()} tokens.`}
    >
      <div className="flex items-center gap-2">
        <Cpu className="h-3.5 w-3.5 text-amber-400 shrink-0" />
        <div className="flex flex-col gap-0.5">
          <div className="flex items-center gap-1.5 text-[11px] text-parchment-200">
            <span className="font-mono font-medium">
              {usage.total_tokens.toLocaleString()}
            </span>
            <span className="text-parchment-400">
              tok{usage.usage_estimated ? ' ~' : ''}
            </span>
          </div>
          <div className="h-1 w-20 overflow-hidden rounded-full bg-obsidian-700">
            <div
              className={`h-full transition-all ${barColor}`}
              style={{ width: `${Math.max(4, pct)}%` }}
            />
          </div>
        </div>
      </div>

      <div className="h-5 w-px bg-obsidian-700" />

      <div className="flex items-center gap-1 text-[11px]">
        <Coins className="h-3.5 w-3.5 text-amber-400 shrink-0" />
        <span className="font-mono text-parchment-200">{costLabel}</span>
      </div>
    </div>
  );
}
