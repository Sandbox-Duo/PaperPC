import React, { useEffect, useRef } from 'react';
import { VisualizerStyle } from '../types';

interface VisualizerProps {
  styleKind: VisualizerStyle;
  isPlaying: boolean;
  accentColor: string;
  reducedMotion: boolean;
  variant?: 'pill' | 'sensor';
}

export const VisualizerCanvas: React.FC<VisualizerProps> = ({
  styleKind,
  isPlaying,
  accentColor,
  reducedMotion,
  variant = 'pill',
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const barCount = variant === 'sensor' ? 6 : styleKind === 'bars' ? 5 : 4;
  const w = variant === 'sensor' ? 30 : 24;
  const h = variant === 'sensor' ? 20 : 18;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    let raf = 0;
    let t = 0;
    let last = performance.now();
    let lastRender = 0;

    const draw = (now: number) => {
      raf = 0;
      if (document.hidden) return;
      if (lastRender !== 0 && now - lastRender < 34 && isPlaying && !reducedMotion) {
        raf = requestAnimationFrame(draw);
        return;
      }
      lastRender = now;
      const dt = Math.min(0.08, (now - last) / 1000);
      last = now;
      if (!reducedMotion && isPlaying) t += dt;

      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
        canvas.width = w * dpr;
        canvas.height = h * dpr;
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);

      for (let i = 0; i < barCount; i++) {
        const ph = t * (2.3 + i * 0.45) + i * 1.15;
        const lvl = !isPlaying
          ? 0.22
          : reducedMotion
            ? 0.48 + 0.16 * (i % 2)
            : 0.3 + 0.7 * (0.5 + 0.5 * Math.sin(ph) * Math.cos(ph * 0.61));

        ctx.fillStyle = accentColor;
        ctx.globalAlpha = variant === 'sensor' ? 0.62 + 0.38 * lvl : 1;

        if (variant === 'sensor' || styleKind === 'bars') {
          const bw = variant === 'sensor' ? 2.6 : 2.8;
          const stepX = w / barCount;
          const x = i * stepX + (stepX - bw) * 0.5;
          const bh = Math.max(3.5, (h - 2) * lvl);
          ctx.beginPath();
          ctx.roundRect(x, h / 2 - bh / 2, bw, bh, bw / 2);
          ctx.fill();
        } else {
          const blocks = Math.min(4, Math.max(1, Math.round(lvl * 4)));
          const x = i * 5.8;
          for (let b = 0; b < blocks; b++) {
            ctx.fillRect(x, h - (b + 1) * 3 - b * 1.3 - 1, 3, 3);
          }
        }
      }
      ctx.globalAlpha = 1;

      if (isPlaying && !reducedMotion && !document.hidden) {
        raf = requestAnimationFrame(draw);
      }
    };

    const onVisibility = () => {
      if (!document.hidden && !raf) {
        last = performance.now();
        raf = requestAnimationFrame(draw);
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    raf = requestAnimationFrame(draw);
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      if (raf) cancelAnimationFrame(raf);
    };
  }, [styleKind, isPlaying, accentColor, reducedMotion, variant, barCount, w, h]);

  return (
    <canvas
      ref={canvasRef}
      width={w}
      height={h}
      className={variant === 'sensor' ? 'pill-viz sensor' : 'pill-viz'}
      aria-hidden="true"
    />
  );
};
