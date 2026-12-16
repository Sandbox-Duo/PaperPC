import React, { useEffect, useRef } from 'react';

interface Props {
  ambience: 'none' | 'hearts' | 'stars' | 'glow' | 'petals';
  accentColor: string;
  width: number;
  height: number;
  reducedMotion: boolean;
  mascotGlow?: boolean;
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

export const AmbientParticlesCanvas: React.FC<Props> = ({
  ambience,
  accentColor,
  width,
  height,
  reducedMotion,
  mascotGlow = false,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const active = ambience !== 'none' || mascotGlow;
    if (!active) return;

    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const count = ambience === 'stars' ? 24 : ambience === 'none' ? 0 : 14;
    const particles: Particle[] = Array.from({ length: count }, (_, i) => ({
      x: ((i * 73) % 100) / 100,
      y: ((i * 41) % 100) / 100,
      vx: ambience === 'petals' ? 0.025 + (i % 4) * 0.008 : ((i % 3) - 1) * 0.008,
      vy: ambience === 'hearts' ? -0.045 - (i % 3) * 0.014 : ambience === 'petals' ? 0.04 + (i % 3) * 0.015 : 0.012,
      size: ambience === 'stars' ? 1.8 + (i % 3) * 1.1 : 5 + (i % 4) * 2.2,
      alpha: 0.22 + (i % 4) * 0.1,
      phase: i * 0.9,
    }));

    let raf = 0;
    let last = performance.now();
    let lastRender = 0;

    // Pre-render soft orb sprite once per accentColor to avoid per-frame radial gradient allocations.
    let glowSprite: HTMLCanvasElement | null = null;
    if (ambience === 'glow') {
      glowSprite = document.createElement('canvas');
      glowSprite.width = 72;
      glowSprite.height = 72;
      const gctx = glowSprite.getContext('2d');
      if (gctx) {
        const rg = gctx.createRadialGradient(36, 36, 0, 36, 36, 36);
        rg.addColorStop(0, accentColor);
        rg.addColorStop(1, 'rgba(0,0,0,0)');
        gctx.fillStyle = rg;
        gctx.fillRect(0, 0, 72, 72);
      }
    }

    const drawHeart = (x: number, y: number, r: number, a: number) => {
      ctx.save();
      ctx.translate(x, y);
      ctx.scale(r / 10, r / 10);
      ctx.globalAlpha = a;
      ctx.fillStyle = accentColor;
      ctx.beginPath();
      ctx.moveTo(0, 3);
      ctx.bezierCurveTo(0, 0, -5, -4, -5, -1);
      ctx.bezierCurveTo(-5, 2, 0, 5, 0, 7);
      ctx.bezierCurveTo(0, 5, 5, 2, 5, -1);
      ctx.bezierCurveTo(5, -4, 0, 0, 0, 3);
      ctx.fill();
      ctx.restore();
    };

    const drawStar = (x: number, y: number, r: number, a: number) => {
      ctx.save();
      ctx.translate(x, y);
      ctx.globalAlpha = a;
      ctx.fillStyle = accentColor;
      ctx.beginPath();
      ctx.moveTo(0, -r * 1.6);
      ctx.lineTo(r * 0.45, -r * 0.45);
      ctx.lineTo(r * 1.6, 0);
      ctx.lineTo(r * 0.45, r * 0.45);
      ctx.lineTo(0, r * 1.6);
      ctx.lineTo(-r * 0.45, r * 0.45);
      ctx.lineTo(-r * 1.6, 0);
      ctx.lineTo(-r * 0.45, -r * 0.45);
      ctx.closePath();
      ctx.fill();
      ctx.restore();
    };

    const draw = (now: number) => {
      raf = 0;
      if (document.hidden) return;
      if (particles.length > 0 && lastRender !== 0 && now - lastRender < 32 && !reducedMotion) {
        raf = requestAnimationFrame(draw);
        return;
      }
      lastRender = now;
      const dt = Math.min(0.05, (now - last) / 1000);
      last = now;

      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const cw = Math.max(10, Math.round(width));
      const ch = Math.max(10, Math.round(height));
      if (canvas.width !== cw * dpr || canvas.height !== ch * dpr) {
        canvas.width = cw * dpr;
        canvas.height = ch * dpr;
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, cw, ch);

      if (mascotGlow) {
        const g = ctx.createLinearGradient(0, 0, cw, 0);
        g.addColorStop(0, 'rgba(25, 184, 255, 0.38)');
        g.addColorStop(0.5, 'rgba(45, 91, 255, 0.42)');
        g.addColorStop(1, 'rgba(123, 75, 255, 0.38)');
        const mask = ctx.createLinearGradient(0, ch, 0, ch * 0.15);
        mask.addColorStop(0, 'rgba(255,255,255,0.65)');
        mask.addColorStop(1, 'rgba(255,255,255,0)');
        ctx.save();
        ctx.fillStyle = g;
        ctx.globalAlpha = 0.55;
        ctx.fillRect(0, ch * 0.4, cw, ch * 0.6);
        ctx.globalCompositeOperation = 'destination-in';
        ctx.fillStyle = mask;
        ctx.fillRect(0, 0, cw, ch);
        ctx.restore();
      }

      for (const p of particles) {
        if (!reducedMotion) {
          p.x = (p.x + p.vx * dt + 1) % 1;
          p.y = (p.y + p.vy * dt + 1) % 1;
          p.phase += dt * 2.2;
        }
        const px = p.x * cw;
        const py = p.y * ch;
        const twinkle = 0.6 + 0.4 * Math.sin(p.phase);

        if (ambience === 'hearts') {
          drawHeart(px, py, p.size, p.alpha * twinkle);
        } else if (ambience === 'stars') {
          drawStar(px, py, p.size * (0.75 + 0.35 * twinkle), p.alpha * (0.5 + 0.5 * twinkle));
        } else if (ambience === 'petals') {
          ctx.save();
          ctx.translate(px, py);
          ctx.rotate(Math.sin(p.phase * 0.6) * 0.7);
          ctx.globalAlpha = p.alpha * 0.9;
          ctx.fillStyle = accentColor;
          ctx.beginPath();
          ctx.ellipse(0, 0, p.size * 0.85, p.size * 0.45, 0, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
        } else if (ambience === 'glow' && glowSprite) {
          const rad = p.size * 3.4;
          ctx.globalAlpha = p.alpha * 0.45 * twinkle;
          ctx.drawImage(glowSprite, px - rad, py - rad, rad * 2, rad * 2);
          ctx.globalAlpha = 1;
        }
      }

      if (!reducedMotion && particles.length > 0 && !document.hidden) {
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
  }, [ambience, accentColor, width, height, reducedMotion, mascotGlow]);

  if (ambience === 'none' && !mascotGlow) return null;

  return (
    <canvas
      ref={canvasRef}
      className="ambient-particles-canvas"
      style={{ width, height }}
      aria-hidden="true"
    />
  );
};
