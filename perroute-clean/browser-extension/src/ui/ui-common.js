// Shared RPC and DOM helpers for Popup & Options pages.

export const ext = globalThis.browser || globalThis.chrome;

export async function rpc(type, payload = {}) {
  const res = await ext.runtime.sendMessage({ type, ...payload });
  if (!res?.ok) {
    throw new Error(res?.error || 'Request failed');
  }
  return res.data;
}

export async function getActiveTab() {
  try {
    const tabs = await ext.tabs.query({ active: true, currentWindow: true });
    return tabs?.[0] ? { id: tabs[0].id ?? null, url: tabs[0].url || null } : { id: null, url: null };
  } catch {
    return { id: null, url: null };
  }
}

export async function getActiveTabUrl() {
  const t = await getActiveTab();
  return t.url;
}

export function cleanHostFromUrl(urlStr) {
  if (!urlStr) return null;
  try {
    const u = new URL(urlStr);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
    const h = u.hostname.toLowerCase();
    return h.startsWith('www.') ? h.slice(4) : h;
  } catch {
    return null;
  }
}

export function setButtonBusy(btn, busy, busyLabel = 'Working…') {
  if (!btn) return;
  if (busy) {
    if (!btn.dataset.busySaved) {
      btn._savedNodes = [...btn.childNodes];
      btn._savedClass = btn.className.replace(/\bis-loading\b/g, '').trim();
      btn._savedDisabled = btn.disabled;
      btn.dataset.busySaved = '1';
    }
    btn.disabled = true;
    btn.classList.add('is-loading');
    btn.setAttribute('aria-busy', 'true');
    btn.innerHTML = '';
    const sp = document.createElement('span');
    sp.className = 'btn-spinner';
    sp.setAttribute('aria-hidden', 'true');
    btn.appendChild(sp);
    if (busyLabel) {
      const lbl = document.createElement('span');
      lbl.textContent = busyLabel;
      btn.appendChild(lbl);
    }
  } else if (btn.dataset.busySaved) {
    btn.disabled = Boolean(btn._savedDisabled);
    if (btn._savedClass !== undefined) {
      btn.className = btn._savedClass;
    } else {
      btn.classList.remove('is-loading');
    }
    btn.removeAttribute('aria-busy');
    btn.innerHTML = '';
    for (const node of btn._savedNodes || []) {
      btn.appendChild(node);
    }
    delete btn.dataset.busySaved;
    delete btn._savedNodes;
    delete btn._savedClass;
    delete btn._savedDisabled;
  }
}

export function setStatusBtnState(btn, text, className, title) {
  if (!btn) return;
  if (title !== undefined) btn.title = title;
  if (btn.dataset.busySaved === '1') {
    btn._savedNodes = [document.createTextNode(text)];
    if (className !== undefined) btn._savedClass = className;
    btn._savedDisabled = false;
    return;
  }
  if (className !== undefined) btn.className = className;
  btn.disabled = false;
  btn.textContent = text;
}

export function formatBytes(bytes) {
  const n = Number(bytes);
  if (!Number.isFinite(n) || n < 0) return '0 B';
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let val = n / 1024;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val >= 100 ? Math.round(val) : val.toFixed(val >= 10 ? 1 : 2)} ${units[idx]}`;
}

export function formatRelativeSec(unixSec) {
  const sec = Number(unixSec);
  if (!Number.isFinite(sec) || sec <= 0) return 'Never synced';
  const diff = Math.max(0, Math.floor(Date.now() / 1000 - sec));
  if (diff < 60) return 'Just now';
  if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
  return `${Math.floor(diff / 86400)}d ago`;
}

export function formatExpirySec(unixSec) {
  const sec = Number(unixSec);
  if (!Number.isFinite(sec) || sec <= 0) return { label: 'No expiry', expired: false, urgent: false };
  const diff = sec - Math.floor(Date.now() / 1000);
  const dateStr = new Date(sec * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
  if (diff <= 0) return { label: `Expired · ${dateStr}`, expired: true, urgent: true };
  const days = Math.ceil(diff / 86400);
  if (days <= 3) return { label: `${days}d left · ${dateStr}`, expired: false, urgent: true };
  return { label: `${days}d left · ${dateStr}`, expired: false, urgent: false };
}

export function subscribeStateUpdates(onSnapshot) {
  let activePort = null;
  let reconnectTimer = null;

  const connectPort = () => {
    if (typeof ext?.runtime?.connect !== 'function') return;
    try {
      activePort = ext.runtime.connect({ name: 'perroute-ui' });
      activePort?.onMessage?.addListener?.((msg) => {
        if (msg?.type === 'perroute:stateUpdated' && msg.snapshot) {
          onSnapshot(msg.snapshot);
        }
      });
      activePort?.onDisconnect?.addListener?.(() => {
        activePort = null;
        if (!document.hidden && !reconnectTimer) {
          reconnectTimer = setTimeout(() => {
            reconnectTimer = null;
            connectPort();
          }, 400);
        }
      });
    } catch {
      /* ignore when runtime is tearing down */
    }
  };
  connectPort();

  try {
    ext?.storage?.onChanged?.addListener?.((_changes, area) => {
      if (area === 'local') {
        rpc('getSnapshot').then(onSnapshot).catch(() => {});
      }
    });
  } catch {
    /* ignore */
  }
  const resync = () => {
    if (!activePort) connectPort();
    rpc('getSnapshot').then(onSnapshot).catch(() => {});
  };
  window.addEventListener('focus', resync);
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') resync();
  });
}
