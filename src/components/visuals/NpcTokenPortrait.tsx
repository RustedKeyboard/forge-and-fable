import { useEffect, useRef, useState } from 'react';
import { resolveArtFileUrl } from '../../lib/tauri';

export type TokenFrameShape = 'circle' | 'hex';

interface NpcTokenPortraitProps {
  src?: string | null;
  name: string;
  shape?: TokenFrameShape;
  size?: number;
  className?: string;
}

/**
 * Deterministic HTML5 `<canvas>` RPG token framer over transparent RGBA cutout PNGs.
 * Draws a dark radial vignette backdrop, subtle contrast normalization pass, and a
 * gilded metallic circular or hexagonal border so portraits stay crisp at any size.
 */
export function NpcTokenPortrait({
  src,
  name,
  shape = 'circle',
  size = 64,
  className = '',
}: NpcTokenPortraitProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [drawFailed, setDrawFailed] = useState(false);

  const resolvedUrl = src ? resolveArtFileUrl(src) : '';
  const initials = name
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((p) => p[0]?.toUpperCase() ?? '')
    .join('') || '?';

  useEffect(() => {
    setDrawFailed(false);
    const canvas = canvasRef.current;
    if (!canvas || !resolvedUrl) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const px = Math.round(size * dpr);
    canvas.width = px;
    canvas.height = px;

    let cancelled = false;
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      if (cancelled) return;
      ctx.clearRect(0, 0, px, px);

      const cx = px / 2;
      const cy = px / 2;
      const outerR = px / 2 - Math.max(2, dpr * 1.5);
      const innerR = outerR - Math.max(3, dpr * 3.5);

      const tracePath = (r: number) => {
        ctx.beginPath();
        if (shape === 'hex') {
          for (let i = 0; i < 6; i++) {
            const angle = (Math.PI / 3) * i - Math.PI / 2;
            const x = cx + r * Math.cos(angle);
            const y = cy + r * Math.sin(angle);
            if (i === 0) ctx.moveTo(x, y);
            else ctx.lineTo(x, y);
          }
          ctx.closePath();
        } else {
          ctx.arc(cx, cy, r, 0, Math.PI * 2);
        }
      };

      // Outer metallic bevel ring
      const ringGrad = ctx.createLinearGradient(0, 0, px, px);
      ringGrad.addColorStop(0, '#fcd34d');
      ringGrad.addColorStop(0.5, '#b45309');
      ringGrad.addColorStop(1, '#78350f');
      tracePath(outerR);
      ctx.fillStyle = ringGrad;
      ctx.fill();

      // Clipped dark radial backing + contrast-normalized RGBA cutout
      ctx.save();
      tracePath(innerR);
      ctx.clip();

      const bgGrad = ctx.createRadialGradient(cx, cy * 0.72, innerR * 0.1, cx, cy, innerR);
      bgGrad.addColorStop(0, '#27272a');
      bgGrad.addColorStop(1, '#09090b');
      ctx.fillStyle = bgGrad;
      ctx.fillRect(0, 0, px, px);

      const scale = Math.max((innerR * 2) / img.width, (innerR * 2) / img.height);
      const dw = img.width * scale;
      const dh = img.height * scale;
      const dx = cx - dw / 2;
      const dy = cy - dh / 2;

      ctx.filter = 'contrast(1.06) saturate(1.05)';
      ctx.drawImage(img, dx, dy, dw, dh);
      ctx.filter = 'none';

      // Subtle inner rim vignette for grounding
      const rim = ctx.createRadialGradient(cx, cy, innerR * 0.65, cx, cy, innerR);
      rim.addColorStop(0, 'rgba(0,0,0,0)');
      rim.addColorStop(1, 'rgba(9,9,11,0.48)');
      ctx.fillStyle = rim;
      ctx.fillRect(0, 0, px, px);
      ctx.restore();

      // Crisp inner highlight line
      tracePath(innerR);
      ctx.lineWidth = Math.max(1, dpr);
      ctx.strokeStyle = 'rgba(254, 243, 199, 0.35)';
      ctx.stroke();
    };
    img.onerror = () => {
      if (!cancelled) setDrawFailed(true);
    };
    img.src = resolvedUrl;

    return () => {
      cancelled = true;
    };
  }, [resolvedUrl, shape, size]);

  if (!resolvedUrl || drawFailed) {
    const clipStyle =
      shape === 'hex'
        ? { clipPath: 'polygon(50% 0%, 95% 25%, 95% 75%, 50% 100%, 5% 75%, 5% 25%)' }
        : undefined;
    return (
      <div
        style={{ width: size, height: size, ...clipStyle }}
        className={`flex shrink-0 items-center justify-center border border-amber-500/40 bg-obsidian-800 font-serif font-bold text-amber-200 ${
          shape === 'circle' ? 'rounded-full' : ''
        } ${className}`}
        title={name}
      >
        <span style={{ fontSize: Math.max(11, Math.round(size * 0.34)) }}>{initials}</span>
      </div>
    );
  }

  return (
    <canvas
      ref={canvasRef}
      style={{ width: size, height: size }}
      className={`shrink-0 ${className}`}
      aria-label={`${name} token portrait`}
    />
  );
}
