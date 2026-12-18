import test from 'node:test';
import assert from 'node:assert/strict';
import {
  formatGmtOffset,
  GEO_COORDS,
  GEO_PRESETS,
  languagesFor,
  presetForCountry,
  sanitizeAcceptLanguage,
  sanitizeLocale,
  sanitizeTimezone,
  timezoneOffsetMinutes,
  wallTimeToUtcMs,
} from '../src/shared/tz-math.js';

test('sanitizers block invalid timezones and locales', () => {
  assert.equal(sanitizeTimezone('America/New_York'), 'America/New_York');
  assert.equal(sanitizeTimezone('Invalid/Zone;alert(1)'), 'UTC');
  assert.equal(sanitizeTimezone(''), 'UTC');

  assert.equal(sanitizeLocale('en-GB'), 'en-GB');
  assert.equal(sanitizeLocale('fa;q=0.9\r\nX-Inject: 1'), 'en-US');
  assert.equal(sanitizeAcceptLanguage('en-US,en;q=0.9', 'en-US'), 'en-US,en;q=0.9');
  assert.deepEqual(languagesFor('en-US'), ['en-US', 'en']);
});

test('DST-aware offset and wallTimeToUtcMs calculations', () => {
  // 2026-01-15 12:00 UTC in America/New_York is EST (UTC-5 => offset +300)
  const winterUtc = Date.UTC(2026, 0, 15, 12, 0, 0);
  assert.equal(timezoneOffsetMinutes(winterUtc, 'America/New_York'), 300);
  assert.equal(formatGmtOffset(300), 'GMT-0500');

  // 2026-07-15 12:00 UTC in America/New_York is EDT (UTC-4 => offset +240)
  const summerUtc = Date.UTC(2026, 6, 15, 12, 0, 0);
  assert.equal(timezoneOffsetMinutes(summerUtc, 'America/New_York'), 240);
  assert.equal(formatGmtOffset(240), 'GMT-0400');

  const roundTrip = wallTimeToUtcMs(2026, 0, 15, 7, 0, 0, 0, 'America/New_York');
  assert.equal(roundTrip, winterUtc);
});

test('all global GEO_PRESETS validate cleanly with Intl.DateTimeFormat and cover worldwide countries', () => {
  const entries = Object.entries(GEO_PRESETS);
  assert.equal(entries.length >= 245, true);
  for (const [code, preset] of entries) {
    assert.equal(sanitizeTimezone(preset.timezone), preset.timezone, `Invalid TZ for ${code}: ${preset.timezone}`);
    assert.equal(sanitizeLocale(preset.locale), preset.locale, `Invalid locale for ${code}: ${preset.locale}`);
    assert.ok(preset.acceptLanguage.includes(preset.locale));
    if (code !== 'US-WEST') {
      assert.ok(Array.isArray(GEO_COORDS[code]), `Missing coords for ${code}`);
    }
  }
  assert.equal(presetForCountry('PL').timezone, 'Europe/Warsaw');
  assert.equal(presetForCountry('AL').timezone, 'Europe/Tirane');
  assert.equal(presetForCountry('BR').timezone, 'America/Sao_Paulo');
  assert.equal(presetForCountry('KR').timezone, 'Asia/Seoul');
});
