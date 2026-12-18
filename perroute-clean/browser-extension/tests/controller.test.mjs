import test from 'node:test';
import assert from 'node:assert/strict';
import { createBrowserAdapter } from '../src/background/browser-adapter.js';
import { ExtensionController, mergeSettings } from '../src/shared/controller.js';
import { countryLabel, formatServerLabel, humanizeCheck, tr } from '../src/ui/i18n.js';
import { formatServerDisplay, detectOriginLatLon, detectServerCountry } from '../src/ui/world-map.js';

function makeMockExt({ firefox = false } = {}) {
  const storeData = {};
  const calls = {
    proxySet: [],
    proxyClear: 0,
    webrtcSet: [],
    dnrRules: [],
    scripts: [],
    badge: null,
    firefoxListener: null,
  };

  const ext = {
    storage: {
      local: {
        async get(key) { return { [key]: storeData[key] }; },
        async set(obj) { Object.assign(storeData, obj); },
      },
    },
    proxy: firefox
      ? {
          onRequest: {
            addListener(fn) { calls.firefoxListener = fn; },
          },
        }
      : {
          settings: {
            async get() { return { levelOfControl: 'controllable_by_this_extension' }; },
            async set(cfg) { calls.proxySet.push(cfg); },
            async clear() { calls.proxyClear += 1; },
          },
        },
    privacy: {
      network: {
        webRTCIPHandlingPolicy: {
          async set(v) { calls.webrtcSet.push(v.value); },
          async clear() {},
        },
        networkPredictionEnabled: {
          async set() {},
          async clear() {},
        },
      },
    },
    declarativeNetRequest: {
      async updateSessionRules(req) {
        if (req.addRules) calls.dnrRules = req.addRules;
        else calls.dnrRules = [];
      },
    },
    scripting: {
      async registerContentScripts(list) { calls.scripts = list; },
      async unregisterContentScripts() { calls.scripts = []; },
    },
    action: {
      async setBadgeText(b) { calls.badge = { ...(calls.badge || {}), text: b.text }; },
      async setBadgeBackgroundColor(b) { calls.badge = { ...(calls.badge || {}), color: b.color }; },
      async setIcon(i) { calls.badge = { ...(calls.badge || {}), iconPath: i.path }; },
      async setTitle(t) { calls.badge = { ...(calls.badge || {}), title: t.title }; },
    },
  };
  return { ext, calls, storeData };
}

test('Chromium controller connects in split mode, injects scoped DNR/scripts, and trips fail-closed Kill Switch on daemon drop', async () => {
  const { ext, calls } = makeMockExt({ firefox: false });
  let daemonAlive = true;

  const fetchMock = async (url, init) => {
    assert.equal(init.headers['X-PerRoute-Token'], 'pr_testtoken');
    if (!daemonAlive) throw new Error('ECONNREFUSED');
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({
          connected: true,
          protected: true,
          socksPort: 17990,
          httpPort: 17991,
          exitIp: '198.51.100.77',
          directIp: '203.0.113.5',
          geo: {
            country: 'DE',
            timezone: 'Europe/Berlin',
            locale: 'en-US',
            acceptLanguage: 'en-US,en;q=0.9,de;q=0.8',
          },
          findings: [],
          servers: [{ id: 's1', name: 'Berlin', server: 'de.example.com', port: 443 }],
          mainServerId: 's1',
        });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_testtoken', mode: 'split' });
  const connected = await ctrl.connect();

  assert.equal(connected.shieldActive, true);
  assert.equal(connected.activeGeo.timezone, 'Europe/Berlin');
  assert.equal(calls.webrtcSet.includes('disable_non_proxied_udp'), true);
  assert.equal(calls.badge.text, '');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-split-32.png');
  assert.equal(calls.scripts.length, 1);
  assert.equal(calls.scripts[0].matchOriginAsFallback, true);
  assert.equal(calls.dnrRules[0].condition.requestDomains.includes('claude.ai'), true);

  // Daemon unexpectedly dies -> Kill Switch MUST trip into blackhole
  daemonAlive = false;
  const afterDrop = await ctrl.refreshDaemonStatus();
  assert.equal(afterDrop.killSwitchTripped, true);
  assert.equal(afterDrop.shieldActive, false);
  assert.equal(calls.badge.text, '');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-err-32.png');
  assert.equal(calls.proxySet.at(-1).value.pacScript.data.includes('PROXY 127.0.0.1:9'), true);

  // Explicit disconnect restores everything cleanly
  await ctrl.disconnect();
  assert.equal(calls.badge.text, '');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-off-32.png');
  assert.equal(calls.scripts.length, 0);
  assert.equal(calls.dnrRules.length, 0);
});

test('Firefox controller routes split domains via proxy.onRequest with proxyDNS:true and excludes Chrome-only matchOriginAsFallback', async () => {
  const { ext, calls } = makeMockExt({ firefox: true });
  const adapter = createBrowserAdapter(ext);
  assert.equal(adapter.flavor, 'firefox');

  const ctrl = new ExtensionController(adapter);
  await ctrl.init();
  await ctrl.updateConfig({ standaloneMode: true, mode: 'split', fallbackCountry: 'NL' });
  await ctrl.connect();

  assert.equal(calls.scripts.length, 1);
  assert.equal('matchOriginAsFallback' in calls.scripts[0], false);

  const claudeDecision = await calls.firefoxListener({ url: 'https://claude.ai/chats' });
  assert.deepEqual(claudeDecision, { type: 'socks', host: '127.0.0.1', port: 17990, proxyDNS: true });

  const localDecision = await calls.firefoxListener({ url: 'https://bank.ir/' });
  assert.deepEqual(localDecision, { type: 'direct' });
});

test('DaemonClient invokes globalThis.fetch without illegal receiver binding in Service Workers', async () => {
  const { DaemonClient } = await import('../src/shared/daemon-client.js');
  const prevFetch = globalThis.fetch;
  globalThis.fetch = function (url) {
    if (this !== globalThis && this !== undefined) {
      throw new TypeError("Failed to execute 'fetch' on 'WorkerGlobalScope': Illegal invocation");
    }
    return Promise.resolve({
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({ connected: false, url });
      },
    });
  };
  try {
    const client = new DaemonClient({ token: 'pr_abc' });
    const res = await client.getStatus();
    assert.equal(res.connected, false);
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test('Failed initial connect (NO_TUNNEL_EXIT) rolls back browser proxy cleanly instead of deadlocking websites', async () => {
  const { ext, calls } = makeMockExt({ firefox: false });
  let disconnectedCalled = false;

  const fetchMock = async (url) => {
    const path = new URL(url).pathname;
    if (path === '/disconnect') {
      disconnectedCalled = true;
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({ connected: false, protected: false, servers: [], findings: [] });
        },
      };
    }
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({
          connected: path === '/connect',
          protected: false,
          exitIp: null,
          directIp: '217.179.6.10',
          findings: [{ code: 'NO_TUNNEL_EXIT', severity: 'blocker', message: 'Tunnel did not return a reachable exit IP address.' }],
          servers: [{ id: 'dead', name: 'DeadSS', server: '1.2.3.4', port: 9115 }],
        });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', mode: 'all' });
  const res = await ctrl.connect();

  assert.equal(disconnectedCalled, true);
  assert.equal(res.settings.wantProtected, false);
  assert.equal(res.killSwitchTripped, false);
  assert.equal(calls.badge.text, '');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-err-32.png');
  assert.equal(calls.proxyClear >= 1, true);
  assert.equal(res.daemon.error.includes('NO_TUNNEL_EXIT'), true);
});

test('Passive offline check keeps badge OFF without false ERR, auto-wakes on init when host is ready, and wakeEngine recovers', async () => {
  const { ext, calls } = makeMockExt({ firefox: false });
  const nativeCalls = [];
  let allowWake = false;
  ext.runtime = {
    sendNativeMessage(_host, msg, cb) {
      nativeCalls.push(msg);
      if (msg.action === 'ensureDaemon' && allowWake) {
        cb({ ok: true, controlPort: 17999, socksPort: 17990, httpPort: 17991, token: 'pr_woke' });
      } else {
        cb({ ok: false, error: 'Daemon asleep' });
      }
    },
  };

  const fetchMock = async () => ({
    ok: true,
    status: 200,
    async text() {
      return JSON.stringify({
        connected: false,
        protected: false,
        servers: [{ id: 's1', name: 'Berlin', server: 'de.example.com', port: 443 }],
        mainServerId: 's1',
      });
    },
  });

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  const initSnap = await ctrl.init();
  assert.equal(initSnap.daemon.reachable, false);
  assert.equal(initSnap.daemon.error, null);
  assert.equal(calls.badge.text, '');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-off-32.png');

  allowWake = true;
  const woke = await ctrl.wakeEngine();
  assert.equal(nativeCalls.some((m) => m.action === 'ensureDaemon'), true);
  assert.equal(woke.daemon.reachable, true);
  assert.equal(woke.settings.token, 'pr_woke');
  assert.equal(woke.daemon.servers.length, 1);

  // Returning user with saved settings auto-wakes sleeping Helper seamlessly on init()
  const ctrl2 = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  const autoSnap = await ctrl2.init();
  assert.equal(autoSnap.daemon.reachable, true);
  assert.equal(autoSnap.settings.token, 'pr_woke');
});

test('Extension-only fresh install defaults cleanly to Browser-Only Proxy, probes Exit/Direct IP & auto-TZ, and rolls back unreachable proxies', async () => {
  const { ext, calls } = makeMockExt({ firefox: false });
  ext.runtime = {
    id: 'dljnipldmiebnkdedbmeacgiefkledmi',
    sendNativeMessage(_host, _msg, cb) {
      cb({ ok: false, error: 'Native host not installed' });
    },
  };

  let proxyAlive = true;
  const fetchMock = async (url) => {
    if (url.includes('api.ipify.org')) {
      return { ok: true, status: 200, async text() { return JSON.stringify({ ip: '217.179.6.10' }); } };
    }
    if (!proxyAlive) {
      throw new TypeError('Failed to fetch');
    }
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({ ip: '80.253.251.131', country: 'DE', timezone: 'Europe/Berlin' });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  const initSnap = await ctrl.init();
  assert.equal(initSnap.settings.standaloneMode, true);
  assert.equal(initSnap.settings.mode, 'all');
  assert.equal(initSnap.settings.proxyEndpoint, '127.0.0.1:10808');
  assert.equal(calls.badge.text, '');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-off-32.png');

  const connected = await ctrl.connect();
  assert.equal(connected.shieldActive, true);
  assert.equal(connected.standalone.exitIp, '80.253.251.131');
  assert.equal(connected.activeGeo.timezone, 'Europe/Berlin');
  assert.equal(connected.activeGeo.country, 'DE');
  assert.equal(calls.badge.text, '');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-32.png');
  assert.equal(calls.proxySet.at(-1).value.mode, 'fixed_servers');
  assert.equal(calls.proxySet.at(-1).value.rules.singleProxy.scheme, 'socks5');

  await ctrl.setMode('split');
  const splitConnected = await ctrl.connect();
  assert.equal(splitConnected.standalone.directIp, '217.179.6.10');
  assert.equal(calls.badge.iconPath[32], 'icons/icon-split-32.png');
  assert.equal(calls.proxySet.at(-1).value.mode, 'pac_script');

  // Unreachable standalone proxy rolls back cleanly instead of blackholing
  await ctrl.disconnect();
  proxyAlive = false;
  await ctrl.updateConfig({ standaloneMode: true, proxyEndpoint: '127.0.0.1:59999' });
  const failed = await ctrl.connect();
  assert.equal(failed.settings.wantProtected, false);
  assert.equal(failed.shieldActive, false);
  assert.equal(calls.badge.iconPath[32], 'icons/icon-err-32.png');
  assert.equal(failed.standalone.error.includes('127.0.0.1:59999'), true);
});

test('Anti-leak scorecard flags DNS/GeoIP/IP checks, cleanSiteAndReload clears single origin, and incognito status is surfaced', async () => {
  const { ext } = makeMockExt({ firefox: false });
  const clearedCalls = [];
  const reloadedTabs = [];
  ext.runtime = { id: 'dljnipldmiebnkdedbmeacgiefkledmi' };
  ext.extension = {
    isAllowedIncognitoAccess(cb) {
      cb(false);
    },
  };
  ext.browsingData = {
    async remove(opts, dataToRemove) {
      clearedCalls.push({ opts, dataToRemove });
    },
  };
  ext.tabs = {
    async reload(tabId, opts) {
      reloadedTabs.push({ tabId, opts });
    },
  };

  const fetchMock = async (url) => {
    if (url.includes('ipwho.is')) {
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({
            ip: '80.253.251.131',
            success: true,
            country_code: 'DE',
            timezone: { id: 'Europe/Berlin' },
            connection: { org: 'GLOBAL CONNECTIVITY SOLUTIONS LLP' },
          });
        },
      };
    }
    if (url.includes('edns.ip-api.com')) {
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({ dns: { ip: '172.217.33.152', geo: 'Germany - Google LLC' } });
        },
      };
    }
    if (url.includes('cloudflare.com')) {
      return { ok: true, status: 200, async text() { return 'ip=80.253.251.131\nloc=DE\ncolo=FRA\n'; } };
    }
    if (url.includes('api.ipify.org')) {
      return { ok: true, status: 200, async text() { return JSON.stringify({ ip: '217.179.6.10' }); } };
    }
    return { ok: true, status: 200, async text() { return '{}'; } };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  const initSnap = await ctrl.init();
  assert.equal(initSnap.incognitoAllowed, false);

  await ctrl.updateConfig({ standaloneMode: true, mode: 'split' });
  await ctrl.connect();
  const audit = await ctrl.runLeakAudit();

  assert.equal(audit.browserAudit.exitIp, '80.253.251.131');
  assert.equal(audit.browserAudit.dnsGeo, 'Germany - Google LLC');
  assert.equal(audit.browserAudit.checks.find((c) => c.id === 'tunnel_ip').status, 'PASS');
  assert.equal(audit.browserAudit.checks.find((c) => c.id === 'dns_leak').status, 'PASS');
  assert.equal(audit.browserAudit.checks.find((c) => c.id === 'timezone').status, 'PASS');

  const cleaned = await ctrl.cleanSiteAndReload('https://claude.ai/chat/123', 42);
  assert.equal(cleaned.cleanedOrigin, 'https://claude.ai');
  assert.deepEqual(clearedCalls[0].opts, { origins: ['https://claude.ai'] });
  assert.equal(clearedCalls[0].dataToRemove.cookies, true);
  assert.equal(clearedCalls[0].dataToRemove.serviceWorkers, true);
  assert.deepEqual(reloadedTabs[0], { tabId: 42, opts: { bypassCache: true } });
});

test('First-run setupDone flips on connect, counts/reloads only split-tunnel open tabs, and localizes checks cleanly', async () => {
  const { ext } = makeMockExt({ firefox: false });
  const reloadedTabs = [];
  ext.runtime = {
    id: 'dljnipldmiebnkdedbmeacgiefkledmi',
    sendNativeMessage(_h, _m, cb) { cb({ ok: false }); },
  };
  ext.tabs = {
    async query() {
      return [
        { id: 1, url: 'https://claude.ai/chat/1' },
        { id: 2, url: 'https://chatgpt.com/' },
        { id: 3, url: 'https://bank.ir/' },
        { id: 4, url: 'chrome://extensions/' },
      ];
    },
    async reload(tabId, opts) {
      reloadedTabs.push({ tabId, opts });
    },
  };

  const fetchMock = async () => ({
    ok: true,
    status: 200,
    async text() {
      return JSON.stringify({ ip: '80.253.251.131', success: true, country_code: 'GB', timezone: { id: 'Europe/London' } });
    },
  });

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  const initSnap = await ctrl.init();
  assert.equal(initSnap.settings.setupDone, false);
  assert.equal(initSnap.settings.mode, 'all');
  assert.equal(initSnap.settings.lang, 'en');
  assert.equal(initSnap.openTunnelTabsCount, 0);

  await ctrl.setMode('split');
  const connected = await ctrl.connect();
  assert.equal(connected.settings.setupDone, true);
  assert.equal(connected.openTunnelTabsCount, 2);

  const reloadRes = await ctrl.reloadTunnelTabs();
  assert.equal(reloadRes.reloaded, 2);
  assert.equal(reloadRes.openTunnelTabsCount, 0);
  assert.deepEqual(
    reloadedTabs.map((r) => r.tabId),
    [1, 2],
  );

  await ctrl.setMode('all');
  const bypassed = await ctrl.toggleSiteForUrl('https://bank.ir/login');
  assert.deepEqual(bypassed.settings.bypassDomains, ['bank.ir']);
  const unbypassed = await ctrl.toggleSiteForUrl('https://bank.ir/login');
  assert.deepEqual(unbypassed.settings.bypassDomains, []);

  const { mergeSettings } = await import('../src/shared/controller.js');
  assert.equal(mergeSettings({ mode: 'split' }).mode, 'all');
  assert.equal(mergeSettings({ settingsVersion: 2, mode: 'split' }).mode, 'split');

  const s1 = { id: 's1', name: '🇨🇭 4320_pesar🇨🇭', server: '1.1.1.1', port: 443, protocol: 'shadowsocks' };
  const s2 = { id: 's2', name: '🇨🇭 @spam_tag | VIP', server: '2.2.2.2', port: 443, protocol: 'vless' };
  assert.deepEqual(formatServerDisplay(s1, [s1, s2]), {
    countryCode: 'CH',
    flag: '🇨🇭',
    title: 'Switzerland',
    subtitle: 'Zurich · SS · #1',
  });
  assert.deepEqual(formatServerDisplay(s2, [s1, s2]), {
    countryCode: 'CH',
    flag: '🇨🇭',
    title: 'Switzerland',
    subtitle: 'Zurich · VLESS · #2',
  });

  const faCheck = humanizeCheck({ id: 'webrtc', status: 'PASS', detail: 'raw' }, 'fa');
  assert.equal(faCheck.badge, tr('fa', 'passBadge'));
  assert.equal(countryLabel('GB', 'fa').includes('انگلیس'), true);
});

test('pingServers calls /servers/ping with selectFastest and formats latency labels cleanly', async () => {
  const { ext } = makeMockExt({ firefox: false });
  const pingBodies = [];
  const fetchMock = async (url, init) => {
    if (url.endsWith('/servers/ping')) {
      pingBodies.push(JSON.parse(init.body));
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({
            connected: false,
            protected: false,
            mainServerId: 's2',
            servers: [
              { id: 's1', name: 'Slow/Dead', server: '1.1.1.1', port: 443, latencyMs: -1 },
              { id: 's2', name: 'UK Fast', server: '2.2.2.2', port: 443, latencyMs: 78 },
            ],
            geo: { country: 'GB', timezone: 'Europe/London', locale: 'en-GB', acceptLanguage: 'en-GB,en;q=0.9' },
          });
        },
      };
    }
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({
          connected: false,
          protected: false,
          mainServerId: 's1',
          servers: [
            { id: 's1', name: 'Slow/Dead', server: '1.1.1.1', port: 443, latencyMs: null },
            { id: 's2', name: 'UK Fast', server: '2.2.2.2', port: 443, latencyMs: null },
          ],
        });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', standaloneMode: false });

  const pinged = await ctrl.pingServers({ selectFastest: true });
  assert.deepEqual(pingBodies, [{ selectFastest: true }]);
  assert.equal(pinged.daemon.mainServerId, 's2');
  assert.equal(pinged.daemon.servers[1].latencyMs, 78);
  assert.equal(formatServerLabel(pinged.daemon.servers[1], 'en'), '78ms · UK Fast');
  assert.equal(formatServerLabel(pinged.daemon.servers[0], 'en'), '❌ Timeout · Slow/Dead');
});

test('refreshSubscriptions, auto-refresh timer, removeServer, and rules export/import work end-to-end', async () => {
  const { ext } = makeMockExt({ firefox: false });
  let subRefreshes = 0;
  let servers = [
    { id: 's1', name: 'Node 1', server: '1.1.1.1', port: 443 },
    { id: 's2', name: 'Node 2', server: '2.2.2.2', port: 443 },
  ];
  let subs = ['https://example.com/sub'];
  let subMeta = [
    { url: 'https://example.com/sub', name: 'VIP Plan', enabled: true, autoUpdate: true, totalBytes: 1000, downloadBytes: 250, uploadBytes: 50, nodeCount: 2 },
  ];
  const fetchMock = async (url, init) => {
    if (url.endsWith('/subscriptions/refresh')) {
      subRefreshes += 1;
      servers.push({ id: 's3', name: 'Node 3', server: '3.3.3.3', port: 443 });
    } else if (url.endsWith('/subscriptions/update')) {
      const body = JSON.parse(init.body);
      subMeta = subMeta.map((m) => (m.url === body.url ? { ...m, name: body.name ?? m.name, enabled: body.enabled ?? m.enabled } : m));
    } else if (url.endsWith('/subscriptions/remove')) {
      const body = JSON.parse(init.body);
      subs = subs.filter((u) => u !== body.url);
      subMeta = subMeta.filter((m) => m.url !== body.url);
    } else if (url.endsWith('/servers/remove')) {
      const { id } = JSON.parse(init.body);
      servers = servers.filter((s) => s.id !== id);
    }
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({
          connected: false,
          protected: false,
          mainServerId: servers[0]?.id || null,
          servers,
          subscriptions: subs,
          subscriptionMeta: subMeta,
        });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', standaloneMode: false });

  // Stale timestamp triggers 12h background auto-refresh; immediate second call skips.
  assert.equal(await ctrl.maybeAutoRefreshSubscriptions(), true);
  assert.equal(subRefreshes, 1);
  assert.equal(await ctrl.maybeAutoRefreshSubscriptions(), false);
  assert.equal(subRefreshes, 1);

  const afterRemove = await ctrl.removeServer('s1');
  assert.equal(afterRemove.daemon.servers.some((s) => s.id === 's1'), false);

  const exported = ctrl.exportRulesConfig();
  exported.domains = ['claude.ai', 'cursor.com'];
  exported.mode = 'all';
  exported.fallbackCountry = 'GB';
  const imported = await ctrl.importRulesConfig(JSON.stringify(exported));
  assert.deepEqual(imported.settings.domains, ['claude.ai', 'cursor.com']);
  assert.equal(imported.settings.mode, 'all');
  assert.equal(imported.settings.fallbackCountry, 'GB');

  const favAdded = await ctrl.toggleFavoriteServer('s2');
  assert.deepEqual(favAdded.settings.favoriteIds, ['s2']);
  const favRemoved = await ctrl.toggleFavoriteServer('s2');
  assert.deepEqual(favRemoved.settings.favoriteIds, []);

  const subEdited = await ctrl.updateSubscription({ url: 'https://example.com/sub', name: 'Work Sub', enabled: false });
  assert.equal(subEdited.daemon.subscriptionMeta[0].name, 'Work Sub');
  assert.equal(subEdited.daemon.subscriptionMeta[0].enabled, false);

  const subRemoved = await ctrl.removeSubscription({ url: 'https://example.com/sub', removeServers: true });
  assert.equal(subRemoved.daemon.subscriptions.length, 0);
  assert.equal(subRemoved.daemon.subscriptionMeta.length, 0);
});

test('controller broadcasts live transition state and updates colored icon for busy/switching across views', async () => {
  const { ext, calls } = makeMockExt({ firefox: false });
  const iconLog = [];
  const prevSetIcon = ext.action.setIcon;
  ext.action.setIcon = async (arg) => {
    iconLog.push(arg.path[32]);
    return prevSetIcon(arg);
  };

  let mainId = 's1';
  let isConn = false;
  const fetchMock = async (url, init) => {
    if (url.endsWith('/servers/select')) {
      mainId = JSON.parse(init.body).id;
    } else if (url.endsWith('/connect')) {
      isConn = true;
    } else if (url.endsWith('/disconnect')) {
      isConn = false;
    }
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({
          connected: isConn,
          protected: isConn,
          mainServerId: mainId,
          servers: [
            { id: 's1', name: 'DE', server: 'de.example.com', port: 443 },
            { id: 's2', name: 'NL', server: 'nl.example.com', port: 443 },
          ],
          geo: { country: mainId === 's2' ? 'NL' : 'DE', timezone: mainId === 's2' ? 'Europe/Amsterdam' : 'Europe/Berlin' },
        });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  const emitted = [];
  ctrl.onStateChange = (snap) => emitted.push(snap);
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', standaloneMode: false, mode: 'all' });

  iconLog.length = 0;
  emitted.length = 0;
  const finalConn = await ctrl.connect();
  assert.equal(emitted[0].transition?.kind, 'connecting');
  assert.equal(iconLog[0], 'icons/icon-busy-32.png');
  assert.equal(finalConn.transition, null);
  assert.equal(calls.badge.iconPath[32], 'icons/icon-32.png');

  emitted.length = 0;
  const switched = await ctrl.selectServer('s2');
  assert.equal(emitted[0].transition?.kind, 'switching');
  assert.equal(emitted[0].transition?.targetServerId, 's2');
  assert.equal(switched.transition, null);
  assert.equal(switched.daemon.mainServerId, 's2');
});

test('autoAuditAfterConnect runs leak scorecard automatically after connecting and detects WebRTC tab leaks', async () => {
  const { ext } = makeMockExt({ firefox: false });
  ext.runtime = { id: 'dljnipldmiebnkdedbmeacgiefkledmi' };
  ext.privacy.network.webRTCIPHandlingPolicy.get = async () => ({ value: 'disable_non_proxied_udp', levelOfControl: 'controlled_by_this_extension' });
  ext.scripting.getRegisteredContentScripts = async () => [{ id: 'perroute-location-shield' }];
  ext.tabs = { query: async () => [{ id: 1, active: true, url: 'https://claude.ai/' }] };
  ext.scripting.executeScript = async () => [{ result: { tested: true, count: 0, shieldFlag: true } }];

  const fetchMock = async (url) => {
    if (url.includes('ipwho.is')) {
      return { ok: true, status: 200, async text() { return JSON.stringify({ success: true, ip: '80.253.251.131', country_code: 'DE', timezone: { id: 'Europe/Berlin' } }); } };
    }
    if (url.includes('edns.ip-api.com')) {
      return { ok: true, status: 200, async text() { return JSON.stringify({ dns: { ip: '172.71.1.1', geo: 'Germany - Cloudflare' } }); } };
    }
    if (url.includes('cloudflare.com/cdn-cgi/trace')) {
      return { ok: true, status: 200, async text() { return 'loc=DE\nip=80.253.251.131\n'; } };
    }
    if (url.includes('api.ipify.org')) {
      return { ok: true, status: 200, async text() { return JSON.stringify({ ip: '217.179.6.10' }); } };
    }
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({
          connected: true,
          protected: true,
          exitIp: '80.253.251.131',
          directIp: '217.179.6.10',
          geo: { country: 'DE', timezone: 'Europe/Berlin', locale: 'de-DE' },
          servers: [{ id: 's1', name: 'DE', server: 'de.example.com', port: 443 }],
          mainServerId: 's1',
        });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock, autoAuditAfterConnect: true });
  const snapshots = [];
  ctrl.onStateChange = (s) => snapshots.push(s);
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', standaloneMode: false, mode: 'all' });

  await ctrl.connect();
  assert.ok(ctrl._autoAuditPromise);
  await ctrl._autoAuditPromise;

  const finalSnap = ctrl.snapshot();
  assert.equal(finalSnap.auditInProgress, false);
  assert.ok(finalSnap.browserAudit);
  const webrtcCheck = finalSnap.browserAudit.checks.find((c) => c.id === 'webrtc');
  assert.equal(webrtcCheck?.status, 'PASS');
  assert.equal(webrtcCheck?.detail.includes('web tab: 0 leaks'), true);
  assert.equal(snapshots.some((s) => s.auditInProgress === true), true);
  assert.equal(snapshots.at(-1)?.auditInProgress, false);

  // launchCleanBrowser auto-connects when disconnected and servers exist
  await ctrl.disconnect();
  let launchCalled = false;
  const ctrl2 = new ExtensionController(createBrowserAdapter(ext), {
    fetchImpl: async (url, init) => {
      if (url.endsWith('/launch')) {
        launchCalled = true;
        return { ok: true, status: 200, async text() { return JSON.stringify({ ok: true, pid: 4242 }); } };
      }
      return fetchMock(url, init);
    },
  });
  await ctrl2.init();
  await ctrl2.updateConfig({ token: 'pr_test', standaloneMode: false, mode: 'all' });
  const launched = await ctrl2.launchCleanBrowser('browser');
  assert.equal(launchCalled, true);
  assert.equal(launched.launched.pid, 4242);
  assert.equal(launched.daemon.connected, true);
});

test('relaunchBrowserShielded calls /apps/relaunch without cleanProfile and startup_tz flips WARN -> PASS', async () => {
  const { ext } = makeMockExt({ firefox: false });
  ext.runtime = { id: 'dljnipldmiebnkdedbmeacgiefkledmi' };
  let preOpenedActive = true;
  let relaunchBody = null;

  const fetchMock = async (url, init) => {
    if (url.includes('ipwho.is')) {
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({ success: true, ip: '80.253.251.131', country_code: 'DE', timezone: { id: 'Europe/Berlin' } });
        },
      };
    }
    if (url.endsWith('/apps/relaunch')) {
      relaunchBody = JSON.parse(init?.body || '{}');
      preOpenedActive = false;
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({ ok: true, pid: 7777, target: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', relaunched: true });
        },
      };
    }
    return {
      ok: true,
      status: 200,
      async text() {
        return JSON.stringify({
          connected: true,
          protected: true,
          socksPort: 17990,
          httpPort: 17991,
          exitIp: '80.253.251.131',
          directIp: '217.179.6.10',
          geo: { country: 'DE', timezone: 'Europe/Berlin', locale: 'de-DE' },
          servers: [{ id: 's1', name: 'DE', server: 'de.example.com', port: 443 }],
          mainServerId: 's1',
          findings: preOpenedActive
            ? [{ code: 'PRE_OPENED_APPS_NEED_RELAUNCH', severity: 'warning', message: 'Google Chrome' }]
            : [],
        });
      },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', standaloneMode: false, mode: 'all' });
  await ctrl.connect();

  const warnAudit = await ctrl.runLeakAudit();
  assert.equal(warnAudit.browserAudit.checks.find((c) => c.id === 'startup_tz')?.status, 'WARN');

  const relaunched = await ctrl.relaunchBrowserShielded();
  assert.deepEqual(relaunchBody, { target: 'browser', cleanProfile: false, relaunch: true });
  assert.equal(relaunched.launched.pid, 7777);
  assert.equal(relaunched.launched.relaunched, true);

  const cleanAudit = await ctrl.runLeakAudit();
  assert.equal(cleanAudit.browserAudit.checks.find((c) => c.id === 'startup_tz')?.status, 'PASS');
});

test('mergeSettings and updateConfig heal or reject corrupt proxyEndpoint values such as "{"', async () => {
  const healed = mergeSettings({
    standaloneMode: true,
    setupDone: true,
    fallbackCountry: 'FR',
    proxyEndpoint: '{',
  });
  assert.equal(healed.proxyEndpoint, '127.0.0.1:17990');
  assert.equal(healed.standaloneMode, false);
  assert.equal(healed.setupDone, false);

  const { ext, storeData } = makeMockExt({ firefox: false });
  storeData.perroute_browser_state_v1 = {
    standaloneMode: true,
    setupDone: true,
    fallbackCountry: 'FR',
    proxyEndpoint: '{',
  };
  const ctrl = new ExtensionController(createBrowserAdapter(ext));
  const snap = await ctrl.init();
  assert.equal(snap.settings.proxyEndpoint, '127.0.0.1:17990');
  assert.equal(snap.settings.standaloneMode, false);
  assert.equal(storeData.perroute_browser_state_v1.proxyEndpoint, '127.0.0.1:17990');
  assert.equal(storeData.perroute_browser_state_v1.standaloneMode, false);
  await assert.rejects(() => ctrl.updateConfig({ proxyEndpoint: '{' }), /Invalid proxy address/i);
});

test('resetSettings restores proxy, shields, and fallback defaults while preserving site rules', async () => {
  const { ext, storeData } = makeMockExt({ firefox: false });
  storeData.perroute_browser_state_v1 = {
    mode: 'split',
    fallbackCountry: 'FR',
    socksPort: 18990,
    httpPort: 18991,
    controlPort: 18999,
    autoRefreshSubs: false,
    proxyEndpoint: '127.0.0.1:2080',
    domains: ['claude.ai', 'chatgpt.com'],
    shields: {
      webrtc: false,
      timezone: false,
      geo: false,
      locale: false,
      dnsPredictionOff: false,
      killSwitch: false,
    },
  };
  const ctrl = new ExtensionController(createBrowserAdapter(ext));
  await ctrl.init();
  const snap = await ctrl.resetSettings();
  assert.equal(snap.settings.fallbackCountry, 'DE');
  assert.equal(snap.settings.proxyEndpoint, '127.0.0.1:17990');
  assert.equal(snap.settings.socksPort, 17990);
  assert.equal(snap.settings.httpPort, 17991);
  assert.equal(snap.settings.controlPort, 17999);
  assert.equal(snap.settings.autoRefreshSubs, true);
  assert.equal(snap.settings.shields.webrtc, true);
  assert.equal(snap.settings.shields.timezone, true);
  assert.equal(snap.settings.shields.geo, true);
  assert.equal(snap.settings.shields.locale, true);
  assert.equal(snap.settings.shields.dnsPredictionOff, true);
  assert.equal(snap.settings.shields.killSwitch, true);
  assert.deepEqual(snap.settings.domains, ['claude.ai', 'chatgpt.com']);
});

test('detectOriginLatLon preserves IR origin while VPN/TUN spoofs Europe/London timezone and propagates daemon directCountry', async () => {
  // Even when liveGeo or TZ looks like GB (because OS Kernel TUN set /etc/localtime to Europe/London),
  // a verified originCountry ('IR') keeps YOU pinned in Iran instead of collapsing onto GB.
  const coords = detectOriginLatLon(true, { country: 'GB', timezone: 'Europe/London' }, 'IR');
  assert.deepEqual(coords, [35.69, 51.39]);

  // And when originCountry equals exit country (e.g. Global TUN), it must not treat exit as origin.
  const deduped = detectOriginLatLon(true, { country: 'GB', timezone: 'Europe/London' }, 'GB');
  assert.notDeepEqual(deduped, [51.51, -0.13]);

  const { ext } = makeMockExt({ firefox: false });
  const statusPayload = {
    connected: true,
    protected: true,
    mode: 'all',
    socksPort: 17990,
    httpPort: 17991,
    directIp: '5.114.127.193',
    directCountry: 'IR',
    exitIp: '45.143.200.33',
    geo: { country: 'GB', timezone: 'Europe/London', locale: 'en-GB' },
    mainServerId: 's1',
    servers: [{ id: 's1', name: 'GB', server: 'gb.example.com', port: 443 }],
    apps: [],
    findings: [],
  };
  const fetchMock = async (url) => {
    if (String(url).includes('ipwho.is')) {
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({ success: true, ip: '45.143.200.33', country_code: 'GB', timezone: { id: 'Europe/London' } });
        },
      };
    }
    return {
      ok: true,
      status: 200,
      async text() { return JSON.stringify(statusPayload); },
    };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock, autoAuditAfterConnect: false });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', standaloneMode: false, mode: 'all' });
  const snap = await ctrl.connect();
  assert.equal(snap.originCountry, 'IR');
  assert.equal(snap.daemon.directCountry, 'IR');
  assert.equal(snap.settings.originCountry, 'IR');
});

test('hostCountry overrides polluted originCountry and detectServerCountry reads ISO prefixes cleanly', async () => {
  assert.equal(detectServerCountry({ name: 'de-a9a04b45ff', server: '37.32.10.161' }), 'DE');
  assert.equal(detectServerCountry({ name: 'a9a04b45ff', server: '94.101.187.131' }), null);

  const { ext } = makeMockExt({ firefox: false });
  const calls = [];
  const fetchMock = async (url, init = {}) => {
    calls.push({ url: String(url), method: init.method || 'GET', body: init.body || '' });
    if (String(url).endsWith('/status')) {
      return {
        ok: true,
        status: 200,
        async text() {
          return JSON.stringify({
            connected: true,
            protected: true,
            mode: 'all',
            socksPort: 17990,
            httpPort: 17991,
            hostCountry: 'IR',
            directCountry: 'FR',
            exitIp: '51.15.1.1',
            geo: { country: 'FR', timezone: 'Europe/Paris', locale: 'fr-FR' },
            mainServerId: 's2',
            servers: [
              { id: 's1', name: 'FR Server', server: 'fr.example.com', port: 443 },
              { id: 's2', name: 'de-a9a04b45ff', server: '37.32.10.161', port: 7128 },
            ],
            apps: [],
            findings: [],
          });
        },
      };
    }
    return { ok: true, status: 200, async text() { return JSON.stringify({ ok: true }); } };
  };

  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock, autoAuditAfterConnect: false });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', standaloneMode: false, mode: 'all', originCountry: 'FR' });
  const snap = await ctrl.refreshDaemonStatus({ applySync: false });
  assert.equal(snap.originCountry, 'IR');
  assert.equal(snap.settings.originCountry, 'IR');
});

test('browsers never get Kill-Switched when app is closed, disconnected cleanly, or excluded from Desktop Split', async () => {
  // 1) Browser startup while Desktop App is closed with stale wantProtected:true -> disarms cleanly (NO BLK!)
  const { ext: extBoot, calls: callsBoot, storeData } = makeMockExt({ firefox: false });
  storeData.perroute_browser_state_v1 = {
    settingsVersion: 2,
    mode: 'all',
    wantProtected: true,
    token: 'pr_stale',
    shields: { killSwitch: true },
  };
  const fetchDown = async () => { throw new Error('ECONNREFUSED'); };
  const ctrlBoot = new ExtensionController(createBrowserAdapter(extBoot), { fetchImpl: fetchDown });
  const bootSnap = await ctrlBoot.init();
  assert.equal(bootSnap.killSwitchTripped, false);
  assert.equal(bootSnap.settings.wantProtected, false);
  assert.equal(callsBoot.proxyClear >= 1, true);

  // 2) Desktop clean disconnect AND Desktop Split without Chrome -> disarms browser instead of forcing VPN/BLK
  const { ext } = makeMockExt({ firefox: false });
  let daemonState = {
    connected: true,
    protected: true,
    mode: 'global',
    socksPort: 17990,
    httpPort: 17991,
    geo: { country: 'DE', timezone: 'Europe/Berlin', locale: 'en-US' },
    mainServerId: 's1',
    servers: [{ id: 's1', name: 'DE', server: 'de.example.com', port: 443 }],
    apps: [{ identifier: 'Claude', displayName: 'Claude' }],
    killSwitchTripped: false,
    killSwitchPfActive: false,
    killSwitchSplitActive: false,
    findings: [],
  };
  const fetchMock = async () => ({
    ok: true,
    status: 200,
    async text() { return JSON.stringify(daemonState); },
  });
  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: fetchMock });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_live', standaloneMode: false, mode: 'all' });
  const c1 = await ctrl.connect();
  assert.equal(c1.shieldActive, true);

  // Desktop switches to Split Mode (Chrome NOT in apps) -> Chrome stops forcing all traffic through VPN
  daemonState = { ...daemonState, mode: 'split' };
  const splitSnap = await ctrl.refreshDaemonStatus({ applySync: true });
  assert.equal(splitSnap.settings.wantProtected, false);
  assert.equal(splitSnap.killSwitchTripped, false);

  // Reconnect while Global then cleanly disconnect Desktop -> Chrome disarms without Kill Switch
  daemonState = { ...daemonState, mode: 'global' };
  await ctrl.connect();
  daemonState = { ...daemonState, connected: false, protected: false };
  const dcSnap = await ctrl.refreshDaemonStatus({ applySync: true });
  assert.equal(dcSnap.settings.wantProtected, false);
  assert.equal(dcSnap.killSwitchTripped, false);
});

test('desktop switching keeps the browser shield, then a daemon exit with Kill Switch off clears the proxy', async () => {
  const { ext, calls } = makeMockExt();
  let status = { connected: true, protected: true, mode: 'global', killSwitch: false };
  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: async () => {
    if (!status) throw new Error('ECONNREFUSED');
    return { ok: true, status: 200, text: async () => JSON.stringify(status) };
  } });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', mode: 'all' });
  await ctrl.connect();
  const clears = calls.proxyClear;
  status = { ...status, connected: false, protected: false, connectingInProgress: true };
  const switching = await ctrl.refreshDaemonStatus();
  assert.equal(switching.settings.wantProtected, true);
  assert.equal(switching.killSwitchTripped, false);
  assert.equal(calls.proxyClear, clears);
  status = null;
  const stopped = await ctrl.refreshDaemonStatus();
  assert.equal(stopped.killSwitchTripped, false);
  assert.equal(stopped.settings.wantProtected, false);
  assert.ok(calls.proxyClear > clears);
});

test('desktop Split keeps Chrome independent of pending edits, other browsers and shared app sessions', async () => {
  const { ext, calls } = makeMockExt();
  let status = { connected: true, protected: true, mode: 'split', killSwitch: true,
    apps: [{ identifier: 'Google Chrome' }, { identifier: 'ChatGPT' }] };
  let stops = 0;
  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: async (url) => {
    if (url.endsWith('/disconnect')) stops++;
    return { ok: true, status: 200, text: async () => JSON.stringify(status) };
  } });
  await ctrl.init();
  await ctrl.updateConfig({ token: 'pr_test', mode: 'all' });
  await ctrl.connect();
  await ctrl.setMode('all');
  const count = calls.proxySet.length;
  status = { ...status, routesPending: true, protected: false };
  assert.equal((await ctrl.refreshDaemonStatus()).killSwitchTripped, false);
  assert.equal(calls.proxySet.length, count);
  status = { ...status, routesPending: false, protected: true,
    apps: [{ identifier: 'ChatGPT' }, { identifier: 'Microsoft Edge' }, { identifier: 'Search' }] };
  const removed = await ctrl.refreshDaemonStatus();
  assert.equal(removed.settings.wantProtected, false);
  assert.equal(removed.killSwitchTripped, false);
  await ctrl.disconnect();
  assert.equal(stops, 0);
  assert.equal(ctrl.daemon.connected, true);
  status = { ...status, protected: false };
  await ctrl.connect({ forceReconnect: true });
  assert.equal(stops, 0);
});

test('browser helper replaces legacy desktop credentials and owns its proxy independently', async () => {
  const { ext, storeData } = makeMockExt();
  storeData.perroute_browser_state_v1 = {
    settingsVersion: 2, controlPort: 17899, socksPort: 17890, httpPort: 17891,
    token: 'pr_desktop', wantProtected: true, mode: 'all', domains: ['example.org'],
  };
  const requests = [];
  const ctrl = new ExtensionController(createBrowserAdapter(ext), { fetchImpl: async (url, init) => {
    assert.equal(new URL(url).port, '17999');
    assert.equal(init.headers['X-PerRoute-Token'], 'pr_browser');
    requests.push(new URL(url).pathname);
    const connected = !url.endsWith('/disconnect');
    return { ok: true, status: 200, text: async () => JSON.stringify({
      browserOnly: true, connected, protected: connected, mode: 'split', apps: [],
      socksPort: 17990, httpPort: 17991,
    }) };
  } });
  const boot = await ctrl.init();
  assert.equal(boot.settings.token, '');
  assert.equal(boot.settings.wantProtected, false);
  assert.deepEqual(boot.settings.domains, ['example.org']);
  await ctrl.updateConfig({ token: 'pr_browser', standaloneMode: false });
  await ctrl.connect();
  assert.equal((await ctrl.refreshDaemonStatus()).settings.wantProtected, true);
  await ctrl.disconnect();
  assert.ok(requests.includes('/disconnect'));
});
