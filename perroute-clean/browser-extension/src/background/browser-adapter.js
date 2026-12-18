// Unified cross-browser adapter for Chrome/Chromium MV3 and Firefox MV3.
// Handles proxy routing (PAC vs proxy.onRequest + proxyDNS:true), privacy APIs,
// DNR header shields, MAIN-world document_start script registration, storage, and badges.

import { buildChromiumPacScript, buildMatchPatterns, decideFirefoxProxy, extractHostname, normalizeDomainList, shouldRouteHost } from '../shared/rules.js';
import { sanitizeAcceptLanguage, sanitizeLocale, sanitizeTimezone } from '../shared/tz-math.js';

const SHIELD_SCRIPT_ID = 'perroute-location-shield';
const DNR_RULE_DOC = 9101;
const DNR_RULE_SUB = 9102;
const SUBRESOURCE_TYPES = [
  'xmlhttprequest',
  'script',
  'stylesheet',
  'image',
  'font',
  'media',
  'websocket',
  'ping',
  'other',
];

export function detectBrowserFlavor(api) {
  if (api?.proxy && typeof api.proxy.onRequest?.addListener === 'function') {
    return 'firefox';
  }
  return 'chromium';
}

export function createBrowserAdapter(rawApi = globalThis.browser || globalThis.chrome) {
  const flavor = detectBrowserFlavor(rawApi);

  // Firefox background wakeup state guard: if Firefox fires proxy.onRequest before
  // initialization finishes, await `readyPromise` rather than ever failing open to DIRECT.
  let firefoxPolicy = {
    enabled: false,
    mode: 'all',
    domains: [],
    bypassDomains: [],
    socksPort: 17990,
    killSwitch: true,
    killSwitchTripped: false,
  };
  let firefoxReadyResolve = null;
  let firefoxReadyPromise = Promise.resolve();
  let firefoxListenerAttached = false;
  let proxyAuthCreds = null;
  let authListenerAttached = false;
  const authAttempts = new Map();

  function ensureAuthListener() {
    if (authListenerAttached) return;
    const onAuth = rawApi?.webRequest?.onAuthRequired;
    if (!onAuth?.addListener) return;
    authListenerAttached = true;
    try {
      onAuth.addListener(
        (details) => {
          if (!details?.isProxy || !proxyAuthCreds?.username) return {};
          const prev = authAttempts.get(details.requestId) || 0;
          if (prev >= 1) return { cancel: true };
          authAttempts.set(details.requestId, prev + 1);
          if (authAttempts.size > 200) authAttempts.clear();
          return {
            authCredentials: {
              username: proxyAuthCreds.username,
              password: proxyAuthCreds.password || '',
            },
          };
        },
        { urls: ['<all_urls>'] },
        ['blocking'],
      );
    } catch {
      /* blocking webRequest auth unavailable in restricted context */
    }
  }

  function ensureFirefoxListener() {
    if (flavor !== 'firefox' || firefoxListenerAttached) return;
    firefoxListenerAttached = true;
    rawApi.proxy.onRequest.addListener(
      (details) => {
        const url = details?.url || '';
        const initiatorUrl = details?.documentUrl || details?.originUrl || '';
        if (firefoxReadyResolve) {
          return firefoxReadyPromise.then(() => decideFirefoxProxy(url, { ...firefoxPolicy, initiatorUrl }));
        }
        return decideFirefoxProxy(url, { ...firefoxPolicy, initiatorUrl });
      },
      { urls: ['<all_urls>'] },
    );
  }

  return {
    flavor,
    rawApi,

    beginStartupHydration() {
      if (flavor === 'firefox') {
        ensureFirefoxListener();
        firefoxReadyPromise = new Promise((res) => {
          firefoxReadyResolve = res;
        });
      }
    },

    finishStartupHydration() {
      if (firefoxReadyResolve) {
        const r = firefoxReadyResolve;
        firefoxReadyResolve = null;
        r();
      }
    },

    async getStorage(key) {
      const area = rawApi?.storage?.local;
      if (!area) return undefined;
      const obj = await area.get(key);
      return obj?.[key];
    },

    async setStorage(key, value) {
      const area = rawApi?.storage?.local;
      if (!area) return;
      await area.set({ [key]: value });
    },

    async applyProxy({ enabled, mode, domains, bypassDomains = [], socksPort, httpPort, standaloneProxy, killSwitch, killSwitchTripped }) {
      const cleanDomains = normalizeDomainList(domains);
      const cleanBypass = normalizeDomainList(bypassDomains);
      proxyAuthCreds = standaloneProxy?.username
        ? { username: standaloneProxy.username, password: standaloneProxy.password || '' }
        : null;
      if (proxyAuthCreds) ensureAuthListener();

      if (flavor === 'firefox') {
        ensureFirefoxListener();
        firefoxPolicy = {
          enabled: Boolean(enabled),
          mode,
          domains: cleanDomains,
          bypassDomains: cleanBypass,
          socksPort: Number(socksPort) || 17990,
          standaloneProxy: standaloneProxy || null,
          killSwitch: Boolean(killSwitch),
          killSwitchTripped: Boolean(killSwitchTripped),
        };
        return null;
      }

      // Chromium MV3 via dynamic PAC script
      const proxySettings = rawApi?.proxy?.settings;
      if (!proxySettings) return 'Browser proxy API unavailable.';

      try {
        const current = await proxySettings.get({ incognito: false });
        if (current?.levelOfControl === 'not_controllable') {
          return 'Browser proxy settings are locked by enterprise policy.';
        }
        if (current?.levelOfControl === 'controlled_by_other_extensions') {
          return 'Another extension controls the browser proxy settings.';
        }

        if (!enabled && !killSwitchTripped) {
          await proxySettings.clear({ scope: 'regular' });
          return null;
        }

        // Full-tunnel All-VPN mode without Direct exceptions uses fixed_servers SOCKS5
        // so Chromium WebRTC disable_non_proxied_udp binds directly to SOCKS5 without PAC fallback.
        if (enabled && !killSwitchTripped && mode === 'all' && cleanBypass.length === 0) {
          const singleProxy = standaloneProxy?.host && standaloneProxy?.port
            ? {
                scheme: standaloneProxy.scheme === 'https'
                  ? 'https'
                  : standaloneProxy.scheme === 'http'
                    ? 'http'
                    : 'socks5',
                host: standaloneProxy.host,
                port: Number(standaloneProxy.port),
              }
            : {
                scheme: 'socks5',
                host: '127.0.0.1',
                port: Number(socksPort) || 17990,
              };
          await proxySettings.set({
            value: {
              mode: 'fixed_servers',
              rules: {
                singleProxy,
                bypassList: ['localhost', '127.0.0.1', '::1', '<local>', '*.local', '*.localhost', '*.internal'],
              },
            },
            scope: 'regular',
          });
          return null;
        }

        const pacData = buildChromiumPacScript({
          mode,
          domains: cleanDomains,
          bypassDomains: cleanBypass,
          socksPort: Number(socksPort) || 17990,
          httpPort: Number(httpPort) || 17991,
          standaloneProxy: standaloneProxy || null,
          killSwitch: Boolean(killSwitch),
          blackholeOnly: Boolean(killSwitchTripped),
        });
        await proxySettings.set({
          value: {
            mode: 'pac_script',
            pacScript: { data: pacData, mandatory: true },
          },
          scope: 'regular',
        });
        return null;
      } catch (err) {
        return err?.message || String(err);
      }
    },

    async clearProxy() {
      if (flavor === 'firefox') {
        firefoxPolicy = {
          enabled: false,
          mode: 'all',
          domains: [],
          bypassDomains: [],
          socksPort: 17990,
          killSwitch: true,
          killSwitchTripped: false,
        };
        return;
      }
      try {
        await rawApi?.proxy?.settings?.clear({ scope: 'regular' });
      } catch {
        /* ignore */
      }
    },

    async applyPrivacy({ webrtcProtect, disablePrediction }) {
      const net = rawApi?.privacy?.network;
      if (!net) return null;
      let warning = null;
      try {
        if (net.webRTCIPHandlingPolicy) {
          if (webrtcProtect) {
            await net.webRTCIPHandlingPolicy.set({ value: 'disable_non_proxied_udp' });
            try {
              const verified = await net.webRTCIPHandlingPolicy.get?.({});
              if (verified && verified.value && verified.value !== 'disable_non_proxied_udp') {
                warning = `WebRTC privacy policy is overridden (${verified.value}; ${verified.levelOfControl || 'policy'}).`;
              }
            } catch {
              /* ignore readback unsupported */
            }
          } else {
            await net.webRTCIPHandlingPolicy.clear({});
          }
        }
      } catch {
        warning = 'WebRTC OS/policy control prevented native privacy policy override (JS WebRTC guard still active).';
      }
      try {
        if (net.networkPredictionEnabled) {
          if (disablePrediction) {
            await net.networkPredictionEnabled.set({ value: false });
          } else {
            await net.networkPredictionEnabled.clear({});
          }
        }
      } catch {
        /* policy-locked prediction setting */
      }
      try {
        const svc = rawApi?.privacy?.services;
        if (svc?.alternateErrorPagesEnabled) {
          if (disablePrediction) {
            await svc.alternateErrorPagesEnabled.set({ value: false });
          } else {
            await svc.alternateErrorPagesEnabled.clear({});
          }
        }
      } catch {
        /* policy-locked alternate error pages */
      }
      return warning;
    },

    async clearPrivacy() {
      const net = rawApi?.privacy?.network;
      if (net) {
        try {
          await net.webRTCIPHandlingPolicy?.clear({});
        } catch {
          /* ignore */
        }
        try {
          await net.networkPredictionEnabled?.clear({});
        } catch {
          /* ignore */
        }
      }
      try {
        await rawApi?.privacy?.services?.alternateErrorPagesEnabled?.clear({});
      } catch {
        /* ignore */
      }
    },

    async applyLocationShield({ active, mode, domains, bypassDomains = [], timezone, locale, acceptLanguage, webrtcProtect, geoProtect }) {
      const dnr = rawApi?.declarativeNetRequest;
      const scripting = rawApi?.scripting;
      const cleanDomains = normalizeDomainList(domains);
      const cleanBypass = normalizeDomainList(bypassDomains);

      // Active updates replace the header rules atomically. Never clear them on every poll.
      const enabled = active && (mode !== 'split' || cleanDomains.length > 0);
      if (!enabled && dnr?.updateSessionRules) {
        try {
          await dnr.updateSessionRules({ removeRuleIds: [DNR_RULE_DOC, DNR_RULE_SUB] });
        } catch {
          /* ignore */
        }
      }
      if (!enabled && scripting?.unregisterContentScripts) {
        try {
          await scripting.unregisterContentScripts({ ids: [SHIELD_SCRIPT_ID] });
        } catch {
          /* ignore when absent */
        }
      }

      if (!enabled) return;

      const tz = sanitizeTimezone(timezone);
      const loc = sanitizeLocale(locale);
      const acceptLang = sanitizeAcceptLanguage(acceptLanguage, loc);

      const carrierHeader = [
        'pr_shield;desc="1"',
        `pr_tz;desc="${tz}"`,
        `pr_loc;desc="${loc}"`,
        `pr_webrtc;desc="${webrtcProtect ? '1' : '0'}"`,
        `pr_geo;desc="${geoProtect ? '1' : '0'}"`,
      ].join(', ');

      const domainCondition = mode === 'all'
        ? { urlFilter: '*', excludedRequestDomains: ['localhost', '127.0.0.1', ...cleanBypass] }
        : { urlFilter: '*', requestDomains: cleanDomains };

      if (dnr?.updateSessionRules) {
        try {
          await dnr.updateSessionRules({
            removeRuleIds: [DNR_RULE_DOC, DNR_RULE_SUB],
            addRules: [
              {
                id: DNR_RULE_DOC,
                priority: 1,
                action: {
                  type: 'modifyHeaders',
                  requestHeaders: [{ header: 'Accept-Language', operation: 'set', value: acceptLang }],
                  responseHeaders: [
                    { header: 'Server-Timing', operation: 'append', value: carrierHeader },
                    { header: 'Timing-Allow-Origin', operation: 'set', value: '*' },
                  ],
                },
                condition: { ...domainCondition, resourceTypes: ['main_frame', 'sub_frame'] },
              },
              {
                id: DNR_RULE_SUB,
                priority: 1,
                action: {
                  type: 'modifyHeaders',
                  requestHeaders: [{ header: 'Accept-Language', operation: 'set', value: acceptLang }],
                },
                condition: { ...domainCondition, resourceTypes: SUBRESOURCE_TYPES },
              },
            ],
          });
        } catch {
          /* fallback cleanly if strict schema rejects */
        }
      }

      if (scripting?.registerContentScripts) {
        const matches = mode === 'all' ? ['http://*/*', 'https://*/*'] : buildMatchPatterns(cleanDomains);
        const excludeMatches = mode === 'all' && cleanBypass.length > 0 ? buildMatchPatterns(cleanBypass) : undefined;
        if (matches.length > 0) {
          const baseSpec = {
            id: SHIELD_SCRIPT_ID,
            js: ['content/location-shield.js'],
            matches,
            ...(excludeMatches ? { excludeMatches } : {}),
            allFrames: true,
            runAt: 'document_start',
            world: 'MAIN',
          };
          const spec = flavor === 'chromium' ? { ...baseSpec, matchOriginAsFallback: true } : baseSpec;
          const registered = await scripting.getRegisteredContentScripts?.({ ids: [SHIELD_SCRIPT_ID] });
          if (registered?.length && scripting.updateContentScripts) {
            await scripting.updateContentScripts([{ ...spec, excludeMatches: excludeMatches || [] }]);
          } else {
            if (!scripting.getRegisteredContentScripts || registered?.length) {
              try {
                await scripting.unregisterContentScripts?.({ ids: [SHIELD_SCRIPT_ID] });
              } catch {
                // Legacy browsers may reject removal of a missing registration.
              }
            }
            try {
              await scripting.registerContentScripts([spec]);
            } catch {
              await scripting.registerContentScripts([baseSpec]);
            }
          }
        }
      }

      // Immediately harden already-open tunnelled tabs (WebRTC relay guard, Geo deny, TZ/Locale)
      // even before the user reloads them.
      if (typeof scripting?.executeScript === 'function' && typeof rawApi?.tabs?.query === 'function') {
        try {
          const tabs = await rawApi.tabs.query({});
          for (const tab of tabs || []) {
            const url = tab?.url || '';
            if (!/^https?:\/\//i.test(url) || tab.id == null) continue;
            const host = extractHostname(url);
            if (!host || !shouldRouteHost(host, mode, cleanDomains, cleanBypass)) continue;
            try {
              await scripting.executeScript({
                target: { tabId: tab.id, allFrames: true },
                world: 'MAIN',
                func: (cfg) => {
                  if (globalThis.__perrouteLocationShieldActive) {
                    globalThis.__perrouteUpdateExit?.(cfg.tz, cfg.loc);
                  } else {
                    globalThis.__perroutePreloadShield = cfg;
                  }
                },
                args: [{ tz, loc, webrtc: Boolean(webrtcProtect), geo: Boolean(geoProtect) }],
              });
              await scripting.executeScript({
                target: { tabId: tab.id, allFrames: true },
                world: 'MAIN',
                files: ['content/location-shield.js'],
              });
            } catch {
              /* ignore restricted/discarded tabs */
            }
          }
        } catch {
          /* ignore tabs query error */
        }
      }
    },

    async setBadge({ state, title } = {}) {
      const action = rawApi?.action || rawApi?.browserAction;
      if (!action) return;
      const prefixMap = {
        all: 'icons/icon',
        split: 'icons/icon-split',
        busy: 'icons/icon-busy',
        error: 'icons/icon-err',
        off: 'icons/icon-off',
      };
      const prefix = prefixMap[state] || prefixMap.off;
      const resolveUrl = (p) => (typeof rawApi?.runtime?.getURL === 'function' ? rawApi.runtime.getURL(p) : p);
      try {
        await action.setBadgeText?.({ text: '' });
        await action.setIcon?.({
          path: {
            16: resolveUrl(`${prefix}-16.png`),
            32: resolveUrl(`${prefix}-32.png`),
            48: resolveUrl(`${prefix}-48.png`),
          },
        });
        if (title) {
          await action.setTitle?.({ title });
        }
      } catch {
        /* ignore icon update errors on teardown */
      }
    },

    async isAllowedIncognito() {
      const fn = rawApi?.extension?.isAllowedIncognitoAccess;
      if (typeof fn !== 'function') return null;
      return new Promise((resolve) => {
        try {
          const maybePromise = fn.call(rawApi.extension, (allowed) => resolve(Boolean(allowed)));
          if (maybePromise && typeof maybePromise.then === 'function') {
            maybePromise.then((v) => resolve(Boolean(v)), () => resolve(null));
          }
        } catch {
          resolve(null);
        }
      });
    },

    async cleanSiteDataForUrl(urlStr, tabId = null) {
      let parsed;
      try {
        parsed = new URL(urlStr);
      } catch {
        throw new Error('Cannot clear site data for this page.');
      }
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        throw new Error('Only HTTP/HTTPS websites can be cleared.');
      }
      const bd = rawApi?.browsingData;
      if (bd?.remove) {
        const fullTypes = {
          cache: true,
          cookies: true,
          indexedDB: true,
          localStorage: true,
          serviceWorkers: true,
          cacheStorage: true,
        };
        try {
          await bd.remove({ origins: [parsed.origin] }, fullTypes);
        } catch {
          try {
            // Fallback for Firefox / older builds where cacheStorage/origins options differ
            await bd.remove(
              { hostnames: [parsed.hostname] },
              { cache: true, cookies: true, indexedDB: true, localStorage: true, serviceWorkers: true },
            );
          } catch {
            /* keep going so tab reload always executes */
          }
        }
      }
      let targetTabId = tabId;
      if (!targetTabId && typeof rawApi?.tabs?.query === 'function') {
        try {
          const activeTabs = await rawApi.tabs.query({ active: true, lastFocusedWindow: true });
          targetTabId = activeTabs?.[0]?.id ?? null;
        } catch {
          /* ignore query errors */
        }
      }
      if (targetTabId && typeof rawApi?.tabs?.reload === 'function') {
        await rawApi.tabs.reload(targetTabId, { bypassCache: true });
      }
      return { origin: parsed.origin, host: parsed.hostname };
    },

    async countOpenTunnelTabs({ mode, domains, bypassDomains = [] }) {
      const queryFn = rawApi?.tabs?.query;
      if (typeof queryFn !== 'function') return 0;
      try {
        const tabs = await queryFn.call(rawApi.tabs, {});
        if (!Array.isArray(tabs)) return 0;
        let count = 0;
        for (const tab of tabs) {
          const url = tab?.url || '';
          if (!/^https?:\/\//i.test(url)) continue;
          const host = extractHostname(url);
          if (host && shouldRouteHost(host, mode, domains, bypassDomains)) count += 1;
        }
        return count;
      } catch {
        return 0;
      }
    },

    async reloadOpenTunnelTabs({ mode, domains, bypassDomains = [] }) {
      const queryFn = rawApi?.tabs?.query;
      const reloadFn = rawApi?.tabs?.reload;
      if (typeof queryFn !== 'function' || typeof reloadFn !== 'function') return 0;
      let reloaded = 0;
      try {
        const tabs = await queryFn.call(rawApi.tabs, {});
        if (!Array.isArray(tabs)) return 0;
        const matchingTabs = tabs.filter((tab) => {
          const url = tab?.url || '';
          if (!tab?.id || !/^https?:\/\//i.test(url)) return false;
          const host = extractHostname(url);
          return Boolean(host && shouldRouteHost(host, mode, domains, bypassDomains));
        });
        const results = await Promise.allSettled(
          matchingTabs.map((tab) => reloadFn.call(rawApi.tabs, tab.id, { bypassCache: true })),
        );
        reloaded = results.filter((r) => r.status === 'fulfilled').length;
      } catch {
        /* ignore query errors */
      }
      return reloaded;
    },

    async inspectWebRtcRuntime({ mode, domains, bypassDomains = [] } = {}) {
      let policyValue = null;
      let levelOfControl = null;
      try {
        const cur = await rawApi?.privacy?.network?.webRTCIPHandlingPolicy?.get?.({});
        if (cur) {
          policyValue = cur.value || null;
          levelOfControl = cur.levelOfControl || null;
        }
      } catch {
        /* ignore unsupported privacy read */
      }

      let scriptRegistered = null;
      try {
        const list = await rawApi?.scripting?.getRegisteredContentScripts?.({ ids: [SHIELD_SCRIPT_ID] });
        if (Array.isArray(list)) {
          scriptRegistered = list.some((s) => s.id === SHIELD_SCRIPT_ID);
        }
      } catch {
        /* ignore */
      }

      let webTabProbe = null;
      const queryFn = rawApi?.tabs?.query;
      const execFn = rawApi?.scripting?.executeScript;
      if (typeof queryFn === 'function' && typeof execFn === 'function') {
        try {
          const tabs = await queryFn.call(rawApi.tabs, {});
          const candidateTabs = (Array.isArray(tabs) ? tabs : []).filter((t) => {
            if (t?.discarded) return false;
            const url = t?.url || '';
            if (!/^https?:\/\//i.test(url)) return false;
            const host = extractHostname(url);
            return Boolean(host && shouldRouteHost(host, mode, domains, bypassDomains));
          });
          candidateTabs.sort((a, b) => Number(Boolean(b.active)) - Number(Boolean(a.active)));
          const targetTab = candidateTabs[0];
          if (targetTab?.id != null) {
            const results = await execFn.call(rawApi.scripting, {
              target: { tabId: targetTab.id },
              world: 'MAIN',
              func: async () => {
                if (typeof RTCPeerConnection !== 'function') {
                  return { tested: true, count: 0, shieldFlag: Boolean(globalThis.__perrouteLocationShieldActive) };
                }
                const seen = [];
                const pc = new RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] });
                pc.createDataChannel('probe');
                pc.onicecandidate = (ev) => {
                  if (ev?.candidate?.candidate) seen.push(ev.candidate.candidate);
                };
                try {
                  const offer = await pc.createOffer();
                  await pc.setLocalDescription(offer);
                  await new Promise((r) => setTimeout(r, 650));
                } catch {
                  /* ignore */
                } finally {
                  pc.close();
                }
                return {
                  tested: true,
                  count: seen.length,
                  shieldFlag: Boolean(globalThis.__perrouteLocationShieldActive),
                };
              },
            });
            if (results?.[0]?.result) {
              webTabProbe = results[0].result;
            }
          }
        } catch {
          /* tab closed or restricted host */
        }
      }

      return { policyValue, levelOfControl, scriptRegistered, webTabProbe };
    },
  };
}
