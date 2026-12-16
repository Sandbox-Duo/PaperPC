import { ThemeId } from '../types';

export interface ThemeSpec {
  id: ThemeId;
  label: string;
  surface: string;
  glass: boolean;
  edge: string;
  accent: string;
  text: string;
  muted: string;
  ambience: 'none' | 'hearts' | 'stars' | 'glow' | 'petals';
}

export const THEMES: Record<ThemeId, ThemeSpec> = {
  obsidian: {
    id: 'obsidian',
    label: 'Obsidian',
    surface: '#000000',
    glass: false,
    edge: 'rgba(255, 255, 255, 0.22)',
    accent: '#F2A93B',
    text: '#EFEDE8',
    muted: '#B8B5AD',
    ambience: 'none',
  },
  graphite: {
    id: 'graphite',
    label: 'Graphite',
    surface: '#1C1C1F',
    glass: false,
    edge: 'rgba(239, 237, 232, 0.16)',
    accent: '#EFEDE8',
    text: '#EFEDE8',
    muted: '#C0BEB7',
    ambience: 'none',
  },
  'liquid-glass': {
    id: 'liquid-glass',
    label: 'Liquid Glass',
    surface: 'rgba(14, 18, 28, 0.24)',
    glass: true,
    edge: 'rgba(255, 255, 255, 0.32)',
    accent: '#7EC8FF',
    text: '#F5F7FA',
    muted: '#D5DCE6',
    ambience: 'none',
  },
  rose: {
    id: 'rose',
    label: 'Rosé',
    surface: '#361627',
    glass: false,
    edge: 'rgba(255, 190, 210, 0.28)',
    accent: '#FF8FB1',
    text: '#F8EEF2',
    muted: '#E3C3CE',
    ambience: 'hearts',
  },
  lavender: {
    id: 'lavender',
    label: 'Lavender',
    surface: '#251C3D',
    glass: false,
    edge: 'rgba(195, 166, 255, 0.28)',
    accent: '#C3A6FF',
    text: '#F3F0FA',
    muted: '#D2C8E8',
    ambience: 'stars',
  },
  peach: {
    id: 'peach',
    label: 'Peach',
    surface: '#36201A',
    glass: false,
    edge: 'rgba(255, 200, 168, 0.28)',
    accent: '#FFB38A',
    text: '#FAF1EC',
    muted: '#E5CFC3',
    ambience: 'glow',
  },
  sakura: {
    id: 'sakura',
    label: 'Sakura',
    surface: '#2B1522',
    glass: false,
    edge: 'rgba(255, 196, 210, 0.28)',
    accent: '#FFB7C5',
    text: '#FAF0F4',
    muted: '#E2C4D0',
    ambience: 'petals',
  },
};

export interface AlbumPalette {
  textRgb: [number, number, number];
  strongRgb: [number, number, number];
  meshColors: [
    [number, number, number],
    [number, number, number],
    [number, number, number],
    [number, number, number],
  ];
  streakDataUrl: string;
}

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  r /= 255;
  g /= 255;
  b /= 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max - min < 1e-6) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  return [h * 60, s, l];
}

function hslToRgb(h: number, s: number, l: number): [number, number, number] {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const hp = (((h % 360) + 360) % 360) / 60;
  const x = c * (1 - Math.abs((hp % 2) - 1));
  const rgb =
    hp < 1
      ? [c, x, 0]
      : hp < 2
        ? [x, c, 0]
        : hp < 3
          ? [0, c, x]
          : hp < 4
            ? [0, x, c]
            : hp < 5
              ? [x, 0, c]
              : [c, 0, x];
  const m = l - c / 2;
  return [
    Math.round((rgb[0] + m) * 255),
    Math.round((rgb[1] + m) * 255),
    Math.round((rgb[2] + m) * 255),
  ];
}

const PALETTE_CACHE = new Map<string, AlbumPalette>();

export async function extractAlbumPalette(dataUrl: string): Promise<AlbumPalette | null> {
  const cacheKey = `${dataUrl.length}:${dataUrl.slice(0, 64)}:${dataUrl.slice(-32)}`;
  const hit = PALETTE_CACHE.get(cacheKey);
  if (hit) return hit;

  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    const cleanup = () => {
      img.onload = null;
      img.onerror = null;
      img.src = '';
    };
    img.onload = () => {
      try {
        const c = document.createElement('canvas');
        c.width = 24;
        c.height = 24;
        const ctx = c.getContext('2d');
        if (!ctx) return resolve(null);
        ctx.drawImage(img, 0, 0, 24, 24);
        const data = ctx.getImageData(0, 0, 24, 24).data;
        let r = 0,
          g = 0,
          b = 0,
          w = 0;

        // Histogram across 18 hue bins (20 deg each) + luminance clusters for true Apple Music separation.
        const bins = Array.from({ length: 18 }, () => ({ r: 0, g: 0, b: 0, w: 0, avgL: 0 }));
        let darkR = 0,
          darkG = 0,
          darkB = 0,
          darkW = 0;

        for (let y = 0; y < 24; y++) {
          for (let x = 0; x < 24; x++) {
            const idx = (y * 24 + x) * 4;
            const pr = data[idx];
            const pg = data[idx + 1];
            const pb = data[idx + 2];
            const [ph, s, l] = rgbToHsl(pr, pg, pb);

            if (l < 0.42) {
              const dw = (1 - l) * (0.35 + s * 0.65);
              darkR += pr * dw;
              darkG += pg * dw;
              darkB += pb * dw;
              darkW += dw;
            }

            const weight = (0.12 + s * s * 1.4) * (1 - Math.abs(l - 0.5) * 1.15);
            if (weight <= 0) continue;
            r += pr * weight;
            g += pg * weight;
            b += pb * weight;
            w += weight;

            const bi = Math.min(17, Math.floor((((ph % 360) + 360) % 360) / 20));
            bins[bi].r += pr * weight;
            bins[bi].g += pg * weight;
            bins[bi].b += pb * weight;
            bins[bi].avgL += l * weight;
            bins[bi].w += weight;
          }
        }
        if (w <= 0) return resolve(null);
        const [hue, sat] = rgbToHsl(r / w, g / w, b / w);

        // Sort hue bins by weight and pick primary + separated secondary hues (min 36 deg separation).
        const ranked = bins
          .map((bn, idx) => ({ ...bn, idx }))
          .filter((bn) => bn.w > 0.01)
          .sort((a, b2) => b2.w - a.w);

        const binToVibrantRgb = (
          bn: { r: number; g: number; b: number; w: number },
          targetL: number,
          satMult: number,
        ): [number, number, number] => {
          const [bh, bs] = rgbToHsl(bn.r / bn.w, bn.g / bn.w, bn.b / bn.w);
          return hslToRgb(bh, Math.max(0.55, Math.min(0.98, bs * satMult)), targetL);
        };

        const primaryBin = ranked[0];
        const secondaryBin =
          ranked.find((bn) => {
            const dh = Math.abs(bn.idx - (primaryBin?.idx ?? 0)) * 20;
            const sep = Math.min(dh, 360 - dh);
            return sep >= 38 && bn.w > (primaryBin?.w ?? 0) * 0.06;
          }) || ranked[1];
        const tertiaryBin =
          ranked.find((bn) => bn !== primaryBin && bn !== secondaryBin && bn.w > (primaryBin?.w ?? 0) * 0.04) ||
          secondaryBin;

        const baseAnchor: [number, number, number] =
          darkW > 0.5
            ? (() => {
                const [dh, ds] = rgbToHsl(darkR / darkW, darkG / darkW, darkB / darkW);
                return hslToRgb(dh, Math.max(0.42, Math.min(0.86, ds * 1.15)), 0.16);
              })()
            : hslToRgb(hue, Math.max(0.45, Math.min(0.85, sat * 1.1)), 0.15);

        const hero1: [number, number, number] = primaryBin
          ? binToVibrantRgb(primaryBin, 0.52, 1.24)
          : hslToRgb(hue, Math.min(0.95, Math.max(0.56, sat * 1.2)), 0.52);

        const hero2: [number, number, number] = secondaryBin
          ? binToVibrantRgb(secondaryBin, 0.46, 1.28)
          : hslToRgb(hue + 38, Math.min(0.96, Math.max(0.58, sat * 1.22)), 0.48);

        const glow3: [number, number, number] = tertiaryBin
          ? binToVibrantRgb(tertiaryBin, 0.62, 1.2)
          : hslToRgb(hue - 28, Math.min(0.94, Math.max(0.54, sat * 1.15)), 0.6);

        const strip = document.createElement('canvas');
        strip.width = 6;
        strip.height = 60;
        const sctx = strip.getContext('2d');
        if (sctx) {
          sctx.drawImage(img, 0, 0, 6, 60);
        }
        const palette: AlbumPalette = {
          textRgb: hslToRgb(hue, Math.min(1, Math.max(0.45, sat * 1.12)), 0.78),
          strongRgb: hslToRgb(hue, Math.min(1, Math.max(0.5, sat * 1.22)), 0.66),
          meshColors: [baseAnchor, hero1, hero2, glow3],
          streakDataUrl: strip.toDataURL('image/png'),
        };
        if (PALETTE_CACHE.size >= 24) {
          const oldest = PALETTE_CACHE.keys().next().value;
          if (oldest !== undefined) PALETTE_CACHE.delete(oldest);
        }
        PALETTE_CACHE.set(cacheKey, palette);
        cleanup();
        resolve(palette);
      } catch {
        cleanup();
        resolve(null);
      }
    };
    img.onerror = () => {
      cleanup();
      resolve(null);
    };
    img.src = dataUrl;
  });
}

export function createPreviewCoverSvg(title: string, c1: string, c2: string): string {
  const safe = title.replace(/[<>&"]/g, '');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160" viewBox="0 0 160 160">
    <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="${c1}"/><stop offset="100%" stop-color="${c2}"/></linearGradient></defs>
    <rect width="160" height="160" fill="url(#g)"/>
    <circle cx="80" cy="74" r="34" fill="rgba(255,255,255,0.22)"/>
    <circle cx="80" cy="74" r="12" fill="rgba(11,11,13,0.45)"/>
    <text x="80" y="138" text-anchor="middle" font-family="sans-serif" font-size="13" font-weight="600" fill="rgba(255,255,255,0.85)">${safe}</text>
  </svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}
