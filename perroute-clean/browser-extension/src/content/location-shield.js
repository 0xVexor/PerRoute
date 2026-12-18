// Document-start MAIN-world Zero-Leak Location Shield (Chrome + Firefox).
// Injected synchronously at document_start on protected domains (Split mode) or all domains (All mode).
(() => {
  if (globalThis.__perrouteLocationShieldActive) return;
  try {
    Object.defineProperty(globalThis, '__perrouteLocationShieldActive', {
      value: true,
      configurable: false,
      enumerable: false,
      writable: false,
    });
  } catch {
    globalThis.__perrouteLocationShieldActive = true;
  }

  const OrigDateTimeFormat = Intl.DateTimeFormat;
  const OrigDate = Date;
  const origGetTime = Date.prototype.getTime;
  const origSetTime = Date.prototype.setTime;
  const origGetUTCMilliseconds = Date.prototype.getUTCMilliseconds;
  const origGetFullYear = Date.prototype.getFullYear;
  const origGetMonth = Date.prototype.getMonth;
  const origGetDate = Date.prototype.getDate;
  const origGetHours = Date.prototype.getHours;
  const origGetMinutes = Date.prototype.getMinutes;
  const origGetSeconds = Date.prototype.getSeconds;
  const origGetMilliseconds = Date.prototype.getMilliseconds;
  const origToLocaleString = Date.prototype.toLocaleString;
  const origToLocaleDateString = Date.prototype.toLocaleDateString;
  const origToLocaleTimeString = Date.prototype.toLocaleTimeString;

  const WEEKDAY_NAMES = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  const MONTH_NAMES = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  const INTERNAL_ENTRIES = new Set(['pr_shield', 'pr_tz', 'pr_loc', 'pr_webrtc', 'pr_geo']);

  function sanitizeTimezone(raw) {
    if (typeof raw !== 'string') return 'UTC';
    const s = raw.trim();
    if (!s || s.length > 64 || s.startsWith('/') || s.endsWith('/') || s.includes('..') || !/^[A-Za-z0-9_/+-]+$/.test(s)) {
      return 'UTC';
    }
    try {
      new OrigDateTimeFormat('en-US', { timeZone: s });
      return s;
    } catch {
      return 'UTC';
    }
  }

  function sanitizeLocale(raw) {
    if (typeof raw !== 'string') return 'en-US';
    const s = raw.trim();
    return /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8}){0,3}$/.test(s) ? s : 'en-US';
  }

  function languagesFor(locale) {
    const clean = sanitizeLocale(locale);
    const base = clean.split('-')[0].toLowerCase();
    const list = base && base !== clean.toLowerCase() ? [clean, base] : [clean];
    return Object.freeze(list);
  }

  function readShieldFromCarrier() {
    let rawTz;
    let rawLoc;
    let blockWebRtc = true;
    let blockGeo = true;

    try {
      const nav = performance.getEntriesByType('navigation')[0];
      const timing = nav && nav.serverTiming;
      if (timing) {
        for (const entry of timing) {
          if (entry.name === 'pr_tz') rawTz = entry.description;
          else if (entry.name === 'pr_loc') rawLoc = entry.description;
          else if (entry.name === 'pr_webrtc') blockWebRtc = entry.description !== '0';
          else if (entry.name === 'pr_geo') blockGeo = entry.description !== '0';
        }
      }
    } catch {
      /* ignore unavailable performance timing */
    }

    if (!rawTz && globalThis.__perroutePreloadShield && typeof globalThis.__perroutePreloadShield === 'object') {
      const p = globalThis.__perroutePreloadShield;
      if (typeof p.tz === 'string') rawTz = p.tz;
      if (typeof p.loc === 'string') rawLoc = p.loc;
      if (typeof p.webrtc === 'boolean') blockWebRtc = p.webrtc;
      if (typeof p.geo === 'boolean') blockGeo = p.geo;
      try {
        delete globalThis.__perroutePreloadShield;
      } catch {
        globalThis.__perroutePreloadShield = undefined;
      }
    }

    if (!rawTz) {
      for (const rel of [globalThis.parent, globalThis.opener]) {
        if (!rel || rel === globalThis) continue;
        try {
          const parentTz = rel.Intl && rel.Intl.DateTimeFormat && rel.Intl.DateTimeFormat().resolvedOptions().timeZone;
          const parentLoc = rel.navigator && rel.navigator.language;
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

    // Fail closed to UTC / en-US so host OS timezone/locale never leaks even without headers.
    return {
      tz: sanitizeTimezone(rawTz),
      locale: sanitizeLocale(rawLoc),
      blockWebRtc,
      blockGeo,
    };
  }

  let { tz: activeTz, locale: activeLocale, blockWebRtc, blockGeo } = readShieldFromCarrier();
  let activeLanguages = languagesFor(activeLocale);

  // 1. Strip internal Server-Timing carrier entries from all Performance APIs (serverTiming lives on PerformanceResourceTiming.prototype in Chrome).
  function scrubPerformanceServerTiming(root) {
    try {
      const protos = [
        root?.PerformanceResourceTiming?.prototype,
        root?.PerformanceNavigationTiming?.prototype,
      ].filter(Boolean);
      for (const proto of protos) {
        const desc = Object.getOwnPropertyDescriptor(proto, 'serverTiming');
        if (desc && desc.get && !desc.get.__perrouteScrubbed) {
          const origGetter = desc.get;
          const wrappedGetter = function () {
            const list = origGetter.call(this);
            return Array.isArray(list) ? list.filter((e) => !INTERNAL_ENTRIES.has(e && e.name)) : list;
          };
          wrappedGetter.__perrouteScrubbed = true;
          Object.defineProperty(proto, 'serverTiming', {
            configurable: true,
            enumerable: desc.enumerable !== false,
            get: wrappedGetter,
          });
        }
      }
      if (root?.Performance?.prototype) {
        const origByName = root.Performance.prototype.getEntriesByName;
        if (typeof origByName === 'function' && !origByName.__perrouteScrubbed) {
          const wrappedByName = function (name, type) {
            return INTERNAL_ENTRIES.has(name) ? [] : origByName.call(this, name, type);
          };
          wrappedByName.__perrouteScrubbed = true;
          root.Performance.prototype.getEntriesByName = wrappedByName;
        }
      }
    } catch {
      /* ignore locked Performance descriptors */
    }
  }
  scrubPerformanceServerTiming(globalThis);

  // 2. Patch Intl constructors so resolvedOptions().timeZone & default locale always match the shield.
  function PatchedDateTimeFormat(locales, options) {
    const useLoc = locales === undefined ? activeLocale : locales;
    const useOpts = !options || options.timeZone === undefined ? { ...options, timeZone: activeTz } : options;
    return new OrigDateTimeFormat(useLoc, useOpts);
  }
  PatchedDateTimeFormat.prototype = OrigDateTimeFormat.prototype;
  PatchedDateTimeFormat.supportedLocalesOf = OrigDateTimeFormat.supportedLocalesOf.bind(OrigDateTimeFormat);
  Object.defineProperty(PatchedDateTimeFormat, 'name', { value: 'DateTimeFormat' });
  Intl.DateTimeFormat = PatchedDateTimeFormat;

  const origResolvedOptions = OrigDateTimeFormat.prototype.resolvedOptions;
  OrigDateTimeFormat.prototype.resolvedOptions = function () {
    const res = origResolvedOptions.call(this);
    if (!res.timeZone) res.timeZone = activeTz;
    return res;
  };

  for (const name of ['NumberFormat', 'RelativeTimeFormat', 'PluralRules', 'Collator', 'ListFormat', 'DisplayNames', 'Segmenter', 'DurationFormat']) {
    const Orig = Intl[name];
    if (typeof Orig !== 'function') continue;
    const Wrapped = function (locales, options) {
      return new Orig(locales == null ? activeLocale : locales, options);
    };
    Wrapped.prototype = Orig.prototype;
    if (typeof Orig.supportedLocalesOf === 'function') {
      Wrapped.supportedLocalesOf = Orig.supportedLocalesOf.bind(Orig);
    }
    Object.defineProperty(Wrapped, 'name', { value: name });
    Intl[name] = Wrapped;
  }

  for (const NumType of [Number, typeof BigInt === 'function' ? BigInt : null]) {
    if (!NumType || !NumType.prototype || typeof NumType.prototype.toLocaleString !== 'function') continue;
    const origNumToLoc = NumType.prototype.toLocaleString;
    NumType.prototype.toLocaleString = function (locales, options) {
      return origNumToLoc.call(this, locales == null ? activeLocale : locales, options);
    };
  }

  if (typeof String !== 'undefined' && String.prototype && typeof String.prototype.localeCompare === 'function') {
    const origLocaleCompare = String.prototype.localeCompare;
    String.prototype.localeCompare = function (that, locales, options) {
      return origLocaleCompare.call(this, that, locales == null ? activeLocale : locales, options);
    };
  }

  function canonicalTimezone() {
    try {
      return new OrigDateTimeFormat('en-US', { timeZone: activeTz }).resolvedOptions().timeZone || activeTz;
    } catch {
      return activeTz;
    }
  }
  let canonicalTz = canonicalTimezone();
  // Existing tabs survive server changes. Update only the exit profile, never
  // expose controls for disabling the geolocation or WebRTC guards.
  Object.defineProperty(globalThis, '__perrouteUpdateExit', {
    value(tz, locale) {
      activeTz = sanitizeTimezone(tz);
      activeLocale = sanitizeLocale(locale);
      activeLanguages = languagesFor(activeLocale);
      canonicalTz = canonicalTimezone();
    },
  });

  function patchTemporalNow(temporalObj) {
    try {
      const nowObj = temporalObj?.Now;
      if (!nowObj || typeof nowObj !== 'object') return;
      const setNowFn = (name, fn) => {
        try {
          Object.defineProperty(nowObj, name, {
            configurable: true,
            writable: true,
            value: fn,
          });
        } catch {
          try {
            nowObj[name] = fn;
          } catch {
            /* ignore */
          }
        }
      };
      if (typeof nowObj.timeZoneId === 'function') {
        setNowFn('timeZoneId', () => canonicalTz);
      }
      for (const m of ['zonedDateTimeISO', 'plainDateTimeISO', 'plainDateISO', 'plainTimeISO']) {
        const orig = nowObj[m];
        if (typeof orig === 'function') {
          setNowFn(m, function (tzLike) {
            return orig.call(this, tzLike === undefined ? canonicalTz : tzLike);
          });
        }
      }
      for (const m of ['zonedDateTime', 'plainDateTime', 'plainDate', 'plainTime']) {
        const orig = nowObj[m];
        if (typeof orig === 'function') {
          setNowFn(m, function (calendar, tzLike) {
            return orig.call(this, calendar, tzLike === undefined ? canonicalTz : tzLike);
          });
        }
      }
    } catch {
      /* ignore locked Temporal.Now */
    }
  }
  patchTemporalNow(globalThis.Temporal);

  // 3. Patch Date & Date.prototype with DST-accurate IANA timezone math.
  function localDateParts(utcMs, timeZone) {
    const fmt = new OrigDateTimeFormat('en-US', {
      timeZone,
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: 'numeric',
      minute: 'numeric',
      second: 'numeric',
      hourCycle: 'h23',
    });
    const map = {};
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
    const wallUtc = OrigDate.UTC(year, month0, day, hour, minute, second);
    const weekday = new OrigDate(wallUtc).getUTCDay();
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

  function timezoneOffsetMinutes(utcMs, timeZone) {
    if (!Number.isFinite(utcMs)) return Number.NaN;
    const p = localDateParts(utcMs, timeZone);
    const wallUtc = OrigDate.UTC(p.year, p.month0, p.day, p.hour, p.minute, p.second);
    const utcFloorSec = utcMs - (((utcMs % 1000) + 1000) % 1000);
    const diffMin = Math.round((wallUtc - utcFloorSec) / 60_000);
    return diffMin === 0 ? 0 : -diffMin;
  }

  function wallTimeToUtcMs(year, month0, day, hour, minute, second, millisecond, timeZone) {
    const wallUtc = OrigDate.UTC(year, month0, day, hour, minute, second, millisecond);
    if (!Number.isFinite(wallUtc)) return Number.NaN;
    const firstOffset = timezoneOffsetMinutes(wallUtc, timeZone);
    const guess = wallUtc + firstOffset * 60_000;
    const secondOffset = timezoneOffsetMinutes(guess, timeZone);
    return wallUtc + secondOffset * 60_000;
  }

  function formatGmtOffset(offsetMinutes) {
    const eastMinutes = -offsetMinutes;
    const sign = eastMinutes >= 0 ? '+' : '-';
    const abs = Math.abs(Math.round(offsetMinutes));
    const hh = String(Math.floor(abs / 60)).padStart(2, '0');
    const mm = String(abs % 60).padStart(2, '0');
    return `GMT${sign}${hh}${mm}`;
  }

  function longTimeZoneName(utcMs, timeZone) {
    try {
      const parts = new OrigDateTimeFormat('en-US', { timeZone, timeZoneName: 'long' }).formatToParts(utcMs);
      const found = parts.find((p) => p.type === 'timeZoneName');
      return found ? found.value : timeZone;
    } catch {
      return timeZone;
    }
  }

  function formatV8DateParts(utcMs, timeZone) {
    const p = localDateParts(utcMs, timeZone);
    const offset = timezoneOffsetMinutes(utcMs, timeZone);
    const dd = String(p.day).padStart(2, '0');
    const yyyy = p.year < 0 ? `-${String(Math.abs(p.year)).padStart(4, '0')}` : String(p.year).padStart(4, '0');
    const hh = String(p.hour).padStart(2, '0');
    const mm = String(p.minute).padStart(2, '0');
    const ss = String(p.second).padStart(2, '0');
    return {
      datePart: `${p.weekdayName} ${p.monthName} ${dd} ${yyyy}`,
      timePart: `${hh}:${mm}:${ss} ${formatGmtOffset(offset)} (${longTimeZoneName(utcMs, timeZone)})`,
    };
  }

  function partsOf(d) {
    return localDateParts(origGetTime.call(d), activeTz);
  }

  Date.prototype.getTimezoneOffset = function () {
    return timezoneOffsetMinutes(origGetTime.call(this), activeTz);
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

  function applyWall(d, year, month0, day, hour, minute, second, millisecond) {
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
    );
    return origSetTime.call(d, utc);
  }

  Date.prototype.setMilliseconds = function (ms) {
    return applyWall(this, undefined, undefined, undefined, undefined, undefined, undefined, ms);
  };
  Date.prototype.setSeconds = function (s, ms) {
    return applyWall(this, undefined, undefined, undefined, undefined, undefined, s, arguments.length >= 2 ? ms : undefined);
  };
  Date.prototype.setMinutes = function (m, s, ms) {
    return applyWall(this, undefined, undefined, undefined, undefined, m, arguments.length >= 2 ? s : undefined, arguments.length >= 3 ? ms : undefined);
  };
  Date.prototype.setHours = function (h, m, s, ms) {
    return applyWall(this, undefined, undefined, undefined, h, arguments.length >= 2 ? m : undefined, arguments.length >= 3 ? s : undefined, arguments.length >= 4 ? ms : undefined);
  };
  Date.prototype.setDate = function (day) {
    return applyWall(this, undefined, undefined, day);
  };
  Date.prototype.setMonth = function (month0, day) {
    return applyWall(this, undefined, month0, arguments.length >= 2 ? day : undefined);
  };
  Date.prototype.setFullYear = function (year, month0, day) {
    return applyWall(this, year, arguments.length >= 2 ? month0 : undefined, arguments.length >= 3 ? day : undefined);
  };

  Date.prototype.toDateString = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? 'Invalid Date' : formatV8DateParts(t, activeTz).datePart;
  };
  Date.prototype.toTimeString = function () {
    const t = origGetTime.call(this);
    return Number.isNaN(t) ? 'Invalid Date' : formatV8DateParts(t, activeTz).timePart;
  };
  Date.prototype.toString = function () {
    const t = origGetTime.call(this);
    if (Number.isNaN(t)) return 'Invalid Date';
    const { datePart, timePart } = formatV8DateParts(t, activeTz);
    return `${datePart} ${timePart}`;
  };

  const withLocaleTz = (locales, options) => [
    locales === undefined ? activeLocale : locales,
    !options || options.timeZone === undefined ? { ...options, timeZone: activeTz } : options,
  ];
  Date.prototype.toLocaleString = function (locales, options) {
    const [l, o] = withLocaleTz(locales, options);
    return origToLocaleString.call(this, l, o);
  };
  Date.prototype.toLocaleDateString = function (locales, options) {
    const [l, o] = withLocaleTz(locales, options);
    return origToLocaleDateString.call(this, l, o);
  };
  Date.prototype.toLocaleTimeString = function (locales, options) {
    const [l, o] = withLocaleTz(locales, options);
    return origToLocaleTimeString.call(this, l, o);
  };

  function parseDateInActiveTz(raw) {
    if (typeof raw !== 'string') return OrigDate.parse(raw);
    const trimmed = raw.trim();
    if (!trimmed) return Number.NaN;
    if (
      /(?:Z|[+-]\d{2}:?\d{2}|GMT|UTC|\b(?:EST|EDT|CST|CDT|MST|MDT|PST|PDT))\s*$/i.test(trimmed)
      || /^\d{4}(?:-\d{2}(?:-\d{2})?)?$/.test(trimmed)
    ) {
      return OrigDate.parse(raw);
    }
    const ms = OrigDate.parse(raw);
    if (!Number.isFinite(ms)) return ms;
    const d = new OrigDate(ms);
    return wallTimeToUtcMs(
      origGetFullYear.call(d),
      origGetMonth.call(d),
      origGetDate.call(d),
      origGetHours.call(d),
      origGetMinutes.call(d),
      origGetSeconds.call(d),
      origGetMilliseconds.call(d),
      activeTz,
    );
  }

  const PatchedDate = function (...args) {
    if (!(this instanceof PatchedDate)) {
      return new OrigDate().toString();
    }
    if (args.length === 0) {
      return new OrigDate();
    }
    if (args.length === 1) {
      return typeof args[0] === 'string'
        ? new OrigDate(parseDateInActiveTz(args[0]))
        : new OrigDate(args[0]);
    }
    const yRaw = Number(args[0]);
    const y = yRaw >= 0 && yRaw <= 99 ? 1900 + Math.trunc(yRaw) : yRaw;
    const utc = wallTimeToUtcMs(
      y,
      Number(args[1] ?? 0),
      args.length >= 3 ? Number(args[2]) : 1,
      args.length >= 4 ? Number(args[3]) : 0,
      args.length >= 5 ? Number(args[4]) : 0,
      args.length >= 6 ? Number(args[5]) : 0,
      args.length >= 7 ? Number(args[6]) : 0,
      activeTz,
    );
    return new OrigDate(utc);
  };
  PatchedDate.prototype = OrigDate.prototype;
  PatchedDate.now = OrigDate.now.bind(OrigDate);
  PatchedDate.parse = (v) => parseDateInActiveTz(v);
  PatchedDate.UTC = OrigDate.UTC.bind(OrigDate);
  Object.setPrototypeOf(PatchedDate, OrigDate);
  globalThis.Date = PatchedDate;

  // 4. Match Navigator.language / Navigator.languages to Accept-Language.
  try {
    const navProto = typeof Navigator !== 'undefined' ? Navigator.prototype : Object.getPrototypeOf(globalThis.navigator || {});
    if (navProto) {
      Object.defineProperty(navProto, 'language', {
        configurable: true,
        enumerable: true,
        get: () => activeLocale,
      });
      Object.defineProperty(navProto, 'languages', {
        configurable: true,
        enumerable: true,
        get: () => activeLanguages,
      });
    }
  } catch {
    /* ignore locked Navigator getters */
  }

  // 5. Block Web Geolocation API & Permissions query so Wi-Fi/GPS lookups cannot leak location.
  if (blockGeo) {
    try {
      const deniedError = () => ({
        code: 1,
        message: 'User denied Geolocation',
        PERMISSION_DENIED: 1,
        POSITION_UNAVAILABLE: 2,
        TIMEOUT: 3,
      });
      if (typeof Geolocation !== 'undefined') {
        Geolocation.prototype.getCurrentPosition = function (_ok, err) {
          if (typeof err === 'function') queueMicrotask(() => err(deniedError()));
        };
        Geolocation.prototype.watchPosition = function (_ok, err) {
          if (typeof err === 'function') queueMicrotask(() => err(deniedError()));
          return 0;
        };
        Geolocation.prototype.clearWatch = function () {};
      }
      if (typeof Permissions !== 'undefined' && Permissions.prototype && typeof Permissions.prototype.query === 'function') {
        const origQuery = Permissions.prototype.query;
        Permissions.prototype.query = async function (desc) {
          if (desc && desc.name === 'geolocation') {
            return {
              name: 'geolocation',
              state: 'denied',
              onchange: null,
              addEventListener() {},
              removeEventListener() {},
              dispatchEvent: () => false,
            };
          }
          return origQuery.call(this, desc);
        };
      }
    } catch {
      /* ignore locked Geolocation/Permissions */
    }
  }

  // 6. JS-level WebRTC ICE candidate & SDP scrubber (defense-in-depth alongside browser.privacy).
  const patchRtcConstructor = (OrigRtc) => {
    if (typeof OrigRtc !== 'function') return OrigRtc;
    const sanitizeSdp = (sdp) => {
      if (typeof sdp !== 'string') return sdp;
      return sdp
        .split(/\r?\n/)
        .filter((line) => !(/^a=candidate:/i.test(line) && /\btyp\s+(host|srflx|prflx)\b/i.test(line)))
        .map((line) => (/^a=candidate:/i.test(line) ? line.replace(/(\braddr\s+)\S+/gi, '$10.0.0.0') : line))
        .join('\r\n');
    };
    const isLeakingCandidate = (candidateObj) => {
      const str = candidateObj && candidateObj.candidate;
      if (!str) return false;
      return /\btyp\s+(host|srflx|prflx)\b/i.test(str) && !/\btyp\s+relay\b/i.test(str);
    };

    try {
      for (const prop of ['localDescription', 'currentLocalDescription', 'pendingLocalDescription']) {
        const desc = Object.getOwnPropertyDescriptor(OrigRtc.prototype, prop);
        if (desc && desc.get && !desc.get.__perroutePatched) {
          const origGet = desc.get;
          const wrappedGet = function () {
            const val = origGet.call(this);
            if (val && typeof val.sdp === 'string') {
              return { type: val.type, sdp: sanitizeSdp(val.sdp) };
            }
            return val;
          };
          wrappedGet.__perroutePatched = true;
          Object.defineProperty(OrigRtc.prototype, prop, {
            configurable: true,
            enumerable: desc.enumerable !== false,
            get: wrappedGet,
          });
        }
      }
      for (const methodName of ['createOffer', 'createAnswer']) {
        const origFn = OrigRtc.prototype[methodName];
        if (typeof origFn === 'function' && !origFn.__perroutePatched) {
          const wrappedFn = function (...fnArgs) {
            return Promise.resolve(origFn.apply(this, fnArgs)).then((desc) => (
              desc && typeof desc.sdp === 'string'
                ? { type: desc.type, sdp: sanitizeSdp(desc.sdp) }
                : desc
            ));
          };
          wrappedFn.__perroutePatched = true;
          OrigRtc.prototype[methodName] = wrappedFn;
        }
      }
      if (typeof OrigRtc.prototype.setConfiguration === 'function' && !OrigRtc.prototype.setConfiguration.__perroutePatched) {
        const origSetCfg = OrigRtc.prototype.setConfiguration;
        const wrappedCfg = function (cfg) {
          const safe = cfg && typeof cfg === 'object' ? { ...cfg, iceTransportPolicy: 'relay' } : { iceTransportPolicy: 'relay' };
          return origSetCfg.call(this, safe);
        };
        wrappedCfg.__perroutePatched = true;
        OrigRtc.prototype.setConfiguration = wrappedCfg;
      }
      if (typeof OrigRtc.prototype.getStats === 'function' && !OrigRtc.prototype.getStats.__perroutePatched) {
        const origGetStats = OrigRtc.prototype.getStats;
        const wrappedStats = function (...statsArgs) {
          return Promise.resolve(origGetStats.apply(this, statsArgs)).then((report) => {
            if (!report || typeof report.forEach !== 'function') return report;
            const filtered = new Map();
            report.forEach((stat, key) => {
              if (
                stat
                && (stat.type === 'local-candidate' || stat.type === 'remote-candidate')
                && stat.candidateType
                && stat.candidateType !== 'relay'
              ) {
                return;
              }
              filtered.set(key, stat);
            });
            return filtered;
          });
        };
        wrappedStats.__perroutePatched = true;
        OrigRtc.prototype.getStats = wrappedStats;
      }
    } catch {
      /* ignore locked SDP descriptors */
    }

    const attachIceGuard = (pc) => {
      if (!pc || typeof pc.addEventListener !== 'function') return pc;
      const origAddEventListener = pc.addEventListener.bind(pc);
      pc.addEventListener = function (type, listener, options) {
        if (type === 'icecandidate' && typeof listener === 'function') {
          const wrapped = function (ev) {
            if (ev && ev.candidate && isLeakingCandidate(ev.candidate)) return;
            return listener.call(this, ev);
          };
          return origAddEventListener(type, wrapped, options);
        }
        return origAddEventListener(type, listener, options);
      };

      try {
        let userOnIce = null;
        origAddEventListener('icecandidate', (ev) => {
          if (ev && ev.candidate && isLeakingCandidate(ev.candidate)) return;
          if (typeof userOnIce === 'function') userOnIce.call(pc, ev);
        });
        Object.defineProperty(pc, 'onicecandidate', {
          configurable: true,
          get: () => userOnIce,
          set: (fn) => {
            userOnIce = typeof fn === 'function' ? fn : null;
          },
        });
      } catch {
        /* ignore if onicecandidate cannot be redefined */
      }
      return pc;
    };

    return new Proxy(OrigRtc, {
      construct(Target, args, newTarget) {
        const config = args[0];
        const safeCfg = config && typeof config === 'object' ? { ...config, iceTransportPolicy: 'relay' } : { iceTransportPolicy: 'relay' };
        const nextArgs = [safeCfg, ...args.slice(1)];
        const pc = Reflect.construct(Target, nextArgs, newTarget);
        return attachIceGuard(pc);
      },
    });
  };

  if (blockWebRtc) {
    for (const rtcKey of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'mozRTCPeerConnection']) {
      if (typeof globalThis[rtcKey] === 'function') {
        globalThis[rtcKey] = patchRtcConstructor(globalThis[rtcKey]);
      }
    }
  }

  // Synchronously shield freshly created same-origin / about:blank iframes before child script executes.
  try {
    const shieldSubWindow = (win) => {
      if (!win || win === globalThis) return win;
      try {
        if (win.__perrouteLocationShieldActive) return win;
        Object.defineProperty(win, '__perrouteLocationShieldActive', { value: true, configurable: false });
      } catch {
        return win;
      }
      try {
        if (win.Intl?.DateTimeFormat) {
          const SubODTF = win.Intl.DateTimeFormat;
          const SubPDTF = function (locales, options) {
            const useLoc = locales === undefined ? activeLocale : locales;
            const useOpts = !options || options.timeZone === undefined ? { ...options, timeZone: activeTz } : options;
            return new SubODTF(useLoc, useOpts);
          };
          SubPDTF.prototype = SubODTF.prototype;
          SubPDTF.supportedLocalesOf = SubODTF.supportedLocalesOf.bind(SubODTF);
          if (SubODTF.prototype?.resolvedOptions) {
            const subOrigResolved = SubODTF.prototype.resolvedOptions;
            SubODTF.prototype.resolvedOptions = function () {
              const r = subOrigResolved.call(this);
              if (!r.timeZone) r.timeZone = canonicalTz;
              return r;
            };
          }
          win.Intl.DateTimeFormat = SubPDTF;
        }
        patchTemporalNow(win.Temporal);
        if (win.Date?.prototype) {
          win.Date.prototype.getTimezoneOffset = Date.prototype.getTimezoneOffset;
          win.Date.prototype.toString = Date.prototype.toString;
          win.Date.prototype.toDateString = Date.prototype.toDateString;
          win.Date.prototype.toTimeString = Date.prototype.toTimeString;
          win.Date.prototype.toLocaleString = Date.prototype.toLocaleString;
          win.Date.prototype.toLocaleDateString = Date.prototype.toLocaleDateString;
          win.Date.prototype.toLocaleTimeString = Date.prototype.toLocaleTimeString;
        }
        if (win.String?.prototype && String.prototype.localeCompare) {
          win.String.prototype.localeCompare = String.prototype.localeCompare;
        }
        if (win.Number?.prototype && Number.prototype.toLocaleString) {
          win.Number.prototype.toLocaleString = Number.prototype.toLocaleString;
        }
        if (win.Navigator?.prototype) {
          Object.defineProperty(win.Navigator.prototype, 'language', { configurable: true, get: () => activeLocale });
          Object.defineProperty(win.Navigator.prototype, 'languages', { configurable: true, get: () => activeLanguages });
        }
        if (blockGeo && win.Geolocation?.prototype) {
          win.Geolocation.prototype.getCurrentPosition = Geolocation.prototype.getCurrentPosition;
          win.Geolocation.prototype.watchPosition = Geolocation.prototype.watchPosition;
        }
        if (win.Permissions?.prototype && blockGeo && Permissions.prototype.query) {
          win.Permissions.prototype.query = Permissions.prototype.query;
        }
        scrubPerformanceServerTiming(win);
        if (blockWebRtc) {
          for (const k of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'mozRTCPeerConnection']) {
            if (typeof win[k] === 'function') win[k] = patchRtcConstructor(win[k]);
          }
        }
      } catch {
        /* cross-origin iframe */
      }
      return win;
    };

    if (typeof HTMLIFrameElement !== 'undefined' && HTMLIFrameElement.prototype) {
      const cwDesc = Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype, 'contentWindow');
      const origCwGetter = cwDesc?.get;
      if (origCwGetter) {
        Object.defineProperty(HTMLIFrameElement.prototype, 'contentWindow', {
          configurable: true,
          enumerable: cwDesc.enumerable !== false,
          get() {
            return shieldSubWindow(origCwGetter.call(this));
          },
        });
      }
      const cdDesc = Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype, 'contentDocument');
      if (cdDesc?.get) {
        Object.defineProperty(HTMLIFrameElement.prototype, 'contentDocument', {
          configurable: true,
          enumerable: cdDesc.enumerable !== false,
          get() {
            const doc = cdDesc.get.call(this);
            try {
              if (doc?.defaultView) shieldSubWindow(doc.defaultView);
            } catch {
              /* cross-origin */
            }
            return doc;
          },
        });
      }

      const shieldIframesInNode = (node) => {
        if (!node || typeof node !== 'object' || !origCwGetter) return;
        try {
          if (node.tagName === 'IFRAME') {
            shieldSubWindow(origCwGetter.call(node));
            return;
          }
          if (typeof node.querySelectorAll === 'function') {
            const frames = node.querySelectorAll('iframe');
            for (let i = 0; i < frames.length; i += 1) {
              shieldSubWindow(origCwGetter.call(frames[i]));
            }
          }
        } catch {
          /* ignore detached/cross-origin frame */
        }
      };

      if (typeof Node !== 'undefined' && Node.prototype) {
        for (const method of ['appendChild', 'insertBefore', 'replaceChild']) {
          const orig = Node.prototype[method];
          if (typeof orig !== 'function') continue;
          Node.prototype[method] = function (...args) {
            const res = orig.apply(this, args);
            try {
              shieldIframesInNode(args[0]);
            } catch {
              /* ignore */
            }
            return res;
          };
        }
      }

      if (typeof Element !== 'undefined' && Element.prototype) {
        for (const method of ['append', 'prepend', 'after', 'before']) {
          const orig = Element.prototype[method];
          if (typeof orig !== 'function') continue;
          Element.prototype[method] = function (...args) {
            const res = orig.apply(this, args);
            try {
              for (let i = 0; i < args.length; i += 1) {
                if (args[i] && typeof args[i] === 'object') shieldIframesInNode(args[i]);
              }
            } catch {
              /* ignore */
            }
            return res;
          };
        }
        const ihDesc = Object.getOwnPropertyDescriptor(Element.prototype, 'innerHTML');
        if (ihDesc?.set && ihDesc?.get) {
          Object.defineProperty(Element.prototype, 'innerHTML', {
            configurable: true,
            enumerable: ihDesc.enumerable !== false,
            get: ihDesc.get,
            set(val) {
              ihDesc.set.call(this, val);
              try {
                shieldIframesInNode(this);
              } catch {
                /* ignore */
              }
            },
          });
        }
      }
    }

    if (typeof globalThis.open === 'function') {
      const origOpen = globalThis.open;
      globalThis.open = function (...args) {
        const popup = origOpen.apply(this, args);
        try {
          if (popup) shieldSubWindow(popup);
        } catch {
          /* cross-origin */
        }
        return popup;
      };
    }
  } catch {
    /* ignore locked iframe descriptors */
  }

  // 7. Best-effort Worker & SharedWorker TZ/Locale carrier for blob: and data: scripts (classic + module; never touches https: so strict worker-src CSP like GitHub stays clean).
  try {
    const OrigWorker = globalThis.Worker;
    const OrigSharedWorker = globalThis.SharedWorker;
    if ((typeof OrigWorker === 'function' || typeof OrigSharedWorker === 'function') && typeof Blob === 'function' && typeof XMLHttpRequest === 'function' && URL && typeof URL.createObjectURL === 'function') {
      const workerPreludeFor = (resolvedBaseUrl) => {
        const importFix = resolvedBaseUrl && !resolvedBaseUrl.startsWith('blob:') && !resolvedBaseUrl.startsWith('data:')
          ? `if (typeof importScripts === 'function') { const __origIS = importScripts; const __base = ${JSON.stringify(resolvedBaseUrl)}; globalThis.importScripts = function (...urls) { return __origIS.apply(this, urls.map((u) => { try { return new URL(String(u), __base).href; } catch { return u; } })); }; }\n`
          : '';
        return `(() => {
        const T = ${JSON.stringify(activeTz)}, C = ${JSON.stringify(canonicalTz)}, L = ${JSON.stringify(activeLocale)}, G = ${JSON.stringify(activeLanguages)};
        ${importFix}const ODTF = Intl.DateTimeFormat;
        function PDTF(l, o) { return new ODTF(l === undefined ? L : l, !o || o.timeZone === undefined ? { ...o, timeZone: T } : o); }
        PDTF.prototype = ODTF.prototype; PDTF.supportedLocalesOf = ODTF.supportedLocalesOf.bind(ODTF);
        Intl.DateTimeFormat = PDTF;
        const oro = ODTF.prototype.resolvedOptions;
        ODTF.prototype.resolvedOptions = function () { const r = oro.call(this); if (!r.timeZone) r.timeZone = C; return r; };
        for (const n of ['NumberFormat','RelativeTimeFormat','PluralRules','Collator','ListFormat','DisplayNames','Segmenter','DurationFormat']) {
          const O = Intl[n];
          if (typeof O === 'function') {
            const W = function (l, o) { return new O(l == null ? L : l, o); };
            W.prototype = O.prototype;
            if (O.supportedLocalesOf) W.supportedLocalesOf = O.supportedLocalesOf.bind(O);
            Intl[n] = W;
          }
        }
        if (String.prototype.localeCompare) {
          const olc = String.prototype.localeCompare;
          String.prototype.localeCompare = function (t, l, o) { return olc.call(this, t, l == null ? L : l, o); };
        }
        if (typeof Temporal !== 'undefined' && Temporal && Temporal.Now) {
          const nw = Temporal.Now;
          const setN = (k, v) => { try { Object.defineProperty(nw, k, { configurable: true, writable: true, value: v }); } catch { try { nw[k] = v; } catch {} } };
          if (typeof nw.timeZoneId === 'function') setN('timeZoneId', () => C);
          for (const m of ['zonedDateTimeISO','plainDateTimeISO','plainDateISO','plainTimeISO']) { const fn = nw[m]; if (typeof fn === 'function') setN(m, function (z) { return fn.call(this, z === undefined ? C : z); }); }
          for (const m of ['zonedDateTime','plainDateTime','plainDate','plainTime']) { const fn = nw[m]; if (typeof fn === 'function') setN(m, function (c, z) { return fn.call(this, c, z === undefined ? C : z); }); }
        }
        const ogt = Date.prototype.getTime;
        Date.prototype.getTimezoneOffset = function () {
          const t = ogt.call(this); if (!Number.isFinite(t)) return NaN;
          const m = {}; for (const p of new ODTF('en-US', { timeZone: T, year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric', hourCycle: 'h23' }).formatToParts(t)) { if (p.type !== 'literal') m[p.type] = Number(p.value); }
          const w = Date.UTC(m.year || 1970, (m.month || 1) - 1, m.day || 1, (m.hour || 0) % 24, m.minute || 0, m.second || 0);
          const d = Math.round((w - (t - (((t % 1000) + 1000) % 1000))) / 60000);
          return d === 0 ? 0 : -d;
        };
        try {
          if (typeof WorkerNavigator !== 'undefined') {
            Object.defineProperty(WorkerNavigator.prototype, 'language', { configurable: true, get: () => L });
            Object.defineProperty(WorkerNavigator.prototype, 'languages', { configurable: true, get: () => G });
          }
        } catch {}
      })();\n`;
      };

      const readInlineWorkerSource = (rawStr) => {
        try {
          const xhr = new XMLHttpRequest();
          xhr.open('GET', rawStr, false);
          xhr.send();
          if (xhr.status === 200 || xhr.status === 0) return xhr.responseText;
        } catch {
          /* fall through to data: parser */
        }
        if (rawStr.startsWith('data:')) {
          const commaIdx = rawStr.indexOf(',');
          if (commaIdx !== -1) {
            const meta = rawStr.slice(5, commaIdx).toLowerCase();
            const payload = rawStr.slice(commaIdx + 1);
            if (meta.includes(';base64')) {
              return atob(payload);
            }
            return decodeURIComponent(payload);
          }
        }
        return null;
      };

      const constructShieldedWorker = (OrigCtor, scriptUrl, options) => {
        if (scriptUrl != null) {
          try {
            const rawStr = String(scriptUrl);
            const isBlob = rawStr.startsWith('blob:');
            const isData = rawStr.startsWith('data:');
            if (isBlob || isData) {
              const sourceText = readInlineWorkerSource(rawStr);
              if (typeof sourceText === 'string') {
                const prelude = workerPreludeFor(rawStr);
                const isModule = Boolean(options && options.type === 'module');
                if (isBlob) {
                  if (isModule) {
                    const preludeUrl = URL.createObjectURL(new Blob([prelude], { type: 'application/javascript' }));
                    const wrappedUrl = URL.createObjectURL(new Blob([`import ${JSON.stringify(preludeUrl)};\n`, sourceText], { type: 'application/javascript' }));
                    const w = new OrigCtor(wrappedUrl, options);
                    setTimeout(() => {
                      URL.revokeObjectURL(wrappedUrl);
                      URL.revokeObjectURL(preludeUrl);
                    }, 5000);
                    return w;
                  }
                  const wrappedUrl = URL.createObjectURL(new Blob([prelude, sourceText], { type: 'application/javascript' }));
                  const w = new OrigCtor(wrappedUrl, options);
                  setTimeout(() => URL.revokeObjectURL(wrappedUrl), 5000);
                  return w;
                }
                if (isData) {
                  const dataUrlFor = (code) => `data:application/javascript;charset=utf-8,${encodeURIComponent(code)}`;
                  if (isModule) {
                    const preludeUrl = dataUrlFor(prelude);
                    return new OrigCtor(dataUrlFor(`import ${JSON.stringify(preludeUrl)};\n${sourceText}`), options);
                  }
                  return new OrigCtor(dataUrlFor(`${prelude}${sourceText}`), options);
                }
              }
            }
          } catch {
            /* fall back to original worker URL */
          }
        }
        return new OrigCtor(scriptUrl, options);
      };

      if (typeof OrigWorker === 'function') {
        const PatchedWorker = function (scriptUrl, options) {
          return constructShieldedWorker(OrigWorker, scriptUrl, options);
        };
        PatchedWorker.prototype = OrigWorker.prototype;
        Object.defineProperty(PatchedWorker, 'name', { value: 'Worker' });
        globalThis.Worker = PatchedWorker;
      }
      if (typeof OrigSharedWorker === 'function') {
        const PatchedSharedWorker = function (scriptUrl, options) {
          return constructShieldedWorker(OrigSharedWorker, scriptUrl, options);
        };
        PatchedSharedWorker.prototype = OrigSharedWorker.prototype;
        Object.defineProperty(PatchedSharedWorker, 'name', { value: 'SharedWorker' });
        globalThis.SharedWorker = PatchedSharedWorker;
      }
    }
  } catch {
    /* ignore */
  }
})();
