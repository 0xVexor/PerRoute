// Cross-browser MV3 background entry point (Chrome Service Worker & Firefox Event Page).
import { createBrowserAdapter } from './browser-adapter.js';
import { ExtensionController } from '../shared/controller.js';

const ext = globalThis.browser || globalThis.chrome;
const adapter = createBrowserAdapter(ext);
const controller = new ExtensionController(adapter, { autoAuditAfterConnect: true });
const uiPorts = new Set();

function broadcastSnapshot(snapshot) {
  for (const port of [...uiPorts]) {
    try {
      port.postMessage({ type: 'perroute:stateUpdated', snapshot });
    } catch {
      uiPorts.delete(port);
    }
  }
}

controller.onStateChange = broadcastSnapshot;

ext?.runtime?.onConnect?.addListener((port) => {
  if (port?.name !== 'perroute-ui') return;
  uiPorts.add(port);
  port.onDisconnect?.addListener(() => uiPorts.delete(port));
});

const ready = controller.init();

async function withController(fn) {
  await ready;
  return fn(controller);
}

function ensureWatchdogAlarm() {
  try {
    ext?.alarms?.create?.('perroute-watchdog', { periodInMinutes: 1 });
  } catch {
    /* ignore alarms unavailable */
  }
}

ext?.runtime?.onInstalled?.addListener(() => {
  ensureWatchdogAlarm();
  withController((c) => c.syncProtection()).catch(() => {});
});

ext?.runtime?.onStartup?.addListener(() => {
  ensureWatchdogAlarm();
  withController((c) => c.refreshDaemonStatus({ applySync: true })).catch(() => {});
});

ext?.alarms?.onAlarm?.addListener((alarm) => {
  if (alarm?.name === 'perroute-watchdog') {
    withController(async (c) => {
      await c.refreshDaemonStatus({ applySync: true });
      await c.maybeAutoRefreshSubscriptions();
    }).catch(() => {});
  }
});

ext?.commands?.onCommand?.addListener((command) => {
  withController(async (c) => {
    if (command === 'toggle-connection') {
      if (c.settings.wantProtected) await c.disconnect();
      else await c.connect();
    } else if (command === 'toggle-site') {
      const tabs = await ext?.tabs?.query?.({ active: true, currentWindow: true });
      const url = tabs?.[0]?.url;
      if (url) await c.toggleSiteForUrl(url);
    }
  }).catch(() => {});
});

ext?.runtime?.onMessage?.addListener((msg, _sender, sendResponse) => {
  const run = async () => {
    await ready;
    switch (msg?.type) {
      case 'getSnapshot':
        await controller.refreshDaemonStatus({ applySync: true });
        return { ok: true, data: controller.snapshot() };
      case 'connect':
        return { ok: true, data: await controller.connect() };
      case 'disconnect':
        return { ok: true, data: await controller.disconnect() };
      case 'leakAudit':
        return { ok: true, data: await controller.runLeakAudit() };
      case 'setMode':
        return { ok: true, data: await controller.setMode(msg.mode) };
      case 'addDomain':
        return { ok: true, data: await controller.addDomain(msg.domain) };
      case 'removeDomain':
        return { ok: true, data: await controller.removeDomain(msg.domain) };
      case 'addBypassDomain':
        return { ok: true, data: await controller.addBypassDomain(msg.domain) };
      case 'removeBypassDomain':
        return { ok: true, data: await controller.removeBypassDomain(msg.domain) };
      case 'applyPreset':
        return { ok: true, data: await controller.applyPresetDomains(msg.domains) };
      case 'toggleSiteUrl':
        return { ok: true, data: await controller.toggleSiteForUrl(msg.url) };
      case 'updateConfig':
        return { ok: true, data: await controller.updateConfig(msg.patch) };
      case 'resetSettings':
        return { ok: true, data: await controller.resetSettings() };
      case 'autoPair':
        return { ok: true, data: await controller.autoPair() };
      case 'wakeEngine':
        return { ok: true, data: await controller.wakeEngine() };
      case 'selectServer':
        return { ok: true, data: await controller.selectServer(msg.id) };
      case 'toggleFavoriteServer':
        return { ok: true, data: await controller.toggleFavoriteServer(msg.id) };
      case 'pingServers':
        return { ok: true, data: await controller.pingServers({ id: msg.id, selectFastest: msg.selectFastest }) };
      case 'removeServer':
        return { ok: true, data: await controller.removeServer(msg.id) };
      case 'refreshSubscriptions':
        return { ok: true, data: await controller.refreshSubscriptions(msg.url || null) };
      case 'updateSubscription':
        return { ok: true, data: await controller.updateSubscription(msg.patch) };
      case 'removeSubscription':
        return { ok: true, data: await controller.removeSubscription({ url: msg.url, removeServers: msg.removeServers }) };
      case 'exportRulesConfig':
        return { ok: true, data: controller.exportRulesConfig() };
      case 'importRulesConfig':
        return { ok: true, data: await controller.importRulesConfig(msg.jsonText) };
      case 'importServers':
        return { ok: true, data: await controller.importServers(msg.payload) };
      case 'cleanSiteAndReload':
        return { ok: true, data: await controller.cleanSiteAndReload(msg.url, msg.tabId) };
      case 'reloadTunnelTabs':
        return { ok: true, data: await controller.reloadTunnelTabs() };
      case 'launchCleanBrowser':
        return { ok: true, data: await controller.launchCleanBrowser(msg.target) };
      case 'relaunchBrowserShielded':
        return { ok: true, data: await controller.relaunchBrowserShielded(msg.target) };
      default:
        return { ok: false, error: `Unknown command: ${msg?.type}` };
    }
  };

  run()
    .then((res) => {
      if (res?.ok && msg?.type && msg.type !== 'getSnapshot') {
        broadcastSnapshot(controller.snapshot());
      }
      sendResponse(res);
    })
    .catch((err) => sendResponse({ ok: false, error: err?.message || String(err) }));
  return true; // keep channel open for async sendResponse in both Chrome & Firefox
});

ensureWatchdogAlarm();
