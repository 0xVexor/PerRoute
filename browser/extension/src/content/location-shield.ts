// Document-start MAIN-world Location Shield: ensures websites and iframes observe the active exit
// timezone, locale and denied geolocation instead of the host OS settings.
import {
  formatV8DateParts,
  languagesFor,
  localDateParts,
  sanitizeAcceptLanguage,
  sanitizeLocale,
  sanitizeTimezone,
  timezoneOffsetMinutes,
  wallTimeToUtcMs,
} from '../shared/tz-math';

(() => {
  const OrigDateTimeFormat = Intl.DateTimeFormat;
  const OrigDate = Date;
  const origGetTime = Date.prototype.getTime;
  const origSetTime = Date.prototype.setTime;
  const origGetUTCMilliseconds = Date.prototype.getUTCMilliseconds;
  const origToLocaleString = Date.prototype.toLocaleString;
  const origToLocaleDateString = Date.prototype.toLocaleDateString;
  const origToLocaleTimeString = Date.prototype.toLocaleTimeString;

  const INTERNAL_ENTRIES = new Set(['pr_tz', 'pr_loc']);

  function readShieldFromCarrier(): { tz: string; locale: string } {
    let rawTz: unknown;
    let rawLoc: unknown;
    try {
      const nav = performance.getEntriesByType('navigation')[0] as PerformanceNavigationTiming | undefined;
      const timing = nav?.serverTiming;
      if (timing) {
        for (const entry of timing) {
          if (entry.name === 'pr_tz') rawTz = entry.description;
          else if (entry.name === 'pr_loc') rawLoc = entry.description;
        }
      }
    } catch {
      /* ignore unavailable performance timing */
    }
    if (!rawTz) {
      // Fallback for same-origin about:blank / srcdoc / blob subframes.
      for (const rel of [window.parent, window.opener] as (Window | null)[]) {
        if (!rel || rel === window) continue;
        try {
          const parentTz = rel.Intl?.DateTimeFormat?.().resolvedOptions?.().timeZone;
          const parentLoc = rel.navigator?.language;
          if (parentTz) {
            rawTz = parentTz;
            rawLoc = parentLoc;
            break;
          }
        } catch {
          /* cross-origin parent/opener */
        }
      }
    }
    // Fail closed to UTC / en-US so host timezone/locale never leak even without headers.
    const tz = sanitizeTimezone(rawTz, OrigDateTimeFormat);
    const locale = sanitizeLocale(rawLoc);
    return { tz, locale };
  }

  const { tz: activeTz, locale: activeLocale } = readShieldFromCarrier();
  const activeLanguages = languagesFor(activeLocale);

  // Strip internal pr_tz / pr_loc Server-Timing carrier entries from page-visible Performance APIs.
  try {
    const serverTimingDesc = Object.getOwnPropertyDescriptor(PerformanceNavigationTiming.prototype, 'serverTiming');
    if (serverTimingDesc?.get) {
      const origGetter = serverTimingDesc.get;
      Object.defineProperty(PerformanceNavigationTiming.prototype, 'serverTiming', {
        configurable: true,
        enumerable: serverTimingDesc.enumerable ?? true,
        get() {
          const list = origGetter.call(this);
          return Array.isArray(list) ? list.filter((e) => !INTERNAL_ENTRIES.has(e?.name)) : list;
        },
      });
    }
    const origGetEntriesByName = Performance.prototype.getEntriesByName;
    Performance.prototype.getEntriesByName = function (name: string, type?: string) {
      return INTERNAL_ENTRIES.has(name) ? [] : origGetEntriesByName.call(this, name, type);
    };
  } catch {
    /* read-only Performance properties in hardened contexts */
  }

  // Wrap Intl.DateTimeFormat so resolvedOptions().timeZone and formatting default to activeTz.
  function PatchedDateTimeFormat(
    this: unknown,
    locales?: Intl.LocalesArgument,
    options?: Intl.DateTimeFormatOptions,
  ) {
    const useLoc = locales === undefined ? activeLocale : locales;
    const useOpts = options?.timeZone === undefined ? { ...options, timeZone: activeTz } : options;
    return new OrigDateTimeFormat(useLoc, useOpts);
  }
  PatchedDateTimeFormat.prototype = OrigDateTimeFormat.prototype;
  PatchedDateTimeFormat.supportedLocalesOf = OrigDateTimeFormat.supportedLocalesOf.bind(OrigDateTimeFormat);
  Object.defineProperty(PatchedDateTimeFormat, 'name', { value: 'DateTimeFormat' });
  Intl.DateTimeFormat = PatchedDateTimeFormat as unknown as typeof Intl.DateTimeFormat;

  const origResolvedOptions = OrigDateTimeFormat.prototype.resolvedOptions;
  OrigDateTimeFormat.prototype.resolvedOptions = function () {
    const res = origResolvedOptions.call(this);
    if (!res.timeZone) res.timeZone = activeTz;
    return res;
  };

  // Default locales on other Intl formatters so OS locale (e.g. fa-IR) does not leak via Intl.*.
  for (const name of ['NumberFormat', 'RelativeTimeFormat', 'PluralRules', 'Collator', 'ListFormat', 'DisplayNames'] as const) {
    const Orig = (Intl as unknown as Record<string, any>)[name];
    if (typeof Orig !== 'function') continue;
    const Wrapped = function (this: unknown, locales?: unknown, options?: unknown) {
      return new Orig(locales === undefined ? activeLocale : locales, options);
    };
    Wrapped.prototype = Orig.prototype;
    if (typeof Orig.supportedLocalesOf === 'function') {
      Wrapped.supportedLocalesOf = Orig.supportedLocalesOf.bind(Orig);
    }
    Object.defineProperty(Wrapped, 'name', { value: name });
    (Intl as unknown as Record<string, unknown>)[name] = Wrapped;
  }

  // Keep every local Date.prototype getter, setter and string formatter consistent with activeTz.
  function partsOf(d: Date) {
    return localDateParts(origGetTime.call(d), activeTz, OrigDateTimeFormat);
  }

  Date.prototype.getTimezoneOffset = function () {
    return timezoneOffsetMinutes(origGetTime.call(this), activeTz, OrigDateTimeFormat);
  };
  Date.prototype.getFullYear = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).year;
  };
  Date.prototype.getYear = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).year - 1900;
  };
  Date.prototype.getMonth = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).month0;
  };
  Date.prototype.getDate = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).day;
  };
  Date.prototype.getDay = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).weekday;
  };
  Date.prototype.getHours = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).hour;
  };
  Date.prototype.getMinutes = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).minute;
  };
  Date.prototype.getSeconds = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? Number.NaN : partsOf(this).second;
  };

  function applyWall(
    d: Date,
    year?: number,
    month0?: number,
    day?: number,
    hour?: number,
    minute?: number,
    second?: number,
    millisecond?: number,
  ): number {
    const cur = partsOf(d);
    const utc = wallTimeToUtcMs(
      year ?? cur.year,
      month0 ?? cur.month0,
      day ?? cur.day,
      hour ?? cur.hour,
      minute ?? cur.minute,
      second ?? cur.second,
      millisecond ?? origGetUTCMilliseconds.call(d),
      activeTz,
      OrigDateTimeFormat,
    );
    return origSetTime.call(d, utc);
  }

  Date.prototype.setMilliseconds = function (ms: number) {
    return applyWall(this, undefined, undefined, undefined, undefined, undefined, undefined, ms);
  };
  Date.prototype.setSeconds = function (s: number, ms?: number) {
    return applyWall(this, undefined, undefined, undefined, undefined, undefined, s, arguments.length >= 2 ? ms : undefined);
  };
  Date.prototype.setMinutes = function (m: number, s?: number, ms?: number) {
    return applyWall(
      this,
      undefined,
      undefined,
      undefined,
      undefined,
      m,
      arguments.length >= 2 ? s : undefined,
      arguments.length >= 3 ? ms : undefined,
    );
  };
  Date.prototype.setHours = function (h: number, m?: number, s?: number, ms?: number) {
    return applyWall(
      this,
      undefined,
      undefined,
      undefined,
      h,
      arguments.length >= 2 ? m : undefined,
      arguments.length >= 3 ? s : undefined,
      arguments.length >= 4 ? ms : undefined,
    );
  };
  Date.prototype.setDate = function (day: number) {
    return applyWall(this, undefined, undefined, day);
  };
  Date.prototype.setMonth = function (month0: number, day?: number) {
    return applyWall(this, undefined, month0, arguments.length >= 2 ? day : undefined);
  };
  Date.prototype.setFullYear = function (year: number, month0?: number, day?: number) {
    return applyWall(
      this,
      year,
      arguments.length >= 2 ? month0 : undefined,
      arguments.length >= 3 ? day : undefined,
    );
  };

  Date.prototype.toDateString = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? 'Invalid Date' : formatV8DateParts(t, activeTz, OrigDateTimeFormat).datePart;
  };
  Date.prototype.toTimeString = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? 'Invalid Date' : formatV8DateParts(t, activeTz, OrigDateTimeFormat).timePart;
  };
  Date.prototype.toString = function () {
    const t = origGetTime.call(this);
    if (Number.isNaN(t)) return 'Invalid Date';
    const { datePart, timePart } = formatV8DateParts(t, activeTz, OrigDateTimeFormat);
    return `${datePart} ${timePart}`;
  };

  const withLocaleTz = (locales?: Intl.LocalesArgument, options?: Intl.DateTimeFormatOptions): [Intl.LocalesArgument, Intl.DateTimeFormatOptions] => [
    locales === undefined ? activeLocale : locales,
    options?.timeZone === undefined ? { ...options, timeZone: activeTz } : options,
  ];
  Date.prototype.toLocaleString = function (locales?: Intl.LocalesArgument, options?: Intl.DateTimeFormatOptions) {
    const [l, o] = withLocaleTz(locales, options);
    return origToLocaleString.call(this, l, o);
  };
  Date.prototype.toLocaleDateString = function (locales?: Intl.LocalesArgument, options?: Intl.DateTimeFormatOptions) {
    const [l, o] = withLocaleTz(locales, options);
    return origToLocaleDateString.call(this, l, o);
  };
  Date.prototype.toLocaleTimeString = function (locales?: Intl.LocalesArgument, options?: Intl.DateTimeFormatOptions) {
    const [l, o] = withLocaleTz(locales, options);
    return origToLocaleTimeString.call(this, l, o);
  };

  // Override Date(y, m, ...) multi-arg constructor so local wall components resolve in activeTz.
  const PatchedDate = function (this: unknown, ...args: unknown[]) {
    if (!(this instanceof PatchedDate)) {
      return new OrigDate().toString();
    }
    if (args.length <= 1) {
      return args.length === 0 ? new OrigDate() : new OrigDate(args[0] as string | number | Date);
    }
    const utc = wallTimeToUtcMs(
      Number(args[0]) >= 0 && Number(args[0]) <= 99 ? 1900 + Math.trunc(Number(args[0])) : Number(args[0]),
      Number(args[1] ?? 0),
      args.length >= 3 ? Number(args[2]) : 1,
      args.length >= 4 ? Number(args[3]) : 0,
      args.length >= 5 ? Number(args[4]) : 0,
      args.length >= 6 ? Number(args[5]) : 0,
      args.length >= 7 ? Number(args[6]) : 0,
      activeTz,
      OrigDateTimeFormat,
    );
    return new OrigDate(utc);
  } as unknown as DateConstructor;
  PatchedDate.prototype = OrigDate.prototype;
  PatchedDate.now = OrigDate.now.bind(OrigDate);
  PatchedDate.parse = OrigDate.parse.bind(OrigDate);
  PatchedDate.UTC = OrigDate.UTC.bind(OrigDate);
  Object.setPrototypeOf(PatchedDate, OrigDate);
  globalThis.Date = PatchedDate;

  // Match Navigator language / languages to Accept-Language.
  try {
    Object.defineProperty(Navigator.prototype, 'language', {
      configurable: true,
      enumerable: true,
      get: () => activeLocale,
    });
    Object.defineProperty(Navigator.prototype, 'languages', {
      configurable: true,
      enumerable: true,
      get: () => activeLanguages,
    });
  } catch {
    /* ignore locked Navigator getters */
  }

  // Block Web Geolocation API so Wi-Fi/GPS lookups cannot expose physical coordinates.
  try {
    const deniedError = (): GeolocationPositionError => ({
      code: 1,
      message: 'User denied Geolocation',
      PERMISSION_DENIED: 1,
      POSITION_UNAVAILABLE: 2,
      TIMEOUT: 3,
    });
    if (typeof Geolocation !== 'undefined') {
      Geolocation.prototype.getCurrentPosition = function (_ok: PositionCallback, err?: PositionErrorCallback | null) {
        if (typeof err === 'function') queueMicrotask(() => err(deniedError()));
      };
      Geolocation.prototype.watchPosition = function (_ok: PositionCallback, err?: PositionErrorCallback | null) {
        if (typeof err === 'function') queueMicrotask(() => err(deniedError()));
        return 0;
      };
      Geolocation.prototype.clearWatch = function () {};
    }
    if (typeof Permissions !== 'undefined' && typeof Permissions.prototype.query === 'function') {
      const origQuery = Permissions.prototype.query;
      Permissions.prototype.query = async function (desc: PermissionDescriptor) {
        if (desc?.name === 'geolocation') {
          return {
            name: 'geolocation',
            state: 'denied',
            onchange: null,
            addEventListener() {},
            removeEventListener() {},
            dispatchEvent: () => false,
          } as PermissionStatus;
        }
        return origQuery.call(this, desc);
      };
    }
  } catch {
    /* ignore locked Geolocation / Permissions */
  }

  // Keep exported sanitizer reference checked by TypeScript when unused directly here.
  void sanitizeAcceptLanguage;
})();
