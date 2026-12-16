export const DEFAULT_USD_RATES: Record<string, number> = {
  USD: 1,
  IDR: 15850,
  EUR: 0.92,
  GBP: 0.79,
  JPY: 151.5,
  SGD: 1.34,
  MYR: 4.46,
  AUD: 1.53,
  SAR: 3.75,
  KRW: 1385,
  CNY: 7.24,
  THB: 34.8,
};

const TZ_OFFSETS_MIN: Record<string, number> = {
  UTC: 0,
  GMT: 0,
  WIB: 420,
  WITA: 480,
  WIT: 540,
  SGT: 480,
  JST: 540,
  KST: 540,
  EST: -300,
  EDT: -240,
  PST: -480,
  PDT: -420,
};

export interface FxRateCache {
  rates: Record<string, number>;
  updatedAtMs: number;
  isLive: boolean;
}

const FX_STORAGE_KEY = 'notchtiva.fx.v1';
const FX_TTL_MS = 6 * 60 * 60 * 1000;

export function loadCachedFxRates(): FxRateCache {
  try {
    const raw = localStorage.getItem(FX_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as FxRateCache;
      if (parsed?.rates?.IDR && parsed.updatedAtMs) {
        return {
          rates: { ...DEFAULT_USD_RATES, ...parsed.rates },
          updatedAtMs: parsed.updatedAtMs,
          isLive: true,
        };
      }
    }
  } catch {
    // Ignore invalid storage cache.
  }
  return { rates: { ...DEFAULT_USD_RATES }, updatedAtMs: 0, isLive: false };
}

export async function fetchLiveFxRates(force = false): Promise<FxRateCache> {
  const cached = loadCachedFxRates();
  if (!force && cached.isLive && Date.now() - cached.updatedAtMs < FX_TTL_MS) {
    return cached;
  }
  try {
    const res = await fetch('https://open.er-api.com/v6/latest/USD');
    if (!res.ok) return cached;
    const data = (await res.json()) as { result?: string; rates?: Record<string, number> };
    if (data?.result !== 'success' || !data.rates) return cached;
    const nextRates: Record<string, number> = { ...DEFAULT_USD_RATES };
    for (const code of Object.keys(DEFAULT_USD_RATES)) {
      const val = data.rates[code];
      if (typeof val === 'number' && Number.isFinite(val) && val > 0) {
        nextRates[code] = val;
      }
    }
    const fresh: FxRateCache = { rates: nextRates, updatedAtMs: Date.now(), isLive: true };
    try {
      localStorage.setItem(FX_STORAGE_KEY, JSON.stringify(fresh));
    } catch {
      // Ignore quota issues.
    }
    return fresh;
  } catch {
    return cached;
  }
}

export interface QuickEvalResult {
  kind: 'math' | 'currency' | 'unit' | 'time';
  display: string;
  copyValue: string;
  note: string;
}

function expandShorthandNumbers(raw: string): string {
  // Expand "2jt" / "1.5jt" -> 1500000 and "50k" / "25rb" -> 25000 without touching km/kg/kb.
  return raw
    .replace(/(\d+(?:[.,]\d+)?)\s*(?:jt|juta)\b/gi, (_, num: string) => {
      const v = Number(num.replace(',', '.'));
      return Number.isFinite(v) ? String(v * 1_000_000) : num;
    })
    .replace(/(\d+(?:[.,]\d+)?)\s*(?:rb|ribu|k)\b(?![a-z])/gi, (_, num: string) => {
      const v = Number(num.replace(',', '.'));
      return Number.isFinite(v) ? String(v * 1_000) : num;
    });
}

function parseNumericToken(token: string): number {
  const expanded = expandShorthandNumbers(token).replace(/,/g, '').trim();
  const n = Number(expanded);
  return Number.isFinite(n) ? n : NaN;
}

function safeEvalArithmetic(rawExpr: string): number | null {
  const prepped = expandShorthandNumbers(rawExpr)
    .replace(/,/g, '')
    .replace(/\u00d7|\u2715/g, '*')
    .replace(/\u00f7/g, '/')
    .replace(/(\d+(?:\.\d+)?)%\s+(?:of|dari)\s+(\d+(?:\.\d+)?)/gi, '($2*($1/100))')
    .replace(/([0-9.)]+)\s*([+-])\s*(\d+(?:\.\d+)?)%/g, '($1*(1$2($3/100)))')
    .replace(/(\d+(?:\.\d+)?)%/g, '($1/100)')
    .replace(/(\d)\s*[xX]\s*(\d)/g, '$1*$2')
    .trim();

  if (!prepped || !/^[0-9+\-*/().\s]+$/.test(prepped)) return null;
  try {
    const fn = new Function(`"use strict"; return (${prepped});`);
    const out = fn();
    if (typeof out !== 'number' || !Number.isFinite(out)) return null;
    return out;
  } catch {
    return null;
  }
}

export function evaluateQuickCommand(
  raw: string,
  fxRates: Record<string, number> = DEFAULT_USD_RATES,
  isLiveRates = false,
): QuickEvalResult | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const expr = trimmed.endsWith('=') ? trimmed.slice(0, -1).trim() : trimmed;
  if (!expr) return null;

  // 1. Timezone conversion: "14:00 utc to wib" or "now wib to est".
  const tzMatch = expr.match(/^(now|\d{1,2}(?::\d{2})?)\s*([a-z]{3,4})\s+(?:to|in)\s+([a-z]{3,4})$/i);
  if (tzMatch) {
    const timePart = tzMatch[1].toLowerCase();
    const fromTz = tzMatch[2].toUpperCase();
    const toTz = tzMatch[3].toUpperCase();
    if (fromTz in TZ_OFFSETS_MIN && toTz in TZ_OFFSETS_MIN) {
      let totalMin: number;
      if (timePart === 'now') {
        const d = new Date();
        totalMin = d.getUTCHours() * 60 + d.getUTCMinutes() + TZ_OFFSETS_MIN[fromTz];
      } else {
        const [hStr, mStr] = timePart.split(':');
        const h = Number(hStr);
        const m = mStr ? Number(mStr) : 0;
        if (h < 0 || h > 23 || m < 0 || m > 59) return null;
        totalMin = h * 60 + m;
      }
      const shifted = totalMin + (TZ_OFFSETS_MIN[toTz] - TZ_OFFSETS_MIN[fromTz]);
      const dayDelta = Math.floor(shifted / 1440);
      const norm = ((shifted % 1440) + 1440) % 1440;
      const outH = String(Math.floor(norm / 60)).padStart(2, '0');
      const outM = String(norm % 60).padStart(2, '0');
      const dayTag = dayDelta > 0 ? ' (+1d)' : dayDelta < 0 ? ' (-1d)' : '';
      const label = `${outH}:${outM} ${toTz}${dayTag}`;
      return {
        kind: 'time',
        display: label,
        copyValue: `${outH}:${outM} ${toTz}`,
        note: `${fromTz} to ${toTz}`,
      };
    }
  }

  // 2. Currency conversion: "100 usd to idr", "1.5jt idr to usd", "50k idr in sgd".
  const curMatch = expr.match(
    /^(\d+(?:[.,]\d+)?(?:\s*(?:jt|juta|rb|ribu|k))?)\s*([a-zA-Z]{3})\s+(?:to|in)\s+([a-zA-Z]{3})$/i,
  );
  if (curMatch) {
    const amount = parseNumericToken(curMatch[1]);
    const from = curMatch[2].toUpperCase();
    const to = curMatch[3].toUpperCase();
    if (Number.isFinite(amount) && fxRates[from] && fxRates[to]) {
      const converted = (amount / fxRates[from]) * fxRates[to];
      const noDecimals = to === 'IDR' || to === 'JPY' || to === 'KRW';
      const formatted = noDecimals
        ? Math.round(converted).toLocaleString('en-US')
        : converted.toLocaleString('en-US', { maximumFractionDigits: 2 });
      const label = to === 'IDR' ? `Rp ${formatted}` : `${formatted} ${to}`;
      return {
        kind: 'currency',
        display: label,
        copyValue: noDecimals ? String(Math.round(converted)) : formatted.replace(/,/g, ''),
        note: `${isLiveRates ? 'Live rate' : 'Ref rate'} (${from} to ${to})`,
      };
    }
  }

  // 3. Unit conversions (Temp, Length, Weight, CSS, Storage, Speed).
  const unitMatch = expr.match(
    /^(-?\d+(?:[.,]\d+)?)\s*(c|f|km|mi|m|ft|cm|in|inch|kg|lb|g|oz|px|rem|tb|gb|mb|kb|kmh|mph)\s+(?:to|in)\s+(c|f|km|mi|m|ft|cm|in|inch|kg|lb|g|oz|px|rem|tb|gb|mb|kb|kmh|mph)$/i,
  );
  if (unitMatch) {
    const v = Number(unitMatch[1].replace(',', '.'));
    const normUnit = (u: string) => (u.toLowerCase() === 'inch' ? 'in' : u.toLowerCase());
    const from = normUnit(unitMatch[2]);
    const to = normUnit(unitMatch[3]);
    let res: number | null = null;
    if (from === 'c' && to === 'f') res = (v * 9) / 5 + 32;
    else if (from === 'f' && to === 'c') res = ((v - 32) * 5) / 9;
    else if (from === 'km' && to === 'mi') res = v * 0.621371;
    else if (from === 'mi' && to === 'km') res = v * 1.60934;
    else if (from === 'm' && to === 'ft') res = v * 3.28084;
    else if (from === 'ft' && to === 'm') res = v / 3.28084;
    else if (from === 'cm' && to === 'in') res = v / 2.54;
    else if (from === 'in' && to === 'cm') res = v * 2.54;
    else if (from === 'kg' && to === 'lb') res = v * 2.20462;
    else if (from === 'lb' && to === 'kg') res = v / 2.20462;
    else if (from === 'g' && to === 'oz') res = v * 0.035274;
    else if (from === 'oz' && to === 'g') res = v / 0.035274;
    else if (from === 'px' && to === 'rem') res = v / 16;
    else if (from === 'rem' && to === 'px') res = v * 16;
    else if (from === 'tb' && to === 'gb') res = v * 1024;
    else if (from === 'gb' && to === 'tb') res = v / 1024;
    else if (from === 'gb' && to === 'mb') res = v * 1024;
    else if (from === 'mb' && to === 'gb') res = v / 1024;
    else if (from === 'mb' && to === 'kb') res = v * 1024;
    else if (from === 'kb' && to === 'mb') res = v / 1024;
    else if (from === 'kmh' && to === 'mph') res = v * 0.621371;
    else if (from === 'mph' && to === 'kmh') res = v * 1.60934;

    if (res != null) {
      const formatted = res.toLocaleString('en-US', { maximumFractionDigits: 3 });
      return {
        kind: 'unit',
        display: `${formatted} ${to}`,
        copyValue: formatted.replace(/,/g, ''),
        note: `Unit conversion (${from} to ${to})`,
      };
    }
  }

  // 4. Arithmetic & percentage calculator.
  if (trimmed.endsWith('=') || /[+\-*/%]/.test(expr) || /\d+(?:jt|rb|k)\b/i.test(expr)) {
    const val = safeEvalArithmetic(expr);
    if (val != null) {
      const formatted = Number.isInteger(val)
        ? val.toLocaleString('en-US')
        : Number(val.toFixed(4)).toLocaleString('en-US', { maximumFractionDigits: 4 });
      return {
        kind: 'math',
        display: formatted,
        copyValue: String(Number(val.toFixed(6))),
        note: 'Click to copy result',
      };
    }
  }

  return null;
}
