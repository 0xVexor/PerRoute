import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const shieldSource = fs.readFileSync(
  path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../src/content/location-shield.js'),
  'utf8',
);

function runShieldInSandbox(serverTimingEntries = [], extraGlobals = {}) {
  class FakePerformanceNavigationTiming {
    get serverTiming() {
      return serverTimingEntries;
    }
  }
  class FakePerformance {
    getEntriesByType(type) {
      return type === 'navigation' ? [new FakePerformanceNavigationTiming()] : [];
    }
    getEntriesByName(name) {
      return serverTimingEntries.filter((e) => e.name === name);
    }
  }
  class FakeNavigator {}
  Object.defineProperty(FakeNavigator.prototype, 'language', { configurable: true, get: () => 'fa-IR' });
  Object.defineProperty(FakeNavigator.prototype, 'languages', { configurable: true, get: () => ['fa-IR', 'fa'] });

  let lastRtcConfig = null;
  class FakeRTCPeerConnection {
    constructor(cfg) {
      lastRtcConfig = cfg;
      this._listeners = {};
    }
    addEventListener(type, fn) {
      (this._listeners[type] ||= []).push(fn);
    }
    emitCandidate(candStr) {
      for (const fn of this._listeners.icecandidate || []) {
        fn({ candidate: candStr ? { candidate: candStr } : null });
      }
    }
    get localDescription() {
      return {
        type: 'offer',
        sdp: [
          'v=0',
          'a=candidate:1 1 udp 2122260223 192.168.1.50 51234 typ host generation 0',
          'a=candidate:2 1 udp 1686052607 203.0.113.10 51234 typ srflx raddr 192.168.1.50 rport 51234',
          'a=candidate:3 1 udp 33562623 198.51.100.2 3478 typ relay raddr 192.168.1.50 rport 51234',
        ].join('\r\n'),
      };
    }
    async createOffer() {
      return this.localDescription;
    }
    setConfiguration(cfg) {
      lastRtcConfig = cfg;
    }
    async getStats() {
      return new Map([
        ['lc-host', { type: 'local-candidate', candidateType: 'host', ip: '192.168.1.50' }],
        ['lc-srflx', { type: 'local-candidate', candidateType: 'srflx', ip: '203.0.113.10' }],
        ['lc-relay', { type: 'local-candidate', candidateType: 'relay', ip: '198.51.100.2' }],
      ]);
    }
  }

  let geoError = null;
  class FakeGeolocation {
    getCurrentPosition(_ok, err) {
      if (err) err({ code: 0, message: 'real location' });
    }
  }

  const sandbox = {
    PerformanceNavigationTiming: FakePerformanceNavigationTiming,
    Performance: FakePerformance,
    performance: new FakePerformance(),
    Navigator: FakeNavigator,
    navigator: new FakeNavigator(),
    RTCPeerConnection: FakeRTCPeerConnection,
    Geolocation: FakeGeolocation,
    geolocation: new FakeGeolocation(),
    lastRtcConfig: () => lastRtcConfig,
    setTimeout,
    queueMicrotask,
    ...extraGlobals,
  };
  sandbox.globalThis = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(shieldSource, sandbox);

  return {
    sandbox,
    captureGeoError: async () => {
      await new Promise((resolve) => {
        sandbox.geolocation.getCurrentPosition(
          () => resolve(null),
          (e) => { geoError = e; resolve(e); },
        );
      });
      return geoError;
    },
  };
}

test('location-shield spoofs TZ/Locale/Date, scrubs carrier headers, denies Geo, and blocks WebRTC host/srflx leaks', async () => {
  const carrier = [
    { name: 'pr_shield', description: '1' },
    { name: 'pr_tz', description: 'America/Los_Angeles' },
    { name: 'pr_loc', description: 'en-US' },
    { name: 'pr_webrtc', description: '1' },
    { name: 'pr_geo', description: '1' },
    { name: 'app_render', duration: 42 },
  ];
  const { sandbox, captureGeoError } = runShieldInSandbox(carrier);

  // Carrier stripped from Performance APIs
  const nav = sandbox.performance.getEntriesByType('navigation')[0];
  assert.deepEqual(Array.from(nav.serverTiming, (e) => e.name), ['app_render']);
  assert.equal(sandbox.performance.getEntriesByName('pr_tz').length, 0);

  // Intl & Date match America/Los_Angeles (including string parsing without explicit TZ!)
  assert.equal(vm.runInContext('Intl.DateTimeFormat().resolvedOptions().timeZone', sandbox), 'America/Los_Angeles');
  const offset = vm.runInContext('new Date(Date.UTC(2026, 0, 15, 12, 0, 0)).getTimezoneOffset()', sandbox);
  const str = vm.runInContext('new Date(Date.UTC(2026, 0, 15, 12, 0, 0)).toString()', sandbox);
  assert.equal(offset, 480);
  assert.equal(str.includes('GMT-0800'), true);
  assert.equal(
    vm.runInContext('new Date("2026-01-15T10:00:00").toISOString()', sandbox),
    '2026-01-15T18:00:00.000Z',
  );
  assert.equal(
    vm.runInContext('Date.parse("2026-01-15 10:00:00")', sandbox),
    Date.UTC(2026, 0, 15, 18, 0, 0),
  );
  assert.equal(
    vm.runInContext('new Date("2026-01-15").toISOString()', sandbox),
    '2026-01-15T00:00:00.000Z',
  );
  assert.equal(sandbox.navigator.language, 'en-US');
  assert.deepEqual(Array.from(sandbox.navigator.languages), ['en-US', 'en']);
  assert.equal(vm.runInContext('new Intl.NumberFormat().resolvedOptions().locale', sandbox), 'en-US');
  assert.equal(vm.runInContext('(1234.5).toLocaleString()', sandbox), '1,234.5');
  assert.equal(vm.runInContext('new Intl.RelativeTimeFormat().resolvedOptions().locale', sandbox), 'en-US');

  // Geolocation denied
  const err = await captureGeoError();
  assert.equal(err.code, 1);

  // WebRTC forces relay policy, scrubs SDP host/srflx (including createOffer + setConfiguration), and drops host/srflx ICE events
  const pc = new sandbox.RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] });
  assert.equal(sandbox.lastRtcConfig().iceTransportPolicy, 'relay');
  pc.setConfiguration({ iceTransportPolicy: 'all' });
  assert.equal(sandbox.lastRtcConfig().iceTransportPolicy, 'relay');
  assert.equal(pc.localDescription.sdp.includes('192.168.1.50'), false);
  assert.equal(pc.localDescription.sdp.includes('203.0.113.10'), false);
  assert.equal(pc.localDescription.sdp.includes('typ relay'), true);
  const offer = await pc.createOffer();
  assert.equal(offer.sdp.includes('192.168.1.50'), false);
  assert.equal(offer.sdp.includes('typ relay'), true);

  const seen = [];
  pc.onicecandidate = (ev) => {
    if (ev.candidate) seen.push(ev.candidate.candidate);
  };
  pc.emitCandidate('candidate:1 1 udp 1 192.168.1.50 1234 typ host');
  pc.emitCandidate('candidate:2 1 udp 1 203.0.113.10 1234 typ srflx');
  pc.emitCandidate('candidate:3 1 udp 1 198.51.100.2 3478 typ relay');
  assert.deepEqual(seen, ['candidate:3 1 udp 1 198.51.100.2 3478 typ relay']);

  // getStats strips host/srflx candidates and keeps relay only; subclassing retains relay policy
  const stats = await pc.getStats();
  assert.deepEqual([...stats.keys()], ['lc-relay']);
  vm.runInContext('class SubPC extends RTCPeerConnection {} new SubPC({ iceServers: [] });', sandbox);
  assert.equal(sandbox.lastRtcConfig().iceTransportPolicy, 'relay');
});

test('location-shield synchronously protects freshly accessed iframe.contentWindow against WebRTC & TZ leaks', () => {
  const subWin = {
    RTCPeerConnection: class SubOrigRtc { constructor(cfg) { this.cfg = cfg; } },
  };
  class FakeIframe {}
  Object.defineProperty(FakeIframe.prototype, 'contentWindow', { configurable: true, get: () => subWin });

  const { sandbox } = runShieldInSandbox([
    { name: 'pr_shield', description: '1' },
    { name: 'pr_tz', description: 'America/New_York' },
    { name: 'pr_loc', description: 'en-US' },
    { name: 'pr_webrtc', description: '1' },
    { name: 'pr_geo', description: '1' },
  ], { HTMLIFrameElement: FakeIframe });

  const f = new sandbox.HTMLIFrameElement();
  const win = f.contentWindow;
  const subPc = new win.RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] });
  assert.equal(subPc.cfg.iceTransportPolicy, 'relay');
});

test('location-shield fails closed to UTC / en-US when no Server-Timing carrier is present', () => {
  const { sandbox } = runShieldInSandbox([]);
  assert.equal(vm.runInContext('Intl.DateTimeFormat().resolvedOptions().timeZone', sandbox), 'UTC');
  assert.equal(sandbox.navigator.language, 'en-US');
});

test('location-shield spoofs Temporal.Now, String.prototype.localeCompare, and DOM appendChild -> frames access', () => {
  const seenTzCalls = [];
  const fakeTemporal = {
    Now: {
      timeZoneId: () => 'Asia/Tehran',
      zonedDateTimeISO: (tz) => { seenTzCalls.push(['zoned', tz]); return { timeZoneId: tz || 'Asia/Tehran' }; },
      plainDateTimeISO: (tz) => { seenTzCalls.push(['pdt', tz]); return { tz }; },
      plainDateISO: (tz) => { seenTzCalls.push(['pd', tz]); return { tz }; },
      plainTimeISO: (tz) => { seenTzCalls.push(['pt', tz]); return { tz }; },
    },
  };
  const subWin = {
    RTCPeerConnection: class SubFrameRtc { constructor(cfg) { this.cfg = cfg; } },
  };
  class FakeIframe {
    constructor() { this.tagName = 'IFRAME'; }
  }
  Object.defineProperty(FakeIframe.prototype, 'contentWindow', { configurable: true, get: () => subWin });
  class FakeNode {
    appendChild(child) { return child; }
    insertBefore(child) { return child; }
    replaceChild(child) { return child; }
  }

  const { sandbox } = runShieldInSandbox([
    { name: 'pr_shield', description: '1' },
    { name: 'pr_tz', description: 'Europe/Berlin' },
    { name: 'pr_loc', description: 'de-DE' },
    { name: 'pr_webrtc', description: '1' },
    { name: 'pr_geo', description: '1' },
  ], {
    Temporal: fakeTemporal,
    HTMLIFrameElement: FakeIframe,
    Node: FakeNode,
  });

  assert.equal(sandbox.Temporal.Now.timeZoneId(), 'Europe/Berlin');
  assert.equal(sandbox.Temporal.Now.zonedDateTimeISO().timeZoneId, 'Europe/Berlin');
  assert.equal(sandbox.Temporal.Now.zonedDateTimeISO('UTC').timeZoneId, 'UTC');
  assert.equal(sandbox.Temporal.Now.plainDateTimeISO().tz, 'Europe/Berlin');
  assert.equal(sandbox.Temporal.Now.plainDateISO().tz, 'Europe/Berlin');
  assert.equal(sandbox.Temporal.Now.plainTimeISO().tz, 'Europe/Berlin');
  assert.deepEqual(seenTzCalls, [
    ['zoned', 'Europe/Berlin'],
    ['zoned', 'UTC'],
    ['pdt', 'Europe/Berlin'],
    ['pd', 'Europe/Berlin'],
    ['pt', 'Europe/Berlin'],
  ]);

  // localeCompare defaults to activeLocale ('de-DE'), while honoring explicit locale overrides
  assert.equal(vm.runInContext('"ä".localeCompare("z")', sandbox) < 0, true);

  // Appending an iframe via Node.prototype.appendChild shields subWin without calling iframe.contentWindow first
  const host = new sandbox.Node();
  const frameEl = new sandbox.HTMLIFrameElement();
  host.appendChild(frameEl);
  const subPc = new subWin.RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] });
  assert.equal(subPc.cfg.iceTransportPolicy, 'relay');
});

test('an open page follows the new exit without releasing geolocation', async () => {
  const { sandbox, captureGeoError } = runShieldInSandbox([{ name: 'pr_tz', description: 'Europe/Berlin' }]);
  sandbox.__perrouteUpdateExit('Asia/Tokyo', 'ja-JP');
  assert.equal(vm.runInContext('Intl.DateTimeFormat().resolvedOptions().timeZone', sandbox), 'Asia/Tokyo');
  assert.equal(vm.runInContext('new Date().getTimezoneOffset()', sandbox), -540);
  assert.equal(sandbox.navigator.language, 'ja-JP');
  assert.equal((await captureGeoError()).code, 1);
});
