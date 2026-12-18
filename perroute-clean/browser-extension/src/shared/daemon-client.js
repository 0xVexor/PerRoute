// Authenticated HTTP+JSON client for the browser-only helper (127.0.0.1:<port>)
// plus zero-config Native Messaging pairing when registered.

export const NATIVE_HOST_NAME = 'perroute.browser.host';

export class DaemonClient {
  constructor({ controlPort = 17999, token = '', fetchImpl = null } = {}) {
    this.controlPort = Number(controlPort) || 17999;
    this.token = typeof token === 'string' ? token.trim() : '';
    this.fetchImpl = typeof fetchImpl === 'function'
      ? fetchImpl
      : (...args) => globalThis.fetch(...args);
  }

  configure({ controlPort, token }) {
    if (controlPort) this.controlPort = Number(controlPort) || 17999;
    if (typeof token === 'string') this.token = token.trim();
  }

  baseUrl() {
    return `http://127.0.0.1:${this.controlPort}`;
  }

  async request(method, path, body) {
    if (this.controlPort !== 17999) throw new Error('Use the dedicated browser helper on port 17999.');
    if (!this.token) {
      throw new Error('Daemon token is not configured. Run `perroute-cli browser-token` or use Auto-Pair.');
    }
    const headers = {
      'X-PerRoute-Token': this.token,
    };
    const init = { method, headers };
    if (body !== undefined) {
      headers['Content-Type'] = 'application/json';
      init.body = JSON.stringify(body);
    }
    const res = await this.fetchImpl(`${this.baseUrl()}${path}`, init);
    const text = await res.text();
    let json = null;
    try {
      json = text ? JSON.parse(text) : {};
    } catch {
      json = { ok: false, error: text || `HTTP ${res.status}` };
    }
    if (!res.ok) {
      const err = new Error(json?.error || `Daemon HTTP ${res.status}`);
      err.httpStatus = res.status;
      throw err;
    }
    return json;
  }

  getStatus() {
    return this.request('GET', '/status');
  }

  connect() {
    return this.request('POST', '/connect', {});
  }

  disconnect() {
    return this.request('POST', '/disconnect', {});
  }

  leakAudit() {
    return this.request('POST', '/leak-audit', {});
  }

  setMode(mode) {
    return this.request('POST', '/mode', { mode });
  }

  selectServer(id) {
    return this.request('POST', '/servers/select', { id });
  }

  pingServers({ id = null, selectFastest = false } = {}) {
    const body = { selectFastest: Boolean(selectFastest) };
    if (id) body.id = id;
    return this.request('POST', '/servers/ping', body);
  }

  removeServer(id) {
    return this.request('POST', '/servers/remove', { id });
  }

  refreshSubscriptions(url = null) {
    return this.request('POST', '/subscriptions/refresh', url ? { url } : {});
  }

  updateSubscription(patch) {
    return this.request('POST', '/subscriptions/update', patch || {});
  }

  removeSubscription({ url, removeServers = true }) {
    return this.request('POST', '/subscriptions/remove', { url, removeServers });
  }

  importServers({ links, subscriptionUrl }) {
    return this.request('POST', '/servers/import', links ? { links } : { subscriptionUrl });
  }

  registerApp({ identifier, displayName, serverId }) {
    return this.request('POST', '/apps', { identifier, displayName, serverId });
  }

  launchCleanBrowser(target = 'browser') {
    return this.request('POST', '/launch', { target, cleanProfile: true });
  }

  relaunchBrowserShielded(target = 'browser') {
    return this.request('POST', '/apps/relaunch', { target, cleanProfile: false, relaunch: true });
  }
}

export async function tryPairViaNativeHost(extApi, { ensureDaemon = false } = {}) {
  const sendNative = extApi?.runtime?.sendNativeMessage;
  if (typeof sendNative !== 'function') {
    throw new Error('Native messaging API unavailable in this context.');
  }
  const msg = { action: ensureDaemon ? 'ensureDaemon' : 'pair' };
  const res = await new Promise((resolve, reject) => {
    try {
      const maybePromise = sendNative.call(extApi.runtime, NATIVE_HOST_NAME, msg, (reply) => {
        const lastErr = extApi.runtime?.lastError;
        if (lastErr) reject(new Error(lastErr.message || String(lastErr)));
        else resolve(reply);
      });
      if (maybePromise && typeof maybePromise.then === 'function') {
        maybePromise.then(resolve, reject);
      }
    } catch (e) {
      reject(e);
    }
  });
  if (!res?.ok || !res?.token) {
    throw new Error(res?.error || 'Native host did not return pairing token.');
  }
  return {
    controlPort: Number(res.controlPort) || 17999,
    socksPort: Number(res.socksPort) || 17990,
    httpPort: Number(res.httpPort) || 17991,
    token: String(res.token),
    cleanShutdown: Boolean(res.cleanShutdown),
  };
}
