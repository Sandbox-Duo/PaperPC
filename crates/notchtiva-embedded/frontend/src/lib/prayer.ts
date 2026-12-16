export interface PrayerCity {
  name: string;
  lat: number;
  lon: number;
  tzOffsetHours: number;
}

export type PrayerMethod = 'Kemenag' | 'MWL' | 'ISNA';

export const PRAYER_CITIES: PrayerCity[] = [
  { name: 'Jakarta', lat: -6.2088, lon: 106.8456, tzOffsetHours: 7 },
  { name: 'Bandung', lat: -6.9175, lon: 107.6191, tzOffsetHours: 7 },
  { name: 'Surabaya', lat: -7.2575, lon: 112.7521, tzOffsetHours: 7 },
  { name: 'Yogyakarta', lat: -7.7956, lon: 110.3695, tzOffsetHours: 7 },
  { name: 'Medan', lat: 3.5952, lon: 98.6722, tzOffsetHours: 7 },
  { name: 'Makassar', lat: -5.1477, lon: 119.4327, tzOffsetHours: 8 },
  { name: 'Kuala Lumpur', lat: 3.139, lon: 101.6869, tzOffsetHours: 8 },
  { name: 'Singapore', lat: 1.3521, lon: 103.8198, tzOffsetHours: 8 },
  { name: 'Makkah', lat: 21.3891, lon: 39.8579, tzOffsetHours: 3 },
  { name: 'Tokyo', lat: 35.6762, lon: 139.6503, tzOffsetHours: 9 },
  { name: 'London', lat: 51.5074, lon: -0.1278, tzOffsetHours: 0 },
];

export interface PrayerScheduleItem {
  id: 'subuh' | 'dzuhur' | 'ashar' | 'maghrib' | 'isya';
  label: string;
  minutesFromMidnight: number;
  timeText: string;
}

export interface PrayerSnapshot {
  city: string;
  items: PrayerScheduleItem[];
  next: PrayerScheduleItem;
  minutesUntilNext: number;
  countdownText: string;
  segmentProgress: number;
  dayProgress: number;
  isDueNow: boolean;
}

const DEG2RAD = Math.PI / 180;
const RAD2DEG = 180 / Math.PI;

function dsin(d: number): number {
  return Math.sin(d * DEG2RAD);
}
function dcos(d: number): number {
  return Math.cos(d * DEG2RAD);
}
function dtan(d: number): number {
  return Math.tan(d * DEG2RAD);
}
function darcsin(x: number): number {
  return Math.asin(Math.max(-1, Math.min(1, x))) * RAD2DEG;
}
function darccos(x: number): number {
  return Math.acos(Math.max(-1, Math.min(1, x))) * RAD2DEG;
}
function darccot(x: number): number {
  return Math.atan(1 / x) * RAD2DEG;
}
function fixAngle(a: number): number {
  return a - 360 * Math.floor(a / 360);
}
function fixHour(h: number): number {
  return h - 24 * Math.floor(h / 24);
}

function julianDate(year: number, month: number, day: number): number {
  let y = year;
  let m = month;
  if (m <= 2) {
    y -= 1;
    m += 12;
  }
  const a = Math.floor(y / 100);
  const b = 2 - a + Math.floor(a / 4);
  return Math.floor(365.25 * (y + 4716)) + Math.floor(30.6001 * (m + 1)) + day + b - 1524.5;
}

function sunPosition(jd: number): { decl: number; eqTime: number } {
  const d = jd - 2451545.0;
  const g = fixAngle(357.529 + 0.98560028 * d);
  const q = fixAngle(280.459 + 0.98564736 * d);
  const l = fixAngle(q + 1.915 * dsin(g) + 0.02 * dsin(2 * g));
  const e = 23.439 - 0.00000036 * d;
  const ra = (Math.atan2(dcos(e) * dsin(l), dcos(l)) * RAD2DEG) / 15;
  const decl = darcsin(dsin(e) * dsin(l));
  const eqTime = q / 15 - fixHour(ra);
  return { decl, eqTime };
}

function hourAngleTime(jd: number, lat: number, angleDeg: number, afterNoon: boolean): number {
  const { decl, eqTime } = sunPosition(jd);
  const noon = fixHour(12 - eqTime);
  const num = -dsin(angleDeg) - dsin(lat) * dsin(decl);
  const den = dcos(lat) * dcos(decl);
  const t = darccos(num / den) / 15;
  return noon + (afterNoon ? t : -t);
}

function asrTime(jd: number, lat: number): number {
  const { decl, eqTime } = sunPosition(jd);
  const noon = fixHour(12 - eqTime);
  const angle = -darccot(1 + dtan(Math.abs(lat - decl)));
  const num = -dsin(angle) - dsin(lat) * dsin(decl);
  const den = dcos(lat) * dcos(decl);
  return noon + darccos(num / den) / 15;
}

function fmtMins(minsTotal: number): string {
  const wrapped = ((Math.round(minsTotal) % 1440) + 1440) % 1440;
  const h = Math.floor(wrapped / 60);
  const m = wrapped % 60;
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
}

export function computePrayerSnapshot(
  cityName: string,
  method: PrayerMethod,
  now: Date = new Date(),
): PrayerSnapshot {
  const city = PRAYER_CITIES.find((c) => c.name.toLowerCase() === cityName.toLowerCase()) || PRAYER_CITIES[0];
  const angles =
    method === 'Kemenag'
      ? { fajr: 20, isha: 18 }
      : method === 'ISNA'
        ? { fajr: 15, isha: 15 }
        : { fajr: 18, isha: 17 };

  const jd = julianDate(now.getFullYear(), now.getMonth() + 1, now.getDate()) - city.lon / (15 * 24);
  const { eqTime } = sunPosition(jd + 0.5);
  const offsetHours = city.tzOffsetHours - city.lon / 15;

  const toMinutes = (solarHour: number, extraMin = 0) =>
    Math.round((fixHour(solarHour + offsetHours)) * 60 + extraMin);

  const subuhM = toMinutes(hourAngleTime(jd + 5 / 24, city.lat, angles.fajr, false), 2);
  const dzuhurM = toMinutes(fixHour(12 - eqTime), 2);
  const asharM = toMinutes(asrTime(jd + 15 / 24, city.lat), 2);
  const maghribM = toMinutes(hourAngleTime(jd + 18 / 24, city.lat, 0.833, true), 2);
  const isyaM = toMinutes(hourAngleTime(jd + 19 / 24, city.lat, angles.isha, true), 2);

  const items: PrayerScheduleItem[] = [
    { id: 'subuh', label: 'Subuh', minutesFromMidnight: subuhM, timeText: fmtMins(subuhM) },
    { id: 'dzuhur', label: 'Dzuhur', minutesFromMidnight: dzuhurM, timeText: fmtMins(dzuhurM) },
    { id: 'ashar', label: 'Ashar', minutesFromMidnight: asharM, timeText: fmtMins(asharM) },
    { id: 'maghrib', label: 'Maghrib', minutesFromMidnight: maghribM, timeText: fmtMins(maghribM) },
    { id: 'isya', label: 'Isya', minutesFromMidnight: isyaM, timeText: fmtMins(isyaM) },
  ];

  const curMin = now.getHours() * 60 + now.getMinutes();
  let nextIdx = items.findIndex((p) => p.minutesFromMidnight > curMin);
  let prevMin: number;
  let nextItem: PrayerScheduleItem;
  let diffMin: number;

  if (nextIdx === -1) {
    nextItem = items[0];
    prevMin = items[items.length - 1].minutesFromMidnight;
    diffMin = 1440 - curMin + nextItem.minutesFromMidnight;
  } else {
    nextItem = items[nextIdx];
    prevMin = nextIdx === 0 ? items[items.length - 1].minutesFromMidnight - 1440 : items[nextIdx - 1].minutesFromMidnight;
    diffMin = nextItem.minutesFromMidnight - curMin;
  }

  const totalSpan = Math.max(1, nextIdx === -1 ? 1440 - prevMin + nextItem.minutesFromMidnight : nextItem.minutesFromMidnight - prevMin);
  const elapsed = nextIdx === -1 ? curMin - prevMin : curMin - prevMin;
  const segmentProgress = Math.max(0, Math.min(1, elapsed / totalSpan));
  const dayProgress = Math.max(0, Math.min(1, (curMin - subuhM) / Math.max(1, isyaM - subuhM)));
  const isDueNow = items.some((p) => p.minutesFromMidnight === curMin);

  const hrs = Math.floor(diffMin / 60);
  const mins = diffMin % 60;
  const countdownText = hrs > 0 ? `in ${hrs} h ${mins} min` : `in ${mins} min`;

  return {
    city: city.name,
    items,
    next: nextItem,
    minutesUntilNext: diffMin,
    countdownText,
    segmentProgress,
    dayProgress,
    isDueNow,
  };
}
