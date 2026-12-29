import { useEffect, useRef } from 'react';
import type { Weather } from '../../types/ipc';

interface WeatherCanvasProps {
  weather: Weather;
  paused?: boolean;
}

interface Particle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  size: number;
  alpha: number;
  phase: number;
}

/**
 * Layer 3 of `SceneBackdrop`: lightweight 60fps HTML5 Canvas 2D weather particle
 * engine covering all 7 `rpg-core` Weather variants (`clear`, `fog`, `rain`,
 * `storm`, `snow`, `embers`, `dust`). Respects `prefers-reduced-motion` and tab visibility.
 */
export function WeatherCanvas({ weather, paused = false }: WeatherCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || paused) return;

    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const reducedMotion =
      typeof window !== 'undefined' &&
      window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

    let width = canvas.clientWidth || 600;
    let height = canvas.clientHeight || 150;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);

    const resize = () => {
      if (!canvas) return;
      width = Math.max(1, canvas.clientWidth);
      height = Math.max(1, canvas.clientHeight);
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    };

    resize();

    const observer =
      typeof ResizeObserver !== 'undefined'
        ? new ResizeObserver(() => resize())
        : null;
    observer?.observe(canvas);

    const count = particleCountFor(weather);
    const particles: Particle[] = Array.from({ length: count }, () =>
      spawnParticle(weather, width, height, true),
    );

    let rafId = 0;
    let lastTs = performance.now();
    let stormFlash = 0;
    let nextFlashAt = lastTs + 3500 + Math.random() * 5000;

    const renderFrame = (now: number) => {
      const dt = Math.min(0.05, Math.max(0.004, (now - lastTs) / 1000));
      lastTs = now;

      ctx.clearRect(0, 0, width, height);

      // Storm lightning sheet flash
      if (weather === 'storm') {
        if (!reducedMotion && now >= nextFlashAt) {
          stormFlash = 0.34;
          nextFlashAt = now + 4200 + Math.random() * 6800;
        }
        if (stormFlash > 0.005) {
          ctx.fillStyle = `rgba(219, 234, 254, ${stormFlash.toFixed(3)})`;
          ctx.fillRect(0, 0, width, height);
          stormFlash *= Math.pow(0.06, dt);
        }
      }

      for (let i = 0; i < particles.length; i++) {
        const p = particles[i];
        if (!reducedMotion) {
          p.phase += dt * 1.8;
          if (weather === 'snow') {
            p.x += (p.vx + Math.sin(p.phase) * 14) * dt;
            p.y += p.vy * dt;
          } else if (weather === 'embers') {
            p.x += (p.vx + Math.sin(p.phase * 1.4) * 18) * dt;
            p.y += p.vy * dt;
          } else if (weather === 'clear') {
            p.x += Math.sin(p.phase * 0.7) * 6 * dt;
            p.y += p.vy * dt;
          } else {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
          }

          if (
            p.x < -80 ||
            p.x > width + 80 ||
            p.y < -60 ||
            p.y > height + 60
          ) {
            particles[i] = spawnParticle(weather, width, height, false);
          }
        }

        drawParticle(ctx, weather, p);
      }

      if (!reducedMotion && !document.hidden) {
        rafId = requestAnimationFrame(renderFrame);
      }
    };

    const handleVisibility = () => {
      if (!document.hidden && !reducedMotion) {
        lastTs = performance.now();
        cancelAnimationFrame(rafId);
        rafId = requestAnimationFrame(renderFrame);
      }
    };
    document.addEventListener('visibilitychange', handleVisibility);

    rafId = requestAnimationFrame(renderFrame);

    return () => {
      cancelAnimationFrame(rafId);
      observer?.disconnect();
      document.removeEventListener('visibilitychange', handleVisibility);
    };
  }, [weather, paused]);

  return (
    <canvas
      ref={canvasRef}
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 h-full w-full"
    />
  );
}

function particleCountFor(weather: Weather): number {
  switch (weather) {
    case 'clear':
      return 18;
    case 'fog':
      return 12;
    case 'rain':
      return 78;
    case 'storm':
      return 118;
    case 'snow':
      return 64;
    case 'embers':
      return 48;
    case 'dust':
      return 56;
  }
}

function spawnParticle(
  weather: Weather,
  width: number,
  height: number,
  initial: boolean,
): Particle {
  const phase = Math.random() * Math.PI * 2;
  switch (weather) {
    case 'clear':
      return {
        x: Math.random() * width,
        y: Math.random() * height,
        vx: (Math.random() - 0.5) * 6,
        vy: -(4 + Math.random() * 8),
        size: 1.2 + Math.random() * 1.6,
        alpha: 0.16 + Math.random() * 0.3,
        phase,
      };

    case 'fog':
      return {
        x: initial ? Math.random() * width : -75,
        y: height * (0.28 + Math.random() * 0.68),
        vx: 10 + Math.random() * 16,
        vy: (Math.random() - 0.5) * 2,
        size: 46 + Math.random() * 64,
        alpha: 0.08 + Math.random() * 0.11,
        phase,
      };

    case 'rain':
      return {
        x: Math.random() * (width + 60) - 30,
        y: initial ? Math.random() * height : -20,
        vx: -48 - Math.random() * 24,
        vy: 300 + Math.random() * 160,
        size: 10 + Math.random() * 10,
        alpha: 0.25 + Math.random() * 0.32,
        phase,
      };

    case 'storm':
      return {
        x: Math.random() * (width + 100) - 20,
        y: initial ? Math.random() * height : -24,
        vx: -135 - Math.random() * 55,
        vy: 420 + Math.random() * 210,
        size: 14 + Math.random() * 13,
        alpha: 0.3 + Math.random() * 0.4,
        phase,
      };

    case 'snow':
      return {
        x: Math.random() * width,
        y: initial ? Math.random() * height : -12,
        vx: -10 + Math.random() * 20,
        vy: 24 + Math.random() * 34,
        size: 1.5 + Math.random() * 2.6,
        alpha: 0.38 + Math.random() * 0.48,
        phase,
      };

    case 'embers':
      return {
        x: Math.random() * width,
        y: initial ? Math.random() * height : height + 10,
        vx: -12 + Math.random() * 24,
        vy: -(28 + Math.random() * 48),
        size: 1.3 + Math.random() * 2.3,
        alpha: 0.45 + Math.random() * 0.5,
        phase,
      };

    case 'dust':
      return {
        x: initial ? Math.random() * width : -30,
        y: Math.random() * height,
        vx: 75 + Math.random() * 95,
        vy: -8 + Math.random() * 16,
        size: 1.4 + Math.random() * 2.4,
        alpha: 0.2 + Math.random() * 0.32,
        phase,
      };
  }
}

function drawParticle(
  ctx: CanvasRenderingContext2D,
  weather: Weather,
  p: Particle,
) {
  switch (weather) {
    case 'clear': {
      const pulse = 0.6 + 0.4 * Math.sin(p.phase);
      ctx.fillStyle = `rgba(253, 230, 138, ${(p.alpha * pulse).toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(p.x, p.y, p.size, 0, Math.PI * 2);
      ctx.fill();
      break;
    }

    case 'fog': {
      const grad = ctx.createRadialGradient(p.x, p.y, 4, p.x, p.y, p.size);
      grad.addColorStop(0, `rgba(203, 213, 225, ${p.alpha.toFixed(3)})`);
      grad.addColorStop(1, 'rgba(203, 213, 225, 0)');
      ctx.fillStyle = grad;
      ctx.beginPath();
      ctx.ellipse(p.x, p.y, p.size * 1.6, p.size * 0.55, 0, 0, Math.PI * 2);
      ctx.fill();
      break;
    }

    case 'rain':
    case 'storm': {
      const dx = (p.vx / p.vy) * p.size;
      ctx.strokeStyle =
        weather === 'storm'
          ? `rgba(186, 230, 253, ${p.alpha.toFixed(3)})`
          : `rgba(148, 197, 238, ${p.alpha.toFixed(3)})`;
      ctx.lineWidth = weather === 'storm' ? 1.25 : 1;
      ctx.beginPath();
      ctx.moveTo(p.x, p.y);
      ctx.lineTo(p.x + dx, p.y + p.size);
      ctx.stroke();
      break;
    }

    case 'snow': {
      ctx.fillStyle = `rgba(241, 245, 249, ${p.alpha.toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(p.x, p.y, p.size, 0, Math.PI * 2);
      ctx.fill();
      break;
    }

    case 'embers': {
      const flicker = 0.65 + 0.35 * Math.sin(p.phase * 2.5);
      const a = Math.min(1, p.alpha * flicker);
      ctx.fillStyle = `rgba(251, 146, 60, ${a.toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(p.x, p.y, p.size, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = `rgba(254, 240, 138, ${(a * 0.85).toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(p.x, p.y, p.size * 0.45, 0, Math.PI * 2);
      ctx.fill();
      break;
    }

    case 'dust': {
      ctx.fillStyle = `rgba(217, 179, 130, ${p.alpha.toFixed(3)})`;
      ctx.fillRect(p.x, p.y, p.size * 3.4, p.size * 0.75);
      break;
    }
  }
}
