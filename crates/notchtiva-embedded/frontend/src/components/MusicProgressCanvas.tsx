import React, { useEffect, useMemo, useRef } from 'react';
import { BarStyle } from '../types';

interface Props {
  styleKind: BarStyle;
  progress: number;
  ratePerMs?: number;
  isPlaying: boolean;
  accentColor: string;
  seedKey: string;
  reducedMotion: boolean;
  canSeek?: boolean;
  onSeek: (ratio: number) => void;
}

function buildSongShape(seed: string): number[] {
  let x = 7;
  for (let i = 0; i < seed.length; i++) {
    x = (Math.imul(x, 31) + seed.charCodeAt(i)) >>> 0;
  }
  const next = () => {
    x = (Math.imul(x, 1664525) + 1013904223) >>> 0;
    return x / 4294967296;
  };
  const out: number[] = [];
  let v = 0.5;
  for (let k = 0; k < 72; k++) {
    v = Math.min(1, Math.max(0.16, v + (next() - 0.5) * 0.45));
    const env = Math.min(1, Math.min((k + 2) / 8, (72 - k) / 7 + 0.2));
    out.push(Math.max(0.15, v * (0.6 + 0.4 * next()) * env));
  }
  return out;
}

export const MusicProgressCanvas: React.FC<Props> = ({
  styleKind,
  progress,
  ratePerMs = 0,
  isPlaying,
  accentColor,
  seedKey,
  reducedMotion,
  canSeek = true,
  onSeek,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const draggingRef = useRef(false);
  const progressRef = useRef(progress);
  const progressSetAtRef = useRef(typeof performance !== 'undefined' ? performance.now() : 0);
  const ratePerMsRef = useRef(ratePerMs);
  const isPlayingRef = useRef(isPlaying);
  const phaseRef = useRef(0);
  const kickDrawRef = useRef<(() => void) | null>(null);
  const sparksRef = useRef<Array<{ x: number; y: number; vx: number; vy: number; life: number }>>([]);
  const shape = useMemo(() => buildSongShape(seedKey || 'notchtiva'), [seedKey]);

  if (Math.abs(progressRef.current - progress) > 0.0005) {
    progressRef.current = progress;
    progressSetAtRef.current = typeof performance !== 'undefined' ? performance.now() : 0;
  }
  ratePerMsRef.current = ratePerMs;
  isPlayingRef.current = isPlaying;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    let raf = 0;
    let last = performance.now();
    let lastDraw = 0;
    let sparkDue = 0;

    const render = (now: number) => {
      raf = 0;
      if (document.hidden) return;
      const activePlay = isPlayingRef.current;
      if (lastDraw !== 0 && now - lastDraw < 33 && activePlay && !reducedMotion) {
        raf = requestAnimationFrame(render);
        return;
      }
      lastDraw = now;
      const dt = Math.min(0.08, (now - last) / 1000);
      last = now;
      if (!reducedMotion && activePlay) phaseRef.current += dt;
      const t = phaseRef.current;

      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const w = canvas.clientWidth || 356;
      const h = canvas.clientHeight || 22;
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);

      const pad = 4;
      const left = pad;
      const width = Math.max(20, w - pad * 2);
      const cy = h / 2;
      const elapsedMs = activePlay && !reducedMotion ? Math.max(0, now - progressSetAtRef.current) : 0;
      const p = Math.max(0, Math.min(1, progressRef.current + elapsedMs * ratePerMsRef.current));
      const head = left + width * p;
      const pk = activePlay && !reducedMotion ? 1 : 0;

      if (styleKind === 'simple') {
        const bh = 4;
        ctx.fillStyle = 'rgba(255,255,255,0.16)';
        ctx.beginPath();
        ctx.roundRect(left, cy - bh / 2, width, bh, bh / 2);
        ctx.fill();
        if (p > 0) {
          ctx.fillStyle = accentColor;
          ctx.beginPath();
          ctx.roundRect(left, cy - bh / 2, Math.max(bh, head - left), bh, bh / 2);
          ctx.fill();
        }
      } else if (styleKind === 'pixels') {
        const step = 4.5;
        const px = 3;
        const n = Math.floor(width / step) + 1;
        for (let k = 0; k < n; k++) {
          const x = left + k * step;
          const cx = x + px / 2;
          const lit = cx <= head;
          const lvl = lit
            ? 0.65 + 0.35 * (0.5 + 0.5 * Math.sin(t * 5 - k * 0.45)) * pk
            : 0.18;
          ctx.fillStyle = lit ? accentColor : `rgba(255,255,255,${lvl.toFixed(2)})`;
          ctx.globalAlpha = lit ? Math.min(1, lvl) : 1;
          ctx.fillRect(x, cy + px / 2 - px, px, px);
        }
        ctx.globalAlpha = 1;
        ctx.fillStyle = '#EFEDE8';
        ctx.fillRect(head - 2, cy - 2.5, 4, 5);
      } else if (styleKind === 'comet') {
        const ch = 3;
        ctx.fillStyle = 'rgba(255,255,255,0.14)';
        ctx.beginPath();
        ctx.roundRect(left, cy - ch / 2, width, ch, ch / 2);
        ctx.fill();
        if (head > left + 1) {
          ctx.fillStyle = accentColor;
          ctx.beginPath();
          ctx.roundRect(left, cy - ch / 2, head - left, ch, ch / 2);
          ctx.fill();
        }
        if (pk > 0) {
          sparkDue += dt * 18;
          while (sparkDue > 1) {
            sparkDue -= 1;
            if (sparksRef.current.length < 18) {
              sparksRef.current.push({
                x: head - left,
                y: 0,
                vx: -(8 + Math.random() * 20),
                vy: (Math.random() - 0.5) * 14,
                life: 1,
              });
            }
          }
        }
        const sparks = sparksRef.current;
        let writeIdx = 0;
        for (let si = 0; si < sparks.length; si++) {
          const s = sparks[si];
          s.life -= dt * 1.6;
          if (s.life > 0) {
            s.x += s.vx * dt;
            s.y += s.vy * dt;
            ctx.fillStyle = accentColor;
            ctx.globalAlpha = s.life * 0.85;
            ctx.fillRect(left + s.x, cy + s.y, 2, 2);
            sparks[writeIdx++] = s;
          }
        }
        sparks.length = writeIdx;
        ctx.globalAlpha = 0.28;
        ctx.fillStyle = accentColor;
        ctx.beginPath();
        ctx.arc(head, cy, 6.2, 0, Math.PI * 2);
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.fillStyle = '#FFFFFF';
        ctx.beginPath();
        ctx.arc(head, cy, 3.4, 0, Math.PI * 2);
        ctx.fill();
      } else if (styleKind === 'shape') {
        const cnt = shape.length;
        const step = width / cnt;
        const bw = Math.max(1.8, step - 1.3);
        for (let b = 0; b < cnt; b++) {
          const bx = left + b * step;
          const bcx = bx + bw / 2;
          const bounce = Math.max(0, 1 - Math.abs(bcx - head) / 10) * 0.38 * Math.abs(Math.sin(t * 9 + b)) * pk;
          const bh = Math.max(2.5, (shape[b] + bounce) * 12);
          ctx.fillStyle = bcx <= head ? accentColor : 'rgba(255,255,255,0.20)';
          ctx.beginPath();
          ctx.roundRect(bx, cy - bh / 2, bw, bh, bw / 2);
          ctx.fill();
        }
      } else if (styleKind === 'hearts') {
        const n = Math.max(2, Math.floor(width / 13));
        const gap = width / (n - 1);
        const hi = Math.round(p * (n - 1));
        for (let j = 0; j < n; j++) {
          const x = left + j * gap;
          const played = j <= hi;
          const yOff = played && j < hi ? Math.sin(t * 4 - j * 0.5) * 1.4 * pk : 0;
          const size = j === hi ? 8.5 : 6.5;
          drawMiniHeart(ctx, x, cy + yOff, size, j === hi ? '#EFEDE8' : played ? accentColor : 'rgba(255,255,255,0.24)', played);
        }
      } else {
        const lw = 2.6;
        const amp = 2.6 * pk;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
        ctx.lineWidth = lw;
        if (head + 6 < left + width) {
          ctx.strokeStyle = 'rgba(255,255,255,0.18)';
          ctx.beginPath();
          ctx.moveTo(head + 6, cy);
          ctx.lineTo(left + width, cy);
          ctx.stroke();
        }
        if (head > left + 1) {
          ctx.strokeStyle = accentColor;
          ctx.beginPath();
          for (let wx = left; wx <= head; wx += 2) {
            const taper = Math.min(1, (head - wx) / 10);
            const wy = cy + Math.sin(((wx - left) / 20) * Math.PI * 2 - t * 4.4) * amp * taper;
            if (wx === left) ctx.moveTo(wx, wy);
            else ctx.lineTo(wx, wy);
          }
          ctx.lineTo(head, cy);
          ctx.stroke();
        }
        const hw = 3.4;
        const hh = 11;
        ctx.fillStyle = '#EFEDE8';
        ctx.beginPath();
        ctx.roundRect(head - hw / 2, cy - hh / 2, hw, hh, hw / 2);
        ctx.fill();
      }

      if (activePlay && !reducedMotion && !document.hidden) {
        raf = requestAnimationFrame(render);
      }
    };

    const schedule = () => {
      if (raf || document.hidden) return;
      last = performance.now();
      raf = requestAnimationFrame(render);
    };
    const onVisibility = () => {
      if (!document.hidden) schedule();
    };
    document.addEventListener('visibilitychange', onVisibility);
    kickDrawRef.current = schedule;
    schedule();
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      kickDrawRef.current = null;
      if (raf) cancelAnimationFrame(raf);
    };
  }, [styleKind, accentColor, shape, reducedMotion]);

  useEffect(() => {
    kickDrawRef.current?.();
  }, [progress, isPlaying]);

  const computeRatio = (clientX: number) => {
    const rect = canvasRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return 0;
    return Math.max(0, Math.min(1, (clientX - rect.left - 4) / Math.max(1, rect.width - 8)));
  };

  return (
    <canvas
      ref={canvasRef}
      className="music-progress-canvas"
      style={{ cursor: canSeek ? 'pointer' : 'default' }}
      role="slider"
      tabIndex={canSeek ? 0 : -1}
      aria-label="Playback position"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(progress * 100)}
      aria-disabled={!canSeek}
      onPointerDown={(e) => {
        if (!canSeek) return;
        draggingRef.current = true;
        e.currentTarget.setPointerCapture(e.pointerId);
        onSeek(computeRatio(e.clientX));
      }}
      onPointerMove={(e) => {
        if (!canSeek || !draggingRef.current) return;
        onSeek(computeRatio(e.clientX));
      }}
      onPointerUp={() => {
        draggingRef.current = false;
      }}
      onPointerLeave={() => {
        draggingRef.current = false;
      }}
      onKeyDown={(e) => {
        if (!canSeek) return;
        if (e.key === 'ArrowRight') {
          e.preventDefault();
          onSeek(Math.min(1, progress + 0.05));
        } else if (e.key === 'ArrowLeft') {
          e.preventDefault();
          onSeek(Math.max(0, progress - 0.05));
        }
      }}
    />
  );
};

function drawMiniHeart(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  size: number,
  color: string,
  filled: boolean,
) {
  ctx.save();
  ctx.translate(cx, cy);
  const s = size / 24;
  ctx.scale(s, s);
  ctx.translate(-12, -12);
  ctx.beginPath();
  ctx.moveTo(19, 14);
  ctx.bezierCurveTo(20.5, 12.5, 22, 10.8, 22, 8.5);
  ctx.arc(16.5, 8.5, 5.5, 0, Math.PI, true);
  ctx.arc(7.5, 8.5, 5.5, 0, Math.PI, true);
  ctx.bezierCurveTo(2, 10.8, 3.5, 12.5, 5, 14);
  ctx.lineTo(12, 21);
  ctx.closePath();
  if (filled) {
    ctx.fillStyle = color;
    ctx.fill();
  } else {
    ctx.strokeStyle = color;
    ctx.lineWidth = 2.4;
    ctx.stroke();
  }
  ctx.restore();
}
