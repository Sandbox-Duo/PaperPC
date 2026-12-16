export interface SpringParams {
  stiffness: number;
  damping: number;
}

export const SPRINGS = {
  open: { stiffness: 300, damping: 27.5 },
  close: { stiffness: 230, damping: 29.0 },
  dock: { stiffness: 120, damping: 21.0 },
  fade: { stiffness: 480, damping: 42.0 },
  panel: { stiffness: 815.7, damping: 57.12 },
} as const;

export class DampedSpring {
  value: number;
  target: number;
  velocity = 0;
  params: SpringParams;

  constructor(initial: number, params: SpringParams = SPRINGS.close) {
    this.value = initial;
    this.target = initial;
    this.params = params;
  }

  setTarget(target: number, params?: SpringParams) {
    this.target = target;
    if (params) this.params = params;
  }

  step(dt: number, reducedMotion = false): boolean {
    if (reducedMotion) {
      const changed = this.value !== this.target;
      this.value = this.target;
      this.velocity = 0;
      return changed;
    }
    if (this.value === this.target && this.velocity === 0) return false;

    // Sub-step at 240Hz so stiffness remains unconditionally stable across 60Hz/144Hz monitors.
    const substeps = Math.max(1, Math.ceil(dt / (1 / 240)));
    const h = dt / substeps;
    for (let i = 0; i < substeps; i++) {
      const accel = -this.params.stiffness * (this.value - this.target) - this.params.damping * this.velocity;
      this.velocity += accel * h;
      this.value += this.velocity * h;
    }
    if (Math.abs(this.value - this.target) < 0.04 && Math.abs(this.velocity) < 0.8) {
      this.value = this.target;
      this.velocity = 0;
    }
    return true;
  }
}

export function buildIslandOutlinePath(w: number, h: number, r: number, notchFactor: number): string {
  const halfW = w / 2;
  const L = -halfW;
  const R = halfW;
  const n = Math.max(0, Math.min(1, notchFactor));
  const expandCollapseT = Math.max(0, Math.min(1, (h - 46) / 60));
  const flareMax = 7 * (1 - expandCollapseT);

  if (n > 0.5 && flareMax > 0.4) {
    const f = Math.min(flareMax * (2 * n - 1), h / 2);
    const rr = Math.min(r, h / 2, w / 2);
    const cmds = [
      `M ${(L - f).toFixed(2)} 0`,
      f > 0.05 ? `A ${f.toFixed(2)} ${f.toFixed(2)} 0 0 1 ${L.toFixed(2)} ${f.toFixed(2)}` : '',
      `L ${L.toFixed(2)} ${(h - rr).toFixed(2)}`,
      rr > 0.05 ? `A ${rr.toFixed(2)} ${rr.toFixed(2)} 0 0 0 ${(L + rr).toFixed(2)} ${h.toFixed(2)}` : '',
      `L ${(R - rr).toFixed(2)} ${h.toFixed(2)}`,
      rr > 0.05 ? `A ${rr.toFixed(2)} ${rr.toFixed(2)} 0 0 0 ${R.toFixed(2)} ${(h - rr).toFixed(2)}` : '',
      `L ${R.toFixed(2)} ${f.toFixed(2)}`,
      f > 0.05 ? `A ${f.toFixed(2)} ${f.toFixed(2)} 0 0 1 ${(R + f).toFixed(2)} 0` : '',
      'Z',
    ];
    return cmds.filter(Boolean).join(' ');
  }

  const topR = Math.min(r * (1 - 2 * n), h / 2, w / 2);
  const botR = Math.min(r, h / 2, w / 2);
  if (topR <= 0.1) {
    return [
      `M ${L.toFixed(2)} 0`,
      `L ${L.toFixed(2)} ${(h - botR).toFixed(2)}`,
      botR > 0.05 ? `A ${botR.toFixed(2)} ${botR.toFixed(2)} 0 0 0 ${(L + botR).toFixed(2)} ${h.toFixed(2)}` : '',
      `L ${(R - botR).toFixed(2)} ${h.toFixed(2)}`,
      botR > 0.05 ? `A ${botR.toFixed(2)} ${botR.toFixed(2)} 0 0 0 ${R.toFixed(2)} ${(h - botR).toFixed(2)}` : '',
      `L ${R.toFixed(2)} 0`,
      'Z',
    ].filter(Boolean).join(' ');
  }

  return [
    `M ${L.toFixed(2)} ${topR.toFixed(2)}`,
    `L ${L.toFixed(2)} ${(h - botR).toFixed(2)}`,
    `A ${botR.toFixed(2)} ${botR.toFixed(2)} 0 0 0 ${(L + botR).toFixed(2)} ${h.toFixed(2)}`,
    `L ${(R - botR).toFixed(2)} ${h.toFixed(2)}`,
    `A ${botR.toFixed(2)} ${botR.toFixed(2)} 0 0 0 ${R.toFixed(2)} ${(h - botR).toFixed(2)}`,
    `L ${R.toFixed(2)} ${topR.toFixed(2)}`,
    `A ${topR.toFixed(2)} ${topR.toFixed(2)} 0 0 0 ${(R - topR).toFixed(2)} 0`,
    `L ${(L + topR).toFixed(2)} 0`,
    `A ${topR.toFixed(2)} ${topR.toFixed(2)} 0 0 0 ${L.toFixed(2)} ${topR.toFixed(2)}`,
    'Z',
  ].join(' ');
}
