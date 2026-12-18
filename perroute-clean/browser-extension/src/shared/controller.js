// Core browser extension state machine & Zero-Leak / Split-Tunnel orchestrator.
// Works identically across Chrome MV3 and Firefox via `browser-adapter.js`.

import { DaemonClient, tryPairViaNativeHost } from './daemon-client.js';
import { DEFAULT_TUNNEL_DOMAINS, extractHostname, normalizeDomainList, normalizeDomainRule, parseProxyEndpoint, shouldRouteHost } from './rules.js';
import { presetForCountry, sanitizeAcceptLanguage, sanitizeLocale, sanitizeTimezone } from './tz-math.js';

const STORAGE_KEY = 'perroute_browser_state_v1';

export function defaultSettings() {
  return {
    mode: 'all', // 'all' | 'split'
    domains: [...DEFAULT_TUNNEL_DOMAINS],
    bypassDomains: [],
    settingsVersion: 2,
    wantProtected: false,
    setupDone: false,
    lang: 'en',
    autoRefreshSubs: true,
    lastSubRefreshAt: 0,
    favoriteIds: [],
    connectedAt: 0,
    standaloneMode: false,
    proxyEndpoint: '127.0.0.1:17990',
    controlPort: 17999,
    socksPort: 17990,
    httpPort: 17991,
    token: '',
    fallbackCountry: 'DE',
    originCountry: null,
    shields: {
      timezone: true,
      locale: true,
      webrtc: true,
      geo: true,
      dnsPredictionOff: true,
      killSwitch: true,
    },
  };
}

export function mergeSettings(saved) {
  const base = defaultSettings();
  if (!saved || typeof saved !== 'object') return base;
  if (Number(saved.controlPort) === 17899) {
    // Drop legacy desktop credentials without changing explicit external proxies.
    saved = { ...saved, token: '', controlPort: base.controlPort, socksPort: base.socksPort,
      httpPort: base.httpPort, wantProtected: false, connectedAt: 0 };
    if (saved.proxyEndpoint === '127.0.0.1:17890') saved.proxyEndpoint = base.proxyEndpoint;
  }
  const inferredSetup = saved.setupDone !== undefined
    ? Boolean(saved.setupDone)
    : Boolean(saved.wantProtected || saved.token || (saved.proxyEndpoint && saved.proxyEndpoint !== '127.0.0.1:17990' && saved.proxyEndpoint !== '127.0.0.1:10808'));
  const hasV2 = Number(saved.settingsVersion) >= 2;
  const resolvedMode = hasV2
    ? (saved.mode === 'split' ? 'split' : 'all')
    : 'all';
  let validProxyEndpoint = base.proxyEndpoint;
  let proxyWasCorrupt = false;
  if (typeof saved.proxyEndpoint === 'string' && saved.proxyEndpoint.trim()) {
    const rawProxy = saved.proxyEndpoint.trim();
    try {
      parseProxyEndpoint(rawProxy, Number(saved.socksPort) || base.socksPort);
      validProxyEndpoint = rawProxy;
    } catch {
      proxyWasCorrupt = true;
    }
  }
  const cleanStandalone = proxyWasCorrupt ? false : Boolean(saved.standaloneMode);
  const cleanSetupDone = proxyWasCorrupt
    ? Boolean(saved.token || saved.wantProtected)
    : inferredSetup;

  return {
    ...base,
    mode: resolvedMode,
    domains: saved.domains ? normalizeDomainList(saved.domains) : base.domains,
    bypassDomains: saved.bypassDomains ? normalizeDomainList(saved.bypassDomains) : base.bypassDomains,
    settingsVersion: 2,
    wantProtected: Boolean(saved.wantProtected),
    setupDone: cleanSetupDone,
    lang: saved.lang === 'fa' ? 'fa' : 'en',
    autoRefreshSubs: saved.autoRefreshSubs !== false,
    lastSubRefreshAt: Number(saved.lastSubRefreshAt) || 0,
    favoriteIds: Array.isArray(saved.favoriteIds) ? saved.favoriteIds.filter((s) => typeof s === 'string') : [],
    connectedAt: Number(saved.connectedAt) || 0,
    standaloneMode: cleanStandalone,
    proxyEndpoint: validProxyEndpoint,
    controlPort: Number(saved.controlPort) || base.controlPort,
    socksPort: Number(saved.socksPort) || base.socksPort,
    httpPort: Number(saved.httpPort) || base.httpPort,
    token: typeof saved.token === 'string' ? saved.token.trim() : '',
    fallbackCountry: typeof saved.fallbackCountry === 'string' ? saved.fallbackCountry.trim().toUpperCase() || 'DE' : 'DE',
    originCountry: typeof saved.originCountry === 'string' && /^[A-Z]{2}$/i.test(saved.originCountry.trim())
      ? saved.originCountry.trim().toUpperCase()
      : null,
    manualModeAll: Boolean(saved.manualModeAll),
    shields: {
      ...base.shields,
      ...(saved.shields && typeof saved.shields === 'object' ? saved.shields : {}),
    },
  };
}

function isBrowserSelectedInDesktopApps(apps, flavor) {
  if (!Array.isArray(apps) || apps.length === 0) return false;
  const ua = globalThis.navigator?.userAgent || '';
  const names = flavor === 'firefox' ? ['firefox', 'firefox.exe']
    : /Edg\//.test(ua) ? ['microsoft edge', 'msedge.exe']
    : /OPR\//.test(ua) ? ['opera', 'opera.exe']
    : globalThis.navigator?.brave ? ['brave browser', 'brave.exe']
    : ['chrome', 'chrome.exe', 'google chrome', 'google-chrome', 'chromium', 'chromium-browser'];
  return apps.some((app) => {
    const id = String(app?.identifier || app?.displayName || '').trim().toLowerCase();
    const executable = id.split(/[\\/]/).pop().replace(/\.app$/, '');
    return names.includes(executable);
  });
}

export function cleanSiteDomainFromUrl(urlStr) {
  const host = extractHostname(urlStr);
  if (!host) return null;
  return host.startsWith('www.') ? host.slice(4) : host;
}

export class ExtensionController {
  constructor(adapter, { fetchImpl, autoAuditAfterConnect = false } = {}) {
    this.adapter = adapter;
    this.autoAuditAfterConnect = Boolean(autoAuditAfterConnect);
    this.settings = defaultSettings();
    this.client = new DaemonClient({ fetchImpl });
    this.daemon = {
      reachable: false,
      connected: false,
      protected: false,
      exitIp: null,
      directIp: null,
      directCountry: null,
      hostCountry: null,
      geo: null,
      findings: [],
      servers: [],
      subscriptions: [],
      subscriptionMeta: [],
      mainServerId: null,
      mode: 'split',
      apps: null,
      killSwitchTripped: false,
      killSwitchPfActive: false,
      killSwitchSplitActive: false,
      error: null,
    };
    this.standalone = {
      exitIp: null,
      directIp: null,
      directCountry: null,
      geo: null,
      latencyMs: null,
      error: null,
      findings: [],
    };
    this.browserAudit = null;
    this.incognitoAllowed = null;
    this.openTunnelTabsCount = 0;
    this.connectingInProgress = false;
    this.activeTransition = null;
    this.auditInProgress = false;
    this._connectGeneration = 0;
    this._connectOpSeq = 0;
    this._autoAuditPromise = null;
    this.onStateChange = null;
    this.killSwitchTripped = false;
    this.wasHealthy = false;
    this._lastDaemonMode = null;
    this.proxyWarning = null;
  }

  scheduleAutoLeakAudit() {
    if (!this.autoAuditAfterConnect || !this.settings.wantProtected || this.killSwitchTripped) {
      return null;
    }
    const gen = this._connectGeneration;
    this.auditInProgress = true;
    this.emitSnapshot();
    const run = (async () => {
      try {
        await this.runBrowserAntiLeakScorecard();
      } catch {
        /* ignore transient background audit probe failure */
      } finally {
        if (this._connectGeneration === gen) {
          this.auditInProgress = false;
          this.emitSnapshot();
        }
      }
    })();
    this._autoAuditPromise = run;
    return run;
  }

  emitSnapshot() {
    if (typeof this.onStateChange !== 'function') return;
    try {
      this.onStateChange(this.snapshot());
    } catch {
      /* ignore UI broadcast listener failures */
    }
  }

  computeBadgeSpec() {
    if (this.activeTransition) {
      return {
        state: 'busy',
        title: `Egress — ${this.activeTransition.kind === 'disconnecting' ? 'Disconnecting…' : 'Connecting…'}`,
        text: '...',
        color: '#fbbf24',
      };
    }
    if (!this.settings.wantProtected) {
      const hasError = this.settings.standaloneMode
        ? Boolean(this.standalone.error)
        : Boolean(this.daemon.error);
      return hasError
        ? { state: 'error', title: 'Egress — Error (Disconnected)', text: 'ERR', color: '#f59e0b' }
        : { state: 'off', title: 'Egress — Disconnected', text: 'OFF', color: '#64748b' };
    }
    if (this.killSwitchTripped) {
      return { state: 'error', title: 'Egress — Kill Switch Active (Traffic Blocked)', text: 'BLK', color: '#dc2626' };
    }
    if (this.settings.mode === 'split') {
      return { state: 'split', title: 'Egress — Protected (Split Tunnel)', text: 'SPL', color: '#0ea5e9' };
    }
    return { state: 'all', title: 'Egress — Protected (All via VPN)', text: 'ALL', color: '#16a34a' };
  }

  async setTransition(transition) {
    this.activeTransition = transition
      ? {
          kind: transition.kind || 'connecting',
          targetServerId: transition.targetServerId || null,
          startedAt: Date.now(),
        }
      : null;
    await this.adapter.setBadge(this.computeBadgeSpec());
    this.emitSnapshot();
  }

  async init() {
    this.adapter.beginStartupHydration();
    try {
      const saved = await this.adapter.getStorage(STORAGE_KEY);
      this.settings = mergeSettings(saved);
      if (Number(saved?.controlPort) === 17899) await this.save();
      if (saved && typeof saved.proxyEndpoint === 'string' && saved.proxyEndpoint.trim() !== this.settings.proxyEndpoint) {
        await this.save();
      }
      this.client.configure({
        controlPort: this.settings.controlPort,
        token: this.settings.token,
      });

      if (!this.settings.token && !this.settings.standaloneMode) {
        try {
          const paired = await tryPairViaNativeHost(this.adapter.rawApi, { ensureDaemon: false });
          this.settings.controlPort = paired.controlPort;
          this.settings.socksPort = paired.socksPort;
          this.settings.httpPort = paired.httpPort;
          this.settings.token = paired.token;
          this.client.configure({ controlPort: paired.controlPort, token: paired.token });
          await this.save();
        } catch {
          /* native host optional — manual pair remains available */
        }
      }

      if (this.settings.token && !this.settings.standaloneMode) {
        await this.refreshDaemonStatus({ applySync: false });
      }
      // Never wake up a fresh browser session Kill-Switched when Desktop App is closed
      if (!this.settings.standaloneMode && this.settings.wantProtected && !this.daemon.reachable && !this.wasHealthy) {
        this.settings.wantProtected = false;
        this.killSwitchTripped = false;
        await this.save();
      }
      // Fresh extension-only install without Desktop Engine available defaults cleanly to Browser-Only Proxy mode
      if (!saved && !this.settings.token && !this.daemon.reachable && this.adapter.rawApi?.runtime?.id) {
        this.settings.standaloneMode = true;
        this.settings.proxyEndpoint = '127.0.0.1:10808';
        await this.save();
      }
      await this.syncProtection();
      this.incognitoAllowed = await this.adapter.isAllowedIncognito();
    } finally {
      this.adapter.finishStartupHydration();
    }
    return this.snapshot();
  }

  async save() {
    await this.adapter.setStorage(STORAGE_KEY, this.settings);
  }

  effectiveGeo() {
    const fallback = presetForCountry(this.settings.fallbackCountry);
    const live = this.settings.standaloneMode ? this.standalone.geo : this.daemon.geo;
    if (live && live.timezone) {
      const baseForCountry = live.country ? presetForCountry(live.country) : fallback;
      const loc = sanitizeLocale(live.locale || baseForCountry.locale);
      return {
        country: live.country || baseForCountry.country,
        timezone: sanitizeTimezone(live.timezone),
        locale: loc,
        acceptLanguage: sanitizeAcceptLanguage(live.acceptLanguage || baseForCountry.acceptLanguage, loc),
      };
    }
    return {
      country: fallback.country,
      timezone: sanitizeTimezone(fallback.timezone),
      locale: sanitizeLocale(fallback.locale),
      acceptLanguage: sanitizeAcceptLanguage(fallback.acceptLanguage, fallback.locale),
    };
  }

  activePorts() {
    return {
      socksPort: Number(this.daemon.socksPort) || this.settings.socksPort || 17990,
      httpPort: Number(this.daemon.httpPort) || this.settings.httpPort || 17991,
    };
  }

  applyDaemonPayload(status) {
    this.daemon = {
      reachable: true,
      browserOnly: Boolean(status.browserOnly),
      connected: Boolean(status.connected),
      connectingInProgress: Boolean(status.connectingInProgress),
      killSwitch: status.killSwitch !== false,
      protected: Boolean(status.protected),
      exitIp: status.exitIp || null,
      directIp: status.directIp || null,
      directCountry: status.directCountry || null,
      hostCountry: status.hostCountry || null,
      geo: status.geo || null,
      findings: Array.isArray(status.findings) ? status.findings : [],
      servers: Array.isArray(status.servers) ? status.servers : [],
      subscriptions: Array.isArray(status.subscriptions) ? status.subscriptions : [],
      subscriptionMeta: Array.isArray(status.subscriptionMeta) ? status.subscriptionMeta : [],
      mainServerId: status.mainServerId || null,
      mode: status.mode || 'split',
      apps: Array.isArray(status.apps) ? status.apps : null,
      killSwitchTripped: Boolean(status.killSwitchTripped),
      killSwitchPfActive: Boolean(status.killSwitchPfActive),
      killSwitchSplitActive: Boolean(status.killSwitchSplitActive),
      socksPort: status.socksPort || this.settings.socksPort,
      httpPort: status.httpPort || this.settings.httpPort,
      error: null,
    };
    const safeOrigin = [status.hostCountry, status.directCountry]
      .map((c) => (typeof c === 'string' ? c.trim().toUpperCase() : ''))
      .find((c) => /^[A-Z]{2}$/.test(c) && (!status.connected || c !== status.geo?.country));
    if (safeOrigin && safeOrigin !== this.settings.originCountry) {
      this.settings.originCountry = safeOrigin;
      this.save().catch(() => {});
    }
  }

  async ensureNativeDaemon({ ensureDaemon = true } = {}) {
    const paired = await tryPairViaNativeHost(this.adapter.rawApi, { ensureDaemon });
    this.settings.controlPort = paired.controlPort;
    this.settings.socksPort = paired.socksPort;
    this.settings.httpPort = paired.httpPort;
    this.settings.token = paired.token;
    this.client.configure({ controlPort: paired.controlPort, token: paired.token });
    await this.save();
    return paired;
  }

  async callDaemonWithAutoWake(fn) {
    if (!this.settings.token) {
      await this.ensureNativeDaemon({ ensureDaemon: true }).catch(() => {});
    }
    try {
      return await fn();
    } catch (err) {
      const msg = String(err?.message || err);
      const isTransient = msg.includes('Failed to fetch')
        || msg.includes('NetworkError')
        || msg.includes('ECONNREFUSED')
        || msg.includes('401')
        || msg.includes('Token');
      if (isTransient) {
        try {
          await this.ensureNativeDaemon({ ensureDaemon: true });
          return await fn();
        } catch {
          if (msg.includes('Failed to fetch') || msg.includes('NetworkError')) {
            throw new Error(`Egress Helper not running on 127.0.0.1:${this.settings.controlPort}. Install/start the lightweight Egress Helper once (for vless/vmess/ss), or use a SOCKS5/HTTP/HTTPS proxy.`);
          }
        }
      }
      throw err;
    }
  }

  async wakeEngine() {
    this.settings.standaloneMode = false;
    await this.save();
    this.daemon.error = null;
    try {
      await this.ensureNativeDaemon({ ensureDaemon: true });
      await this.refreshDaemonStatus({ applySync: true });
      if (!this.daemon.reachable && !this.daemon.error) {
        this.daemon.error = `Egress Helper not detected on 127.0.0.1:${this.settings.controlPort}. Start the lightweight Egress Helper or enter a proxy address (e.g. 127.0.0.1:10808).`;
      }
    } catch (err) {
      this.daemon.reachable = false;
      this.daemon.connected = false;
      this.daemon.protected = false;
      this.daemon.error = err?.message || String(err);
    }
    return this.syncProtection();
  }

  async refreshDaemonStatus({ applySync = true, retryAuth = true } = {}) {
    if (this.settings.standaloneMode) {
      if (applySync) await this.syncProtection();
      return this.snapshot();
    }
    if (!this.settings.token) {
      await this.ensureNativeDaemon({ ensureDaemon: false }).catch(() => {});
    }
    if (!this.settings.token) {
      this.daemon.reachable = false;
      this.daemon.connected = false;
      this.daemon.protected = false;
      this.daemon.error = this.settings.wantProtected
        ? 'Start the browser helper or paste its token'
        : null;
      if (applySync) await this.syncProtection();
      return this.snapshot();
    }
    try {
      const status = await this.client.getStatus();
      // During a server switch the daemon temporarily has no session. Keep the
      // current proxy and location shield until the new route has settled.
      const pendingEdit = status.connected && status.routesPending && !status.killSwitchTripped
        && !status.findings?.some((finding) => finding.severity === 'blocker');
      if (status.connectingInProgress || pendingEdit) {
        this.daemon.connectingInProgress = true;
        this.daemon.killSwitch = status.killSwitch !== false;
        return this.snapshot();
      }
      const prevMode = this._lastDaemonMode;
      const wasSelected = isBrowserSelectedInDesktopApps(this.daemon.apps, this.adapter.flavor);
      this.applyDaemonPayload(status);
      this._lastDaemonMode = this.daemon.mode;
      if (this.daemon.connected && this.daemon.protected) {
        this.wasHealthy = true;
      }
      if (!this.settings.standaloneMode && this.daemon.reachable && !this.daemon.connected) {
        const desktopLockedThisBrowser = this.daemon.killSwitchPfActive
          || (this.daemon.mode === 'global' && this.daemon.killSwitchTripped)
          || ((this.daemon.killSwitchSplitActive || this.daemon.killSwitchTripped)
            && isBrowserSelectedInDesktopApps(this.daemon.apps, this.adapter.flavor));
        if (!desktopLockedThisBrowser && this.settings.wantProtected) {
          this.settings.wantProtected = false;
          this.wasHealthy = false;
          this.killSwitchTripped = false;
          await this.save();
        }
      }
      if (!this.settings.standaloneMode && this.daemon.reachable && this.daemon.connected && !this.daemon.browserOnly && this.daemon.mode === 'split' && Array.isArray(this.daemon.apps)) {
        const browserSelected = isBrowserSelectedInDesktopApps(this.daemon.apps, this.adapter.flavor);
        if (prevMode === 'global' || (wasSelected && !browserSelected)) {
          this.settings.manualModeAll = false;
        }
        if (!browserSelected && this.settings.wantProtected && this.settings.mode === 'all' && !this.settings.manualModeAll) {
          this.settings.wantProtected = false;
          this.wasHealthy = false;
          this.killSwitchTripped = false;
          await this.save();
        }
      }
    } catch (err) {
      if (retryAuth && (String(err?.message || '').includes('401') || String(err?.message || '').includes('Token'))) {
        try {
          await this.ensureNativeDaemon({ ensureDaemon: false });
          return await this.refreshDaemonStatus({ applySync, retryAuth: false });
        } catch {
          /* fall through */
        }
      }
      this.daemon.reachable = false;
      this.daemon.connected = false;
      this.daemon.protected = false;
      if (!this.settings.standaloneMode && this.settings.wantProtected) {
        let shouldDisarm = !this.wasHealthy || this.daemon.killSwitch === false || !this.settings.shields.killSwitch;
        if (!shouldDisarm && typeof this.adapter.rawApi?.runtime?.sendNativeMessage === 'function') {
          try {
            const pairInfo = await tryPairViaNativeHost(this.adapter.rawApi, { ensureDaemon: false });
            if (pairInfo?.cleanShutdown) shouldDisarm = true;
          } catch {
            /* keep kill switch state if native check fails */
          }
        }
        if (shouldDisarm) {
          this.settings.wantProtected = false;
          this.wasHealthy = false;
          this.killSwitchTripped = false;
          this.daemon.error = null;
          await this.save();
        }
      }
      // Passive background check when shield is OFF should stay cleanly OFF unless auth/HTTP error occurred
      this.daemon.error = this.settings.wantProtected || err?.httpStatus
        ? (err?.message || String(err))
        : null;
    }
    if (applySync) await this.syncProtection();
    return this.snapshot();
  }

  async syncProtection() {
    const want = this.settings.wantProtected;
    let shouldTripKillSwitch = false;

    if (want && !this.settings.standaloneMode && !this.connectingInProgress && this.wasHealthy) {
      const healthy = this.daemon.reachable && this.daemon.connected && this.daemon.protected;
      if (!healthy) {
        shouldTripKillSwitch = this.daemon.killSwitch !== false && Boolean(this.settings.shields.killSwitch);
      }
    }
    this.killSwitchTripped = shouldTripKillSwitch;

    if (!want) {
      await this.adapter.clearProxy();
      await this.adapter.clearPrivacy();
      await this.adapter.applyLocationShield({ active: false });
      await this.adapter.setBadge(this.computeBadgeSpec());
      this.proxyWarning = null;
      return this.snapshot();
    }

    this.proxyWarning = null;
    const { socksPort, httpPort } = this.activePorts();
    let standaloneProxy = null;
    if (this.settings.standaloneMode) {
      try {
        standaloneProxy = parseProxyEndpoint(this.settings.proxyEndpoint, this.settings.socksPort);
      } catch (err) {
        this.proxyWarning = err.message;
      }
    }
    const proxyErr = await this.adapter.applyProxy({
      enabled: !shouldTripKillSwitch,
      mode: this.settings.mode,
      domains: this.settings.domains,
      bypassDomains: this.settings.bypassDomains,
      socksPort,
      httpPort,
      standaloneProxy,
      killSwitch: this.settings.shields.killSwitch && (this.settings.standaloneMode || this.daemon.killSwitch !== false),
      killSwitchTripped: shouldTripKillSwitch,
    });
    if (proxyErr) this.proxyWarning = proxyErr;

    const privacyWarn = await this.adapter.applyPrivacy({
      webrtcProtect: Boolean(this.settings.shields.webrtc),
      disablePrediction: Boolean(this.settings.shields.dnsPredictionOff),
    });
    if (!this.proxyWarning && privacyWarn) {
      this.proxyWarning = privacyWarn;
    }

    const geo = this.effectiveGeo();
    const useShieldScript = Boolean(this.settings.shields.timezone || this.settings.shields.locale || this.settings.shields.webrtc || this.settings.shields.geo);
    await this.adapter.applyLocationShield({
      active: useShieldScript,
      mode: this.settings.mode,
      domains: this.settings.domains,
      bypassDomains: this.settings.bypassDomains,
      timezone: this.settings.shields.timezone ? geo.timezone : undefined,
      locale: this.settings.shields.locale ? geo.locale : undefined,
      acceptLanguage: this.settings.shields.locale ? geo.acceptLanguage : undefined,
      webrtcProtect: Boolean(this.settings.shields.webrtc),
      geoProtect: Boolean(this.settings.shields.geo),
    });

    await this.adapter.setBadge(this.computeBadgeSpec());
    return this.snapshot();
  }

  async fetchJsonWithTimeout(url, timeoutMs = 4500) {
    const controller = typeof AbortController === 'function' ? new AbortController() : null;
    const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;
    try {
      const res = await this.client.fetchImpl(url, controller ? { signal: controller.signal } : {});
      const text = await res.text();
      let json = null;
      try {
        json = text ? JSON.parse(text) : null;
      } catch {
        json = null;
      }
      return { httpOk: res.ok, status: res.status, json };
    } finally {
      if (timer) clearTimeout(timer);
    }
  }

  async probeStandaloneProxy(parsedProxy) {
    const candidates = [];
    if (shouldRouteHost('ipwho.is', this.settings.mode, this.settings.domains, this.settings.bypassDomains)) {
      candidates.push({ url: 'https://ipwho.is/', kind: 'ipwho' });
    }
    if (shouldRouteHost('ipinfo.io', this.settings.mode, this.settings.domains, this.settings.bypassDomains)) {
      candidates.push({ url: 'https://ipinfo.io/json', kind: 'ipinfo' });
    }
    if (candidates.length === 0) {
      return { reachable: true, skipped: true, geo: null };
    }

    let sawHttpResponse = false;
    let exitIp = null;
    let country = null;
    let timezone = null;
    let latitude = null;
    let longitude = null;
    let latencyMs = null;

    for (const c of candidates) {
      const t0 = Date.now();
      try {
        const res = await this.fetchJsonWithTimeout(c.url, 4500);
        sawHttpResponse = true;
        if (!res.json) continue;
        if (c.kind === 'ipwho' && res.json.success !== false && res.json.ip) {
          latencyMs = Math.max(1, Date.now() - t0);
          exitIp = String(res.json.ip);
          country = res.json.country_code ? String(res.json.country_code).toUpperCase() : null;
          timezone = res.json.timezone?.id ? String(res.json.timezone.id) : null;
          if (typeof res.json.latitude === 'number') latitude = res.json.latitude;
          if (typeof res.json.longitude === 'number') longitude = res.json.longitude;
          break;
        }
        if (c.kind === 'ipinfo' && res.json.ip) {
          latencyMs = Math.max(1, Date.now() - t0);
          exitIp = String(res.json.ip);
          country = res.json.country ? String(res.json.country).toUpperCase() : null;
          timezone = res.json.timezone ? String(res.json.timezone) : null;
          if (typeof res.json.loc === 'string' && res.json.loc.includes(',')) {
            const [latStr, lonStr] = res.json.loc.split(',');
            const la = Number(latStr);
            const lo = Number(lonStr);
            if (Number.isFinite(la) && Number.isFinite(lo)) {
              latitude = la;
              longitude = lo;
            }
          }
          break;
        }
      } catch {
        /* proxy transport error or timeout — try next candidate */
      }
    }

    if (!sawHttpResponse) {
      return {
        reachable: false,
        error: `Proxy ${parsedProxy.host}:${parsedProxy.port} did not respond (connection refused, auth failed, or timeout). Verify the proxy address or start your local/remote proxy.`,
      };
    }

    let directIp = null;
    let directCountry = null;
    if (!shouldRouteHost('cloudflare.com', this.settings.mode, this.settings.domains, this.settings.bypassDomains)) {
      try {
        const res = await this.client.fetchImpl('https://cloudflare.com/cdn-cgi/trace');
        const txt = await res.text();
        for (const line of txt.split('\n')) {
          const [k, v] = line.split('=');
          if (k === 'ip' && v) directIp = v.trim();
          if (k === 'loc' && v) directCountry = v.trim().toUpperCase();
        }
      } catch {
        /* try ipify fallback below */
      }
    }
    if (!directIp && !shouldRouteHost('api.ipify.org', this.settings.mode, this.settings.domains, this.settings.bypassDomains)) {
      try {
        const dRes = await this.fetchJsonWithTimeout('https://api.ipify.org?format=json', 3000);
        if (dRes?.json?.ip) directIp = String(dRes.json.ip);
      } catch {
        /* direct IP optional */
      }
    }

    const findings = [];
    if (directIp && exitIp && directIp === exitIp) {
      findings.push({
        code: 'SAME_EXIT_AND_DIRECT_IP',
        severity: 'blocker',
        message: `Tunnel exit IP (${exitIp}) matches Direct IP — proxy did not change external IP.`,
      });
    }

    const geo = country || timezone
      ? {
          country: country || this.settings.fallbackCountry,
          timezone: timezone || presetForCountry(country || this.settings.fallbackCountry).timezone,
          ...(typeof latitude === 'number' && typeof longitude === 'number' ? { latitude, longitude } : {}),
        }
      : null;

    if (directCountry && directCountry !== country && (!exitIp || !directIp || directIp !== exitIp) && !this.daemon?.connected) {
      this.settings.originCountry = directCountry;
    }
    this.standalone = { exitIp, directIp, directCountry, geo, latencyMs, error: null, findings };
    return { reachable: true, geo, latencyMs, findings };
  }

  async connect({ _preserveTransition = false, forceReconnect = false } = {}) {
    const opSeq = ++this._connectOpSeq;
    if (!_preserveTransition) {
      await this.setTransition({
        kind: 'connecting',
        targetServerId: this.settings.standaloneMode ? null : this.daemon.mainServerId,
      });
    }
    try {
      this.settings.wantProtected = true;
      await this.save();
      if (opSeq !== this._connectOpSeq) return this.snapshot();

      if (this.settings.standaloneMode) {
        this.standalone = { exitIp: null, directIp: null, geo: null, error: null, findings: [] };
        let parsedProxy;
        try {
          parsedProxy = parseProxyEndpoint(this.settings.proxyEndpoint, this.settings.socksPort);
        } catch (err) {
          if (opSeq !== this._connectOpSeq) return this.snapshot();
          this.settings.wantProtected = false;
          this.wasHealthy = false;
          await this.save();
          this.standalone.error = err?.message || String(err);
          this.activeTransition = null;
          return this.syncProtection();
        }
        await this.syncProtection();
        if (opSeq !== this._connectOpSeq) return this.snapshot();

        if (this.adapter.rawApi?.runtime?.id) {
          const probe = await this.probeStandaloneProxy(parsedProxy);
          if (opSeq !== this._connectOpSeq) return this.snapshot();
          if (!probe.reachable) {
            this.settings.wantProtected = false;
            this.wasHealthy = false;
            await this.save();
            this.standalone.error = probe.error;
            this.activeTransition = null;
            return this.syncProtection();
          }
          this.wasHealthy = true;
          this.settings.setupDone = true;
          this.settings.connectedAt = Date.now();
          await this.save();
          await this.refreshOpenTunnelTabsCount();
          if (opSeq !== this._connectOpSeq) return this.snapshot();
          this.activeTransition = null;
          this._connectGeneration += 1;
          const out = await this.syncProtection();
          this.scheduleAutoLeakAudit();
          return out;
        }
        this.wasHealthy = true;
        this.settings.setupDone = true;
        this.settings.connectedAt = Date.now();
        await this.save();
        if (opSeq !== this._connectOpSeq) return this.snapshot();
        this.activeTransition = null;
        this._connectGeneration += 1;
        await this.adapter.setBadge(this.computeBadgeSpec());
        this.scheduleAutoLeakAudit();
        return this.snapshot();
      }

      if (!this.settings.standaloneMode) {
        this.connectingInProgress = true;
        try {
          if (!this.settings.token || !this.daemon.reachable) {
            try {
              const paired = await tryPairViaNativeHost(this.adapter.rawApi, { ensureDaemon: true });
              if (opSeq !== this._connectOpSeq) return this.snapshot();
              this.settings.controlPort = paired.controlPort;
              this.settings.socksPort = paired.socksPort;
              this.settings.httpPort = paired.httpPort;
              this.settings.token = paired.token;
              this.client.configure({ controlPort: paired.controlPort, token: paired.token });
              await this.save();
            } catch {
              /* fall through to direct client attempt */
            }
          }
          if (opSeq !== this._connectOpSeq) return this.snapshot();
          this.daemon.error = null;
          const reuseActiveDaemon = !forceReconnect
            && !_preserveTransition
            && this.daemon.reachable
            && this.daemon.connected
            && this.daemon.protected;
          let handled = false;
          if (reuseActiveDaemon) {
            await this.refreshDaemonStatus({ applySync: false });
            if (opSeq !== this._connectOpSeq) return this.snapshot();
            handled = this.daemon.reachable && this.daemon.connected && this.daemon.protected;
          }
          if (!handled) {
            try {
              const status = await this.callDaemonWithAutoWake(() => this.client.connect());
              if (opSeq !== this._connectOpSeq) return this.snapshot();
              this.applyDaemonPayload(status);
            } catch (err) {
              if (opSeq !== this._connectOpSeq) return this.snapshot();
              this.daemon.reachable = Boolean(err?.httpStatus);
              this.daemon.connected = false;
              this.daemon.protected = false;
              const rawErr = err?.message || String(err);
              this.daemon.error = rawErr.includes('No server configured')
                ? 'No server added yet. Paste a subscription URL or share link (vless://, ss://) and click Connect.'
                : rawErr;
            }
          }

          if (opSeq !== this._connectOpSeq) return this.snapshot();
          const healthyNow = this.daemon.reachable && this.daemon.connected && this.daemon.protected;
          if (!healthyNow) {
            this.wasHealthy = false;
            this.settings.wantProtected = false;
            await this.save();
            if (this.daemon.reachable && this.daemon.connected && !this.hasDesktopSplitApps()) {
              await this.client.disconnect().catch(() => {});
              this.daemon.connected = false;
            }
            const blocker = (this.daemon.findings || []).find((f) => f.severity === 'blocker');
            this.daemon.error = this.daemon.error
              || (blocker ? `${blocker.code}: ${blocker.message}` : 'Server failed anti-leak verification.');
            this.activeTransition = null;
            return this.syncProtection();
          }
          this.wasHealthy = true;
          this.settings.setupDone = true;
          this.settings.connectedAt = Date.now();
          await this.save();
          await this.refreshOpenTunnelTabsCount();
        } finally {
          if (opSeq === this._connectOpSeq) {
            this.connectingInProgress = false;
          }
        }
      }
      if (opSeq !== this._connectOpSeq) return this.snapshot();
      this.activeTransition = null;
      this._connectGeneration += 1;
      const out = await this.syncProtection();
      this.scheduleAutoLeakAudit();
      return out;
    } finally {
      if (opSeq === this._connectOpSeq && !_preserveTransition && this.activeTransition) {
        this.activeTransition = null;
        await this.adapter.setBadge(this.computeBadgeSpec());
      }
    }
  }

  hasDesktopSplitApps() {
    return this.daemon.mode === 'split' && Boolean(this.daemon.apps?.length);
  }

  async disconnect() {
    this._connectOpSeq += 1;
    this.connectingInProgress = false;
    this._connectGeneration += 1;
    this.auditInProgress = false;
    await this.setTransition({ kind: 'disconnecting' });
    try {
      this.settings.wantProtected = false;
      this.settings.connectedAt = 0;
      this.killSwitchTripped = false;
      this.wasHealthy = false;
      this.openTunnelTabsCount = 0;
      await this.save();

      const keepDesktop = !this.settings.standaloneMode && this.hasDesktopSplitApps();
      if (!keepDesktop && !this.settings.standaloneMode && this.settings.token) {
        try {
          const status = await this.client.disconnect();
          this.applyDaemonPayload(status);
        } catch (_) {
          // Explicit user disconnect always disarms proxy & returns icon to standby
        }
      }
      if (!keepDesktop) {
        this.daemon.connected = false;
        this.daemon.protected = false;
      }
      this.daemon.error = null;
      this.standalone = { exitIp: null, directIp: null, geo: null, error: null, findings: [] };
      this.browserAudit = null;
      this.activeTransition = null;
      return this.syncProtection();
    } finally {
      if (this.activeTransition) {
        this.activeTransition = null;
        await this.adapter.setBadge(this.computeBadgeSpec());
      }
    }
  }

  async runBrowserAntiLeakScorecard() {
    if (!this.adapter.rawApi?.runtime?.id || !this.settings.wantProtected) {
      return null;
    }
    const mode = this.settings.mode;
    const domains = this.settings.domains;
    const bypassDomains = this.settings.bypassDomains;
    const checks = [];
    let exitIp = null;
    let directIp = null;
    let ipCountry = null;
    let ipTimezone = null;
    let cfCountry = null;
    let dnsIp = null;
    let dnsGeo = null;
    let asnOrg = null;
    let hostingRisk = false;
    let webRtcVerify = null;

    const ipTask = shouldRouteHost('ipwho.is', mode, domains, bypassDomains)
      ? this.fetchJsonWithTimeout('https://ipwho.is/', 4500).then((res) => {
          if (res?.json && res.json.success !== false && res.json.ip) {
            exitIp = String(res.json.ip);
            ipCountry = res.json.country_code ? String(res.json.country_code).toUpperCase() : null;
            ipTimezone = res.json.timezone?.id ? String(res.json.timezone.id) : null;
            asnOrg = res.json.connection?.org || res.json.connection?.isp || null;
          }
        }).catch(() => {})
      : Promise.resolve();

    const dnsTask = shouldRouteHost('edns.ip-api.com', mode, domains, bypassDomains)
      ? this.fetchJsonWithTimeout('https://edns.ip-api.com/json', 4500).then((res) => {
          if (res?.json?.dns) {
            dnsIp = res.json.dns.ip ? String(res.json.dns.ip) : null;
            dnsGeo = res.json.dns.geo ? String(res.json.dns.geo) : null;
          }
        }).catch(() => {})
      : Promise.resolve();

    const cfTask = shouldRouteHost('cloudflare.com', mode, domains, bypassDomains)
      ? (async () => {
          const c = typeof AbortController === 'function' ? new AbortController() : null;
          const t = c ? setTimeout(() => c.abort(), 4500) : null;
          try {
            const res = await this.client.fetchImpl('https://cloudflare.com/cdn-cgi/trace', c ? { signal: c.signal } : {});
            const body = await res.text();
            for (const line of body.split('\n')) {
              const [k, v] = line.split('=');
              if (k === 'loc' && v) cfCountry = v.trim().toUpperCase();
              if (!exitIp && k === 'ip' && v) exitIp = v.trim();
            }
          } finally {
            if (t) clearTimeout(t);
          }
        })().catch(() => {})
      : Promise.resolve();

    const directTask = !shouldRouteHost('api.ipify.org', mode, domains, bypassDomains)
      ? this.fetchJsonWithTimeout('https://api.ipify.org?format=json', 3500).then((dRes) => {
          if (dRes?.json?.ip) directIp = String(dRes.json.ip);
        }).catch(() => {})
      : Promise.resolve().then(() => {
          if (!this.settings.standaloneMode && this.daemon.directIp) {
            directIp = this.daemon.directIp;
          }
        });

    const webrtcTask = typeof this.adapter.inspectWebRtcRuntime === 'function'
      ? this.adapter.inspectWebRtcRuntime({ mode, domains, bypassDomains }).then((v) => {
          webRtcVerify = v || null;
        }).catch(() => {})
      : Promise.resolve();

    await Promise.allSettled([ipTask, dnsTask, cfTask, directTask, webrtcTask]);

    if (!exitIp && shouldRouteHost('ipinfo.io', mode, domains, bypassDomains)) {
      try {
        const res = await this.fetchJsonWithTimeout('https://ipinfo.io/json', 4000);
        if (res?.json?.ip) {
          exitIp = String(res.json.ip);
          ipCountry = res.json.country ? String(res.json.country).toUpperCase() : null;
          ipTimezone = res.json.timezone ? String(res.json.timezone) : null;
          asnOrg = res.json.org || null;
        }
      } catch { /* ignore */ }
    }
    if (!exitIp && shouldRouteHost('ifconfig.me', mode, domains, bypassDomains)) {
      try {
        const res = await this.fetchJsonWithTimeout('https://ifconfig.me/all.json', 4000);
        if (res?.json?.ip_addr) exitIp = String(res.json.ip_addr);
      } catch { /* ignore */ }
    }

    // Fall back to engine-verified exit telemetry when browser-side IP checkers are unrouted or slow
    const engineVerifiedExit = !this.settings.standaloneMode && this.daemon.reachable && this.daemon.connected && this.daemon.exitIp;
    if (!exitIp && engineVerifiedExit) {
      exitIp = this.daemon.exitIp;
      if (!ipCountry && this.daemon.geo?.country) ipCountry = String(this.daemon.geo.country).toUpperCase();
      if (!ipTimezone && this.daemon.geo?.timezone) ipTimezone = String(this.daemon.geo.timezone);
      if (!directIp && this.daemon.directIp) directIp = this.daemon.directIp;
    }

    if (asnOrg && /hetzner|digitalocean|ovh|linode|vultr|aws|amazon|google cloud|oracle|azure|datacenter|hosting|leaseweb|choopa|m247/i.test(asnOrg)) {
      hostingRisk = true;
    }

    const activeGeo = this.effectiveGeo();
    const daemonBlocker = !this.settings.standaloneMode && Array.isArray(this.daemon.findings)
      ? this.daemon.findings.find((f) => f.severity === 'blocker')
      : null;
    checks.push({
      id: 'tunnel_ip',
      label: 'Tunnel Exit IP',
      status: daemonBlocker || (exitIp && directIp && exitIp === directIp)
        ? 'FAIL'
        : (exitIp ? 'PASS' : 'WARN'),
      detail: daemonBlocker
        ? `${daemonBlocker.code}: ${daemonBlocker.message}`
        : exitIp
          ? (directIp ? `Exit ${exitIp} != Direct ${directIp}` : `Active exit ${exitIp}`)
          : 'Exit IP lookup not routed in current domain rules',
    });

    const daemonDnsLeak = !this.settings.standaloneMode && Array.isArray(this.daemon.findings)
      ? this.daemon.findings.find((f) => f.code === 'DNS_LEAK')
      : null;
    if (dnsGeo) {
      const irLeak = /\biran\b/i.test(dnsGeo) && (ipCountry || activeGeo.country) !== 'IR';
      checks.push({
        id: 'dns_leak',
        label: 'DNS Resolver',
        status: irLeak ? 'FAIL' : 'PASS',
        detail: `${dnsGeo}${dnsIp ? ` (${dnsIp})` : ''}`,
      });
    } else if (daemonDnsLeak) {
      checks.push({
        id: 'dns_leak',
        label: 'DNS Resolver',
        status: 'FAIL',
        detail: daemonDnsLeak.message,
      });
    } else {
      const unroutedInSplit = !shouldRouteHost('edns.ip-api.com', mode, domains, bypassDomains);
      const engineDnsClean = Boolean(!this.settings.standaloneMode && this.daemon.reachable && this.daemon.connected);
      checks.push({
        id: 'dns_leak',
        label: 'DNS Resolver',
        status: unroutedInSplit || engineDnsClean ? 'PASS' : 'WARN',
        detail: unroutedInSplit || engineDnsClean
          ? 'Remote resolution enforced (SOCKS5h / proxyDNS:true)'
          : 'EDNS probe unreachable',
      });
    }

    const tzMatches = !ipTimezone || ipTimezone === activeGeo.timezone;
    checks.push({
      id: 'timezone',
      label: 'Timezone & Intl Shield',
      status: this.settings.shields.timezone && tzMatches ? 'PASS' : 'WARN',
      detail: ipTimezone
        ? `Shield ${activeGeo.timezone} vs Exit IP ${ipTimezone}`
        : `Shield ${activeGeo.timezone} (${activeGeo.locale})`,
    });

    const preOpenedFinding = !this.settings.standaloneMode && Array.isArray(this.daemon.findings)
      ? this.daemon.findings.find((f) => f.code === 'PRE_OPENED_APPS_NEED_RELAUNCH')
      : null;
    if (this.settings.standaloneMode) {
      checks.push({
        id: 'startup_tz',
        label: 'Strict-CSP Workers & Startup TZ',
        status: 'WARN',
        detail: 'Direct proxy mode: use Egress Helper or start Chrome with exit TZ for strict-CSP https:// Workers',
      });
    } else if (this.daemon.reachable && this.daemon.connected) {
      checks.push({
        id: 'startup_tz',
        label: 'Strict-CSP Workers & Startup TZ',
        status: preOpenedFinding ? 'WARN' : 'PASS',
        detail: preOpenedFinding
          ? 'Browser opened before VPN connect — relaunch shielded so strict-CSP https:// Workers adopt exit TZ'
          : `Browser process aligned to ${activeGeo.timezone} (https:// Workers & ServiceWorkers shielded)`,
      });
    }

    const dbMismatch = Boolean(cfCountry && ipCountry && cfCountry !== ipCountry);
    checks.push({
      id: 'geo_consistency',
      label: 'GeoIP & ASN Reputation',
      status: dbMismatch || hostingRisk ? 'WARN' : 'PASS',
      detail: dbMismatch
        ? `GeoIP split: Cloudflare=${cfCountry}, ipwho.is=${ipCountry}${asnOrg ? ` · ${asnOrg}` : ''}`
        : `${ipCountry || activeGeo.country}${asnOrg ? ` · ${asnOrg}${hostingRisk ? ' (Datacenter ASN)' : ''}` : ''}`,
    });

    const tabProbeFailed = Boolean(webRtcVerify?.webTabProbe?.tested && webRtcVerify.webTabProbe.count > 0);
    const policyMismatch = Boolean(webRtcVerify?.policyValue && webRtcVerify.policyValue !== 'disable_non_proxied_udp');
    checks.push({
      id: 'webrtc',
      label: 'WebRTC & IPv6 Guard',
      status: !this.settings.shields.webrtc
        ? 'WARN'
        : (tabProbeFailed || policyMismatch ? 'FAIL' : 'PASS'),
      detail: !this.settings.shields.webrtc
        ? 'WebRTC protection disabled in settings'
        : tabProbeFailed
          ? `${webRtcVerify.webTabProbe.count} candidate(s) detected on protected web tab`
          : policyMismatch
            ? `Privacy policy is "${webRtcVerify.policyValue}" (${webRtcVerify.levelOfControl || 'overridden'})`
            : `disable_non_proxied_udp + relay ICE + SDP scrubber${webRtcVerify?.webTabProbe?.tested ? ' (web tab: 0 leaks)' : ''}`,
    });

    this.browserAudit = {
      checkedAt: Date.now(),
      exitIp,
      directIp,
      dnsIp,
      dnsGeo,
      cfCountry,
      ipCountry,
      ipTimezone,
      asnOrg,
      webRtcVerify,
      checks,
    };
    return this.browserAudit;
  }

  async runLeakAudit() {
    this.incognitoAllowed = await this.adapter.isAllowedIncognito();
    if (this.settings.standaloneMode) {
      if (this.settings.wantProtected && this.adapter.rawApi?.runtime?.id) {
        try {
          const parsed = parseProxyEndpoint(this.settings.proxyEndpoint, this.settings.socksPort);
          const probe = await this.probeStandaloneProxy(parsed);
          if (!probe.reachable) this.standalone.error = probe.error;
        } catch (err) {
          this.standalone.error = err?.message || String(err);
        }
      }
      await this.runBrowserAntiLeakScorecard();
      return this.syncProtection();
    }
    if (!this.settings.standaloneMode && this.settings.token) {
      try {
        const status = await this.client.leakAudit();
        this.applyDaemonPayload(status);
      } catch (err) {
        this.daemon.error = err?.message || String(err);
      }
    }
    await this.runBrowserAntiLeakScorecard();
    return this.syncProtection();
  }

  async cleanSiteAndReload(urlStr, tabId = null) {
    if (!urlStr) throw new Error('No active website tab to clear.');
    const cleaned = await this.adapter.cleanSiteDataForUrl(urlStr, tabId);
    if (this.openTunnelTabsCount > 0) {
      this.openTunnelTabsCount = Math.max(0, this.openTunnelTabsCount - 1);
    }
    return { ...this.snapshot(), cleanedOrigin: cleaned.origin };
  }

  async refreshOpenTunnelTabsCount() {
    if (!this.settings.wantProtected || this.killSwitchTripped) {
      this.openTunnelTabsCount = 0;
      return 0;
    }
    this.openTunnelTabsCount = (await this.adapter.countOpenTunnelTabs?.({
      mode: this.settings.mode,
      domains: this.settings.domains,
      bypassDomains: this.settings.bypassDomains,
    })) || 0;
    return this.openTunnelTabsCount;
  }

  async reloadTunnelTabs() {
    const reloaded = (await this.adapter.reloadOpenTunnelTabs?.({
      mode: this.settings.mode,
      domains: this.settings.domains,
      bypassDomains: this.settings.bypassDomains,
    })) || 0;
    this.openTunnelTabsCount = 0;
    return { ...this.snapshot(), reloaded };
  }

  async _ensureConnectedDaemonForLaunch(actionDesc) {
    if (this.settings.standaloneMode) {
      throw new Error(`Switch Connection Engine to Egress Helper before ${actionDesc}.`);
    }
    if (!this.settings.token || !this.daemon.reachable) {
      await this.refreshDaemonStatus({ applySync: false });
    }
    if (!this.daemon.connected) {
      if (!Array.isArray(this.daemon.servers) || this.daemon.servers.length === 0) {
        throw new Error(`Add a server first, then connect before ${actionDesc}.`);
      }
      await this.connect();
      if (!this.daemon.connected) {
        throw new Error(this.daemon.error || `Connect to a server first before ${actionDesc}.`);
      }
    }
  }

  async launchCleanBrowser(target = 'browser') {
    await this._ensureConnectedDaemonForLaunch('launching an isolated clean browser');
    const res = await this.callDaemonWithAutoWake(() => this.client.launchCleanBrowser(target));
    return { ...this.snapshot(), launched: res };
  }

  async relaunchBrowserShielded(target) {
    const resolvedTarget = target || (this.adapter.flavor === 'firefox' ? 'firefox' : 'browser');
    await this._ensureConnectedDaemonForLaunch('relaunching your browser with exit TZ');
    const res = await this.callDaemonWithAutoWake(() => this.client.relaunchBrowserShielded(resolvedTarget));
    return { ...this.snapshot(), launched: res };
  }

  async setMode(mode) {
    this.settings.mode = mode === 'split' ? 'split' : 'all';
    this.settings.manualModeAll = this.settings.mode === 'all';
    await this.save();
    await this.refreshOpenTunnelTabsCount();
    return this.syncProtection();
  }

  async addDomain(domainRaw) {
    const clean = normalizeDomainRule(domainRaw);
    if (!clean) throw new Error('Invalid domain format (example: claude.ai)');
    this.settings.domains = normalizeDomainList([...this.settings.domains, clean]);
    await this.save();
    await this.refreshOpenTunnelTabsCount();
    return this.syncProtection();
  }

  async removeDomain(domainRaw) {
    const clean = normalizeDomainRule(domainRaw);
    this.settings.domains = this.settings.domains.filter((d) => d !== clean);
    await this.save();
    await this.refreshOpenTunnelTabsCount();
    return this.syncProtection();
  }

  async addBypassDomain(domainRaw) {
    const clean = normalizeDomainRule(domainRaw);
    if (!clean) throw new Error('Invalid domain format (example: bank.ir)');
    this.settings.bypassDomains = normalizeDomainList([...this.settings.bypassDomains, clean]);
    await this.save();
    await this.refreshOpenTunnelTabsCount();
    return this.syncProtection();
  }

  async removeBypassDomain(domainRaw) {
    const clean = normalizeDomainRule(domainRaw);
    this.settings.bypassDomains = this.settings.bypassDomains.filter((d) => d !== clean);
    await this.save();
    await this.refreshOpenTunnelTabsCount();
    return this.syncProtection();
  }

  async applyPresetDomains(domains) {
    this.settings.domains = normalizeDomainList([...this.settings.domains, ...(domains || [])]);
    await this.save();
    await this.refreshOpenTunnelTabsCount();
    return this.syncProtection();
  }

  async toggleSiteForUrl(urlStr) {
    const domain = cleanSiteDomainFromUrl(urlStr);
    if (!domain) throw new Error('Current tab URL cannot be split-routed.');
    if (this.settings.mode === 'all') {
      const bypassed = this.settings.bypassDomains.includes(domain);
      return bypassed ? this.removeBypassDomain(domain) : this.addBypassDomain(domain);
    }
    const exists = this.settings.domains.includes(domain);
    if (exists) return this.removeDomain(domain);
    return this.addDomain(domain);
  }

  async updateConfig(patch) {
    const inferredPatch = { ...patch };
    if (inferredPatch.token && inferredPatch.standaloneMode === undefined) {
      inferredPatch.standaloneMode = false;
    }
    if (inferredPatch.proxyEndpoint !== undefined) {
      const candidate = String(inferredPatch.proxyEndpoint || '').trim();
      if (candidate) {
        parseProxyEndpoint(candidate, Number(inferredPatch.socksPort) || this.settings.socksPort);
        inferredPatch.proxyEndpoint = candidate;
      } else {
        inferredPatch.proxyEndpoint = defaultSettings().proxyEndpoint;
      }
      inferredPatch.setupDone = true;
    } else if (inferredPatch.token) {
      inferredPatch.setupDone = true;
    }
    if (inferredPatch.proxyEndpoint !== undefined || inferredPatch.standaloneMode !== undefined) {
      this.standalone = { exitIp: null, directIp: null, geo: null, error: null, findings: [] };
    }
    this.settings = mergeSettings({
      ...this.settings,
      ...inferredPatch,
      shields: {
        ...this.settings.shields,
        ...(inferredPatch?.shields || {}),
      },
    });
    this.client.configure({
      controlPort: this.settings.controlPort,
      token: this.settings.token,
    });
    await this.save();
    if (this.settings.token && !this.settings.standaloneMode) {
      await this.refreshDaemonStatus({ applySync: false });
    }
    return this.syncProtection();
  }

  async resetSettings() {
    const def = defaultSettings();
    const hasPairedHelper = Boolean(this.settings.token && this.daemon.reachable);
    this.settings = mergeSettings({
      ...this.settings,
      fallbackCountry: def.fallbackCountry,
      standaloneMode: hasPairedHelper ? false : def.standaloneMode,
      proxyEndpoint: def.proxyEndpoint,
      controlPort: def.controlPort,
      socksPort: def.socksPort,
      httpPort: def.httpPort,
      autoRefreshSubs: def.autoRefreshSubs,
      manualModeAll: false,
      shields: { ...def.shields },
    });
    this.client.configure({
      controlPort: this.settings.controlPort,
      token: this.settings.token,
    });
    await this.save();
    return this.syncProtection();
  }

  async autoPair() {
    const paired = await tryPairViaNativeHost(this.adapter.rawApi);
    return this.updateConfig({
      controlPort: paired.controlPort,
      socksPort: paired.socksPort,
      httpPort: paired.httpPort,
      token: paired.token,
      standaloneMode: false,
    });
  }

  async selectServer(id) {
    const wasBusyOrProtected = Boolean(this.settings.wantProtected || this.connectingInProgress);
    const opSeq = ++this._connectOpSeq;
    await this.setTransition({
      kind: wasBusyOrProtected ? 'switching' : 'connecting',
      targetServerId: id,
    });
    try {
      this.daemon.error = null;
      const status = await this.callDaemonWithAutoWake(() => this.client.selectServer(id));
      if (opSeq !== this._connectOpSeq) return this.snapshot();
      this.applyDaemonPayload(status);
      this.settings.setupDone = true;
      await this.save();
      if (wasBusyOrProtected) {
        return await this.connect({ _preserveTransition: true, forceReconnect: true });
      }
      this.activeTransition = null;
      return this.syncProtection();
    } finally {
      if (opSeq === this._connectOpSeq && this.activeTransition) {
        this.activeTransition = null;
        await this.adapter.setBadge(this.computeBadgeSpec());
      }
    }
  }

  async toggleFavoriteServer(id) {
    if (!id) return this.snapshot();
    const set = new Set(this.settings.favoriteIds || []);
    if (set.has(id)) set.delete(id);
    else set.add(id);
    this.settings.favoriteIds = [...set];
    await this.save();
    return this.snapshot();
  }

  async pingServers({ id = null, selectFastest = false } = {}) {
    if (selectFastest) {
      await this.setTransition({ kind: 'probing' });
    }
    try {
      if (this.settings.standaloneMode) {
        const parsed = parseProxyEndpoint(this.settings.proxyEndpoint, this.settings.socksPort);
        const probe = await this.probeStandaloneProxy(parsed);
        if (!probe.reachable) {
          this.standalone.error = probe.error;
          this.standalone.latencyMs = -1;
        }
        this.activeTransition = null;
        return this.syncProtection();
      }
      this.daemon.error = null;
      const prevMain = this.daemon.mainServerId;
      const status = await this.callDaemonWithAutoWake(() => this.client.pingServers({ id, selectFastest }));
      this.applyDaemonPayload(status);
      if (selectFastest && this.settings.wantProtected && status.mainServerId && status.mainServerId !== prevMain) {
        return await this.connect({ _preserveTransition: true });
      }
      this.activeTransition = null;
      return this.syncProtection();
    } finally {
      if (this.activeTransition) {
        this.activeTransition = null;
        await this.adapter.setBadge(this.computeBadgeSpec());
      }
    }
  }

  async removeServer(id) {
    if (!id) throw new Error('Select a server to remove.');
    const wasActive = this.settings.wantProtected && this.daemon.mainServerId === id;
    const status = await this.callDaemonWithAutoWake(() => this.client.removeServer(id));
    this.applyDaemonPayload(status);
    if (wasActive && this.daemon.servers.length === 0) {
      return this.disconnect();
    }
    if (wasActive && this.daemon.mainServerId) {
      return this.connect();
    }
    return this.syncProtection();
  }

  async refreshSubscriptions(url = null) {
    this.daemon.error = null;
    const status = await this.callDaemonWithAutoWake(() => this.client.refreshSubscriptions(url));
    this.applyDaemonPayload(status);
    this.settings.lastSubRefreshAt = Date.now();
    await this.save();
    return this.syncProtection();
  }

  async updateSubscription(patch) {
    this.daemon.error = null;
    const status = await this.callDaemonWithAutoWake(() => this.client.updateSubscription(patch));
    this.applyDaemonPayload(status);
    await this.save();
    return this.syncProtection();
  }

  async removeSubscription({ url, removeServers = true }) {
    if (!url) throw new Error('Missing subscription URL.');
    this.daemon.error = null;
    const prevMain = this.daemon.mainServerId;
    const status = await this.callDaemonWithAutoWake(() => this.client.removeSubscription({ url, removeServers }));
    this.applyDaemonPayload(status);
    if (this.settings.wantProtected && this.daemon.servers.length === 0) {
      return this.disconnect();
    }
    if (this.settings.wantProtected && this.daemon.mainServerId && this.daemon.mainServerId !== prevMain) {
      return this.connect();
    }
    return this.syncProtection();
  }

  async maybeAutoRefreshSubscriptions() {
    if (!this.settings.autoRefreshSubs || this.settings.standaloneMode) return false;
    if (!this.daemon.reachable || !Array.isArray(this.daemon.subscriptions) || this.daemon.subscriptions.length === 0) {
      return false;
    }
    const twelveHoursMs = 12 * 3600 * 1000;
    if (Date.now() - (this.settings.lastSubRefreshAt || 0) < twelveHoursMs) {
      return false;
    }
    try {
      await this.refreshSubscriptions();
      return true;
    } catch {
      return false;
    }
  }

  exportRulesConfig() {
    return {
      version: 1,
      exportedAt: new Date().toISOString(),
      mode: this.settings.mode,
      domains: [...this.settings.domains],
      bypassDomains: [...this.settings.bypassDomains],
      fallbackCountry: this.settings.fallbackCountry,
      shields: { ...this.settings.shields },
    };
  }

  async importRulesConfig(jsonText) {
    let parsed;
    try {
      parsed = typeof jsonText === 'string' ? JSON.parse(jsonText) : jsonText;
    } catch {
      throw new Error('Invalid Egress rules JSON file.');
    }
    if (!parsed || !Array.isArray(parsed.domains)) {
      throw new Error('Rules JSON must include a "domains" array.');
    }
    const cleanDomains = normalizeDomainList(parsed.domains);
    if (cleanDomains.length === 0) {
      throw new Error('Rules file contains no valid domain names.');
    }
    const patch = { domains: cleanDomains };
    if (Array.isArray(parsed.bypassDomains)) patch.bypassDomains = normalizeDomainList(parsed.bypassDomains);
    if (parsed.mode === 'split' || parsed.mode === 'all') patch.mode = parsed.mode;
    if (typeof parsed.fallbackCountry === 'string' && parsed.fallbackCountry.trim()) {
      patch.fallbackCountry = parsed.fallbackCountry.trim().toUpperCase();
    }
    if (parsed.shields && typeof parsed.shields === 'object') {
      patch.shields = parsed.shields;
    }
    return this.updateConfig(patch);
  }

  async importServers(payload) {
    const res = await this.callDaemonWithAutoWake(() => this.client.importServers(payload));
    this.settings.setupDone = true;
    if (payload?.subscriptionUrl) {
      this.settings.lastSubRefreshAt = Date.now();
    }
    await this.save();
    await this.refreshDaemonStatus({ applySync: true });
    return { ...this.snapshot(), imported: res?.imported ?? 0 };
  }

  snapshot() {
    const activeGeo = this.effectiveGeo();
    const validOrigin = (cc, geo) => {
      const c = typeof cc === 'string' ? cc.trim().toUpperCase() : '';
      return /^[A-Z]{2}$/.test(c) && (!geo?.country || c !== geo.country) ? c : null;
    };
    const dGeo = this.daemon?.connected ? this.daemon?.geo : null;
    const sGeo = this.standalone?.geo;
    const originCountry = validOrigin(this.daemon?.hostCountry, dGeo)
      || validOrigin(this.daemon?.directCountry, dGeo)
      || validOrigin(this.standalone?.directCountry, sGeo)
      || validOrigin(this.settings.originCountry, this.settings.wantProtected ? activeGeo : null)
      || null;
    return {
      browserFlavor: this.adapter.flavor,
      settings: this.settings,
      daemon: this.daemon,
      standalone: this.standalone,
      browserAudit: this.browserAudit,
      incognitoAllowed: this.incognitoAllowed,
      openTunnelTabsCount: this.openTunnelTabsCount,
      activeGeo,
      originCountry,
      killSwitchTripped: this.killSwitchTripped,
      shieldActive: Boolean(this.settings.wantProtected && !this.killSwitchTripped),
      proxyWarning: this.proxyWarning,
      transition: this.activeTransition,
      auditInProgress: this.auditInProgress,
    };
  }
}
