package app.perroute.workspace;

import app.perroute.service.GeoLocationMapper;
import app.perroute.util.Json;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;

/**
 * Generates an isolated, zero-network MV3 shield extension inside a Workspace profile directory
 * so Chromium workspaces match the exit server's timezone/locale and block Geolocation APIs.
 */
public final class WorkspaceShieldExtension {
    private WorkspaceShieldExtension() {}

    public static Path prepare(Path profileDirectory, GeoLocationMapper.Profile geo) throws IOException {
        GeoLocationMapper.Profile safe = geo == null ? GeoLocationMapper.DEFAULT : geo;
        String tz = GeoLocationMapper.safeTimezone(safe.timezone());
        String locale = safe.locale() == null || safe.locale().isBlank() ? "en-US" : safe.locale();
        String acceptLanguage = safe.acceptLanguage() == null || safe.acceptLanguage().isBlank()
                ? locale + ",en;q=0.9" : safe.acceptLanguage();

        Path dir = profileDirectory.resolve("perroute-shield");
        Files.createDirectories(dir);

        Map<String, Object> manifest = Map.of(
                "manifest_version", 3,
                "name", "PerRoute Workspace Location Shield",
                "version", "1.0.0",
                "permissions", List.of("declarativeNetRequest"),
                "host_permissions", List.of("<all_urls>"),
                "declarative_net_request", Map.of(
                        "rule_resources", List.of(Map.of(
                                "id", "headers",
                                "enabled", true,
                                "path", "headers.json"))),
                "content_scripts", List.of(Map.of(
                        "matches", List.of("http://*/*", "https://*/*"),
                        "js", List.of("shield.js"),
                        "run_at", "document_start",
                        "all_frames", true,
                        "match_origin_as_fallback", true,
                        "world", "MAIN"))
        );

        List<Object> rules = List.of(Map.of(
                "id", 1,
                "priority", 1,
                "action", Map.of(
                        "type", "modifyHeaders",
                        "requestHeaders", List.of(Map.of(
                                "header", "Accept-Language",
                                "operation", "set",
                                "value", acceptLanguage))),
                "condition", Map.of(
                        "urlFilter", "*",
                        "excludedRequestDomains", List.of("localhost", "127.0.0.1"))
        ));

        Files.writeString(dir.resolve("manifest.json"), Json.stringify(manifest), StandardCharsets.UTF_8);
        Files.writeString(dir.resolve("headers.json"), Json.stringify(rules), StandardCharsets.UTF_8);
        Files.writeString(dir.resolve("shield.js"), scriptFor(tz, locale), StandardCharsets.UTF_8);
        return dir;
    }

    private static String scriptFor(String tz, String locale) {
        String header = "(() => {\n  const TZ = " + Json.stringify(tz) + ";\n  const LOC = " + Json.stringify(locale) + ";\n";
        return header + """
                  const BASE = LOC.split('-')[0].toLowerCase();
                  const LANGS = Object.freeze(BASE && BASE !== LOC.toLowerCase() ? [LOC, BASE] : [LOC]);
                  const OrigDTF = Intl.DateTimeFormat;
                  const OrigDate = Date;
                  const origGetTime = Date.prototype.getTime;
                  const origSetTime = Date.prototype.setTime;
                  const origGetMs = Date.prototype.getUTCMilliseconds;
                  const origTLS = Date.prototype.toLocaleString;
                  const origTLDS = Date.prototype.toLocaleDateString;
                  const origTLTS = Date.prototype.toLocaleTimeString;
                  const DAYS = ['Sun','Mon','Tue','Wed','Thu','Fri','Sat'];
                  const MONTHS = ['Jan','Feb','Mar','Apr','May','Jun','Jul','Aug','Sep','Oct','Nov','Dec'];
                  function parts(ms) {
                    const f = new OrigDTF('en-US', { timeZone: TZ, year:'numeric', month:'numeric', day:'numeric', hour:'numeric', minute:'numeric', second:'numeric', hourCycle:'h23' });
                    const m = {};
                    for (const p of f.formatToParts(ms)) if (p.type !== 'literal') m[p.type] = Number(p.value);
                    const y = m.year ?? 1970, mo = (m.month ?? 1) - 1, d = m.day ?? 1, h = (m.hour ?? 0) % 24, mi = m.minute ?? 0, s = m.second ?? 0;
                    const wd = new OrigDate(OrigDate.UTC(y, mo, d, h, mi, s)).getUTCDay();
                    return { y, mo, d, wd, h, mi, s, ms: ((ms % 1000) + 1000) % 1000 };
                  }
                  function offset(ms) {
                    if (!Number.isFinite(ms)) return Number.NaN;
                    const p = parts(ms);
                    const wall = OrigDate.UTC(p.y, p.mo, p.d, p.h, p.mi, p.s);
                    const sec = ms - (((ms % 1000) + 1000) % 1000);
                    const diff = Math.round((wall - sec) / 60000);
                    return diff === 0 ? 0 : -diff;
                  }
                  function wallToUtc(y, mo, d, h, mi, s, ms) {
                    const w = OrigDate.UTC(y, mo, d, h, mi, s, ms);
                    const o1 = offset(w);
                    const o2 = offset(w + o1 * 60000);
                    return w + o2 * 60000;
                  }
                  function PatchedDTF(locales, options) {
                    const l = locales === undefined ? LOC : locales;
                    const o = options && options.timeZone !== undefined ? options : { ...options, timeZone: TZ };
                    return new OrigDTF(l, o);
                  }
                  PatchedDTF.prototype = OrigDTF.prototype;
                  PatchedDTF.supportedLocalesOf = OrigDTF.supportedLocalesOf.bind(OrigDTF);
                  Intl.DateTimeFormat = PatchedDTF;
                  const origRO = OrigDTF.prototype.resolvedOptions;
                  OrigDTF.prototype.resolvedOptions = function() {
                    const r = origRO.call(this);
                    if (!r.timeZone) r.timeZone = TZ;
                    return r;
                  };
                  for (const name of ['NumberFormat', 'RelativeTimeFormat', 'PluralRules', 'Collator', 'ListFormat', 'DisplayNames']) {
                    const Orig = Intl[name];
                    if (typeof Orig !== 'function') continue;
                    const Wrapped = function(locales, options) { return new Orig(locales === undefined ? LOC : locales, options); };
                    Wrapped.prototype = Orig.prototype;
                    if (typeof Orig.supportedLocalesOf === 'function') Wrapped.supportedLocalesOf = Orig.supportedLocalesOf.bind(Orig);
                    Intl[name] = Wrapped;
                  }
                  Date.prototype.getTimezoneOffset = function() { return offset(origGetTime.call(this)); };
                  Date.prototype.getFullYear = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).y; };
                  Date.prototype.getYear = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).y - 1900; };
                  Date.prototype.getMonth = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).mo; };
                  Date.prototype.getDate = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).d; };
                  Date.prototype.getDay = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).wd; };
                  Date.prototype.getHours = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).h; };
                  Date.prototype.getMinutes = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).mi; };
                  Date.prototype.getSeconds = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? NaN : parts(t).s; };
                  function applyWall(d, y, mo, day, h, mi, s, ms) {
                    const c = parts(origGetTime.call(d));
                    return origSetTime.call(d, wallToUtc(y ?? c.y, mo ?? c.mo, day ?? c.d, h ?? c.h, mi ?? c.mi, s ?? c.s, ms ?? origGetMs.call(d)));
                  }
                  Date.prototype.setMilliseconds = function(ms) { return applyWall(this, undefined, undefined, undefined, undefined, undefined, undefined, ms); };
                  Date.prototype.setHours = function(h, m, s, ms) { return applyWall(this, undefined, undefined, undefined, h, arguments.length >= 2 ? m : undefined, arguments.length >= 3 ? s : undefined, arguments.length >= 4 ? ms : undefined); };
                  Date.prototype.setMinutes = function(m, s, ms) { return applyWall(this, undefined, undefined, undefined, undefined, m, arguments.length >= 2 ? s : undefined, arguments.length >= 3 ? ms : undefined); };
                  Date.prototype.setSeconds = function(s, ms) { return applyWall(this, undefined, undefined, undefined, undefined, undefined, s, arguments.length >= 2 ? ms : undefined); };
                  Date.prototype.setDate = function(day) { return applyWall(this, undefined, undefined, day); };
                  Date.prototype.setMonth = function(m, day) { return applyWall(this, undefined, m, arguments.length >= 2 ? day : undefined); };
                  Date.prototype.setFullYear = function(y, m, day) { return applyWall(this, y, arguments.length >= 2 ? m : undefined, arguments.length >= 3 ? day : undefined); };
                  function fmt(t) {
                    const p = parts(t), o = offset(t), east = -o, sign = east >= 0 ? '+' : '-', a = Math.abs(east);
                    const gmt = 'GMT' + sign + String(Math.floor(a/60)).padStart(2,'0') + String(a%60).padStart(2,'0');
                    let zn = TZ;
                    try { zn = new OrigDTF('en-US', { timeZone: TZ, timeZoneName: 'long' }).formatToParts(t).find(x => x.type === 'timeZoneName')?.value ?? TZ; } catch {}
                    return { d: DAYS[p.wd] + ' ' + MONTHS[p.mo] + ' ' + String(p.d).padStart(2,'0') + ' ' + String(p.y).padStart(4,'0'),
                             t: String(p.h).padStart(2,'0') + ':' + String(p.mi).padStart(2,'0') + ':' + String(p.s).padStart(2,'0') + ' ' + gmt + ' (' + zn + ')' };
                  }
                  Date.prototype.toDateString = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? 'Invalid Date' : fmt(t).d; };
                  Date.prototype.toTimeString = function() { const t = origGetTime.call(this); return Number.isNaN(t) ? 'Invalid Date' : fmt(t).t; };
                  Date.prototype.toString = function() { const t = origGetTime.call(this); if (Number.isNaN(t)) return 'Invalid Date'; const x = fmt(t); return x.d + ' ' + x.t; };
                  Date.prototype.toLocaleString = function(l, o) { return origTLS.call(this, l === undefined ? LOC : l, o && o.timeZone !== undefined ? o : { ...o, timeZone: TZ }); };
                  Date.prototype.toLocaleDateString = function(l, o) { return origTLDS.call(this, l === undefined ? LOC : l, o && o.timeZone !== undefined ? o : { ...o, timeZone: TZ }); };
                  Date.prototype.toLocaleTimeString = function(l, o) { return origTLTS.call(this, l === undefined ? LOC : l, o && o.timeZone !== undefined ? o : { ...o, timeZone: TZ }); };
                  const PatchedDate = function(...args) {
                    if (!(this instanceof PatchedDate)) return new OrigDate().toString();
                    if (args.length <= 1) return args.length === 0 ? new OrigDate() : new OrigDate(args[0]);
                    const y = Number(args[0]) >= 0 && Number(args[0]) <= 99 ? 1900 + Math.trunc(Number(args[0])) : Number(args[0]);
                    return new OrigDate(wallToUtc(y, Number(args[1] ?? 0), args.length >= 3 ? Number(args[2]) : 1, args.length >= 4 ? Number(args[3]) : 0, args.length >= 5 ? Number(args[4]) : 0, args.length >= 6 ? Number(args[5]) : 0, args.length >= 7 ? Number(args[6]) : 0));
                  };
                  PatchedDate.prototype = OrigDate.prototype;
                  PatchedDate.now = OrigDate.now.bind(OrigDate);
                  PatchedDate.parse = OrigDate.parse.bind(OrigDate);
                  PatchedDate.UTC = OrigDate.UTC.bind(OrigDate);
                  Object.setPrototypeOf(PatchedDate, OrigDate);
                  globalThis.Date = PatchedDate;
                  try {
                    Object.defineProperty(Navigator.prototype, 'language', { configurable: true, get: () => LOC });
                    Object.defineProperty(Navigator.prototype, 'languages', { configurable: true, get: () => LANGS });
                  } catch {}
                  try {
                    const denied = () => ({ code: 1, message: 'User denied Geolocation', PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 });
                    if (typeof Geolocation !== 'undefined') {
                      Geolocation.prototype.getCurrentPosition = (_ok, err) => { if (typeof err === 'function') queueMicrotask(() => err(denied())); };
                      Geolocation.prototype.watchPosition = (_ok, err) => { if (typeof err === 'function') queueMicrotask(() => err(denied())); return 0; };
                    }
                    if (typeof Permissions !== 'undefined' && typeof Permissions.prototype.query === 'function') {
                      const origQuery = Permissions.prototype.query;
                      Permissions.prototype.query = async function(desc) {
                        if (desc && desc.name === 'geolocation') return { name: 'geolocation', state: 'denied', onchange: null, addEventListener() {}, removeEventListener() {}, dispatchEvent: () => false };
                        return origQuery.call(this, desc);
                      };
                    }
                  } catch {}
                })();
                """;
    }
}
