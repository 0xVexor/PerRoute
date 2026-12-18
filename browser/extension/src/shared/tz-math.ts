/** Pure IANA timezone math and sanitization shared by the Location Shield and tests. */

export interface WallParts {
  year: number;
  /** 0-based month (0..11), matching Date.prototype.getMonth(). */
  month0: number;
  day: number;
  /** 0 (Sun) .. 6 (Sat), matching Date.prototype.getDay(). */
  weekday: number;
  weekdayName: string;
  monthName: string;
  hour: number;
  minute: number;
  second: number;
  millisecond: number;
}

export interface ShieldConfig {
  timezone: string;
  locale: string;
  acceptLanguage: string;
  country?: string;
}

const WEEKDAY_NAMES = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'] as const;
const MONTH_NAMES = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'] as const;

export function sanitizeTimezone(raw: unknown, DateTimeFormatCtor: typeof Intl.DateTimeFormat = Intl.DateTimeFormat): string {
  if (typeof raw !== 'string') return 'UTC';
  const s = raw.trim();
  if (!s || s.length > 64 || s.startsWith('/') || s.endsWith('/') || s.includes('..') || !/^[A-Za-z0-9_/+-]+$/.test(s)) {
    return 'UTC';
  }
  try {
    new DateTimeFormatCtor('en-US', { timeZone: s });
    return s;
  } catch {
    return 'UTC';
  }
}

export function sanitizeLocale(raw: unknown): string {
  if (typeof raw !== 'string') return 'en-US';
  const s = raw.trim();
  if (!/^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8}){0,3}$/.test(s)) return 'en-US';
  return s;
}

export function sanitizeAcceptLanguage(raw: unknown, fallbackLocale = 'en-US'): string {
  const loc = sanitizeLocale(fallbackLocale);
  if (typeof raw !== 'string') return `${loc},en;q=0.9`;
  const s = raw.trim();
  if (!s || s.length > 96 || !/^[A-Za-z0-9,;=. -]+$/.test(s)) return `${loc},en;q=0.9`;
  return s;
}

export function languagesFor(locale: string): readonly string[] {
  const clean = sanitizeLocale(locale);
  const base = clean.split('-')[0].toLowerCase();
  const list = base && base !== clean.toLowerCase() ? [clean, base] : [clean];
  return Object.freeze(list);
}

export function localDateParts(utcMs: number, timeZone: string, DateTimeFormatCtor: typeof Intl.DateTimeFormat = Intl.DateTimeFormat): WallParts {
  const fmt = new DateTimeFormatCtor('en-US', {
    timeZone,
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
    hour: 'numeric',
    minute: 'numeric',
    second: 'numeric',
    hourCycle: 'h23',
  });
  const map: Record<string, number> = {};
  for (const p of fmt.formatToParts(utcMs)) {
    if (p.type !== 'literal') map[p.type] = Number(p.value);
  }
  const year = map.year ?? 1970;
  const month0 = (map.month ?? 1) - 1;
  const day = map.day ?? 1;
  const hour = (map.hour ?? 0) % 24;
  const minute = map.minute ?? 0;
  const second = map.second ?? 0;
  const msMod = ((utcMs % 1000) + 1000) % 1000;
  const wallUtc = Date.UTC(year, month0, day, hour, minute, second);
  const weekday = new Date(wallUtc).getUTCDay();
  return {
    year,
    month0,
    day,
    weekday,
    weekdayName: WEEKDAY_NAMES[weekday],
    monthName: MONTH_NAMES[month0] ?? 'Jan',
    hour,
    minute,
    second,
    millisecond: msMod,
  };
}

/** Matches `Date.prototype.getTimezoneOffset()` (`UTC - local` in minutes). */
export function timezoneOffsetMinutes(utcMs: number, timeZone: string, DateTimeFormatCtor: typeof Intl.DateTimeFormat = Intl.DateTimeFormat): number {
  if (!Number.isFinite(utcMs)) return Number.NaN;
  const p = localDateParts(utcMs, timeZone, DateTimeFormatCtor);
  const wallUtc = Date.UTC(p.year, p.month0, p.day, p.hour, p.minute, p.second);
  const utcFloorSec = utcMs - (((utcMs % 1000) + 1000) % 1000);
  const diffMin = Math.round((wallUtc - utcFloorSec) / 60_000);
  // Avoid `-0` in JS comparisons while keeping exact integer offset.
  return diffMin === 0 ? 0 : -diffMin;
}

/** Converts wall-clock components in `timeZone` back to UTC epoch milliseconds. */
export function wallTimeToUtcMs(
  year: number,
  month0: number,
  day: number,
  hour: number,
  minute: number,
  second: number,
  millisecond: number,
  timeZone: string,
  DateTimeFormatCtor: typeof Intl.DateTimeFormat = Intl.DateTimeFormat,
): number {
  const wallUtc = Date.UTC(year, month0, day, hour, minute, second, millisecond);
  if (!Number.isFinite(wallUtc)) return Number.NaN;
  const firstOffset = timezoneOffsetMinutes(wallUtc, timeZone, DateTimeFormatCtor);
  const guess = wallUtc + firstOffset * 60_000;
  const secondOffset = timezoneOffsetMinutes(guess, timeZone, DateTimeFormatCtor);
  return wallUtc + secondOffset * 60_000;
}

export function formatGmtOffset(offsetMinutes: number): string {
  // JS getTimezoneOffset() is negative ahead of UTC (e.g. -60 for GMT+0100).
  const eastMinutes = -offsetMinutes;
  const sign = eastMinutes >= 0 ? '+' : '-';
  const abs = Math.abs(Math.round(eastMinutes));
  const hh = String(Math.floor(abs / 60)).padStart(2, '0');
  const mm = String(abs % 60).padStart(2, '0');
  return `GMT${sign}${hh}${mm}`;
}

export function longTimeZoneName(utcMs: number, timeZone: string, DateTimeFormatCtor: typeof Intl.DateTimeFormat = Intl.DateTimeFormat): string {
  try {
    const parts = new DateTimeFormatCtor('en-US', { timeZone, timeZoneName: 'long' }).formatToParts(utcMs);
    return parts.find((p) => p.type === 'timeZoneName')?.value ?? timeZone;
  } catch {
    return timeZone;
  }
}

export function formatV8DateParts(utcMs: number, timeZone: string, DateTimeFormatCtor: typeof Intl.DateTimeFormat = Intl.DateTimeFormat): { datePart: string; timePart: string } {
  const p = localDateParts(utcMs, timeZone, DateTimeFormatCtor);
  const offset = timezoneOffsetMinutes(utcMs, timeZone, DateTimeFormatCtor);
  const dd = String(p.day).padStart(2, '0');
  const yyyy = p.year < 0 ? `-${String(Math.abs(p.year)).padStart(4, '0')}` : String(p.year).padStart(4, '0');
  const hh = String(p.hour).padStart(2, '0');
  const mm = String(p.minute).padStart(2, '0');
  const ss = String(p.second).padStart(2, '0');
  const datePart = `${p.weekdayName} ${p.monthName} ${dd} ${yyyy}`;
  const timePart = `${hh}:${mm}:${ss} ${formatGmtOffset(offset)} (${longTimeZoneName(utcMs, timeZone, DateTimeFormatCtor)})`;
  return { datePart, timePart };
}
