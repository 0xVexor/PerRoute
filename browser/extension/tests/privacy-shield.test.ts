import { describe, expect, it } from 'vitest';
import {
  formatGmtOffset,
  formatV8DateParts,
  languagesFor,
  localDateParts,
  sanitizeAcceptLanguage,
  sanitizeLocale,
  sanitizeTimezone,
  timezoneOffsetMinutes,
  wallTimeToUtcMs,
} from '../src/shared/tz-math';

describe('Location Shield timezone & locale math', () => {
  it('computes consistent IANA offsets including winter and DST transitions', () => {
    // 2026-01-15T12:00:00Z: Berlin CET (UTC+1 -> JS getTimezoneOffset = -60)
    const winterMs = Date.UTC(2026, 0, 15, 12, 0, 0);
    expect(timezoneOffsetMinutes(winterMs, 'Europe/Berlin')).toBe(-60);
    expect(formatGmtOffset(-60)).toBe('GMT+0100');
    const berlinWinter = localDateParts(winterMs, 'Europe/Berlin');
    expect(berlinWinter.hour).toBe(13);

    // 2026-07-15T12:00:00Z: Berlin CEST (UTC+2 -> JS getTimezoneOffset = -120)
    const summerMs = Date.UTC(2026, 6, 15, 12, 0, 0);
    expect(timezoneOffsetMinutes(summerMs, 'Europe/Berlin')).toBe(-120);
    expect(formatGmtOffset(-120)).toBe('GMT+0200');

    // New York winter EST (UTC-5 -> JS getTimezoneOffset = +300)
    expect(timezoneOffsetMinutes(winterMs, 'America/New_York')).toBe(300);
    expect(formatGmtOffset(300)).toBe('GMT-0500');
    expect(localDateParts(winterMs, 'America/New_York').hour).toBe(7);
  });

  it('round-trips wall-clock components back to exact UTC epoch ms', () => {
    const original = Date.UTC(2026, 6, 15, 18, 45, 12, 345);
    const p = localDateParts(original, 'America/Los_Angeles');
    const roundTrip = wallTimeToUtcMs(p.year, p.month0, p.day, p.hour, p.minute, p.second, p.millisecond, 'America/Los_Angeles');
    expect(roundTrip).toBe(original);
  });

  it('formats V8 Date strings consistently with the active timezone', () => {
    const utcMs = Date.UTC(2026, 11, 6, 12, 18, 33);
    const formatted = formatV8DateParts(utcMs, 'Europe/Berlin');
    expect(formatted.datePart).toBe('Sun Dec 06 2026');
    expect(formatted.timePart).toMatch(/^13:18:33 GMT\+0100 \(.+\)$/);
  });

  it('sanitizes injected or malformed timezone and locale values safely', () => {
    expect(sanitizeTimezone('America/Los_Angeles')).toBe('America/Los_Angeles');
    expect(sanitizeTimezone('Europe/Berlin";evil')).toBe('UTC');
    expect(sanitizeTimezone('../Etc/UTC')).toBe('UTC');
    expect(sanitizeTimezone('Not/A_Real_Zone')).toBe('UTC');

    expect(sanitizeLocale('en-GB')).toBe('en-GB');
    expect(sanitizeLocale('en-US\r\nX-Injected: 1')).toBe('en-US');
    expect(languagesFor('en-GB')).toEqual(['en-GB', 'en']);
    expect(sanitizeAcceptLanguage('bad\nheader', 'en-US')).toBe('en-US,en;q=0.9');
  });
});
