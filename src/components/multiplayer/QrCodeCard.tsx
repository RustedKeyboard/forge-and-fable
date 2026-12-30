import { useMemo, useState } from 'react';
import { Check, Copy, QrCode } from 'lucide-react';
import { encodeQrCode, qrMatrixToSvgPath } from '../../lib/qrCode';

interface QrCodeCardProps {
  value: string;
  label: string;
  sublabel?: string;
  sizePx?: number;
  defaultOpenQr?: boolean;
}

export function QrCodeCard({
  value,
  label,
  sublabel,
  sizePx = 152,
  defaultOpenQr = true,
}: QrCodeCardProps) {
  const [copied, setCopied] = useState(false);
  const [showQr, setShowQr] = useState(defaultOpenQr);

  const svgData = useMemo(() => {
    if (!showQr || !value) return null;
    const matrix = encodeQrCode(value);
    if (!matrix) return null;
    return qrMatrixToSvgPath(matrix, 4);
  }, [value, showQr]);

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      // ignore clipboard errors on restricted webviews
    }
  }

  return (
    <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/85 p-3 space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-amber-300">
            {label}
          </div>
          {sublabel && <div className="text-[11px] text-parchment-400">{sublabel}</div>}
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => setShowQr((v) => !v)}
            className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-[11px] text-parchment-300 hover:border-amber-500/40 hover:text-amber-200"
          >
            <QrCode className="h-3.5 w-3.5" />
            {showQr ? 'Hide QR' : 'Show QR'}
          </button>
          <button
            type="button"
            onClick={() => void handleCopy()}
            className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2.5 py-1 text-[11px] font-semibold text-amber-200 hover:bg-amber-500/25"
          >
            {copied ? <Check className="h-3.5 w-3.5 text-emerald-300" /> : <Copy className="h-3.5 w-3.5" />}
            {copied ? 'Copied' : 'Copy'}
          </button>
        </div>
      </div>

      <div className="flex flex-col items-center gap-3 sm:flex-row sm:items-start">
        {showQr && svgData && (
          <div
            className="shrink-0 rounded-lg bg-white p-2 shadow-inner"
            style={{ width: sizePx, height: sizePx }}
          >
            <svg
              viewBox={svgData.viewBox}
              className="h-full w-full"
              shapeRendering="crispEdges"
              role="img"
              aria-label={`QR code for ${label}`}
            >
              <rect width="100%" height="100%" fill="#ffffff" />
              <path d={svgData.pathD} fill="#0c0b0e" />
            </svg>
          </div>
        )}
        <div className="min-w-0 flex-1 w-full">
          <div className="max-h-36 overflow-y-auto break-all rounded-lg border border-obsidian-800 bg-obsidian-900/90 px-2.5 py-2 font-mono text-[11px] text-parchment-100 select-all">
            {value}
          </div>
          {showQr && !svgData && (
            <p className="mt-1 text-[10px] text-parchment-400">
              Token is too large for a compact QR code — use Copy &amp; Paste instead.
            </p>
          )}
        </div>
      </div>
    </div>
  );
}
