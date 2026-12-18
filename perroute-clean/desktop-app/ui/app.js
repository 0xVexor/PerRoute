(() => {
  const {
    COUNTRY_IATA,
    populateWorldMapSvg,
    updateHeroWorldMap,
    detectServerCountry,
    formatServerDisplay,
    makeFlagSvg,
    makeTrashSvg,
  } = window.PerRouteMap;

  const { GEO_PRESETS } = window.PerRouteGeo;

  const pendingNative = new Map();
  let nextReqId = 1;

  window.__perrouteNativeReply = (id, ok, status, text) => {
    const entry = pendingNative.get(id);
    if (!entry) return;
    pendingNative.delete(id);
    if (entry.timer) clearTimeout(entry.timer);
    if (!ok) {
      entry.reject(new Error(text || `Native bridge error (${status})`));
      return;
    }
    let parsed = {};
    try {
      parsed = text ? JSON.parse(text) : {};
    } catch {
      parsed = { ok: false, error: text };
    }
    if (status >= 400) {
      entry.reject(new Error(parsed.error || `HTTP ${status}`));
    } else {
      entry.resolve(parsed);
    }
  };

  // Strip ?token=... from address bar cleanly on HTTP /ui/ mode
  try {
    if (location.search.includes('token=')) {
      history.replaceState(null, '', location.pathname);
    }
  } catch {
    /* ignore */
  }

  function requestTimeoutForPath(path) {
    if (
      path === '/connect' ||
      path === '/disconnect' ||
      path === '/servers/ping' ||
      path === '/leak-audit' ||
      path === '/tun/install-helper' ||
      path === '/killswitch/lock' ||
      path === '/killswitch/disarm' ||
      path === '/mode' ||
      path === '/settings' ||
      String(path).startsWith('/subscriptions/')
    ) {
      return 60000;
    }
    return 20000;
  }

  async function api(method, path, body) {
    const timeoutMs = requestTimeoutForPath(path);
    const handler = window.webkit?.messageHandlers?.perroute;
    if (handler) {
      const id = nextReqId++;
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          if (!pendingNative.has(id)) return;
          pendingNative.delete(id);
          reject(new Error(`Request timed out (${path})`));
        }, timeoutMs);
        pendingNative.set(id, { resolve, reject, timer });
        handler.postMessage({
          id,
          method,
          path,
          body: body === undefined ? null : JSON.stringify(body),
        });
      });
    }

    const boot = window.__PERROUTE_BOOT__ || {};
    const port = boot.port || Number(localStorage.getItem('pr_port')) || 17899;
    const token = boot.token || localStorage.getItem('pr_token') || '';
    const headers = { 'X-PerRoute-Token': token };
    const init = { method, headers };
    if (typeof AbortSignal !== 'undefined' && typeof AbortSignal.timeout === 'function') {
      init.signal = AbortSignal.timeout(timeoutMs);
    }
    if (body !== undefined) {
      headers['Content-Type'] = 'application/json';
      init.body = JSON.stringify(body);
    }
    const origin = /^https?:/i.test(location.origin) ? location.origin : `http://127.0.0.1:${port}`;
    const res = await fetch(`${origin}${path}`, init);
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    return data;
  }

  const $ = (id) => document.getElementById(id);

  const FAV_KEY = 'perroute_desktop_favs_v1';
  function loadFavorites() {
    try {
      const arr = JSON.parse(localStorage.getItem(FAV_KEY) || '[]');
      return new Set(Array.isArray(arr) ? arr : []);
    } catch {
      return new Set();
    }
  }
  function saveFavorites(set) {
    try {
      localStorage.setItem(FAV_KEY, JSON.stringify([...set]));
    } catch {
      /* ignore */
    }
  }

  const state = {
    status: null,
    apps: [],
    appsVersion: 0,
    lastOvSig: '',
    lastAppsSig: '',
    favs: loadFavorites(),
    favOnly: false,
    appCategory: 'all',
    currentPage: 'overview',
    connectedAtMs: null,
    prevRouteKey: { value: '' },
    pingBusy: false,
    connectBusy: false,
    busyAction: 'connecting',
    pendingMainServerId: null,
    connectStartSeq: 0,
    connectStartedAt: 0,
    connectWatchdogTimer: null,
    lockBusy: false,
    appsDirty: false,
    settingsDirty: false,
    autoPingDone: false,
    powerSave: false,
    heroTimerId: null,
    connPollId: null,
    pingPollTimer: null,
    liveSplitReloadTimer: null,
    bootRetryCount: 0,
    statusEpoch: 0,
  };

  function clearPingBusyUi() {
    if (state.pingPollTimer) {
      clearTimeout(state.pingPollTimer);
      state.pingPollTimer = null;
    }
    state.pingBusy = false;
    setButtonBusy($('ovPingBtn'), false);
    setButtonBusy($('srvPingBtn'), false);
    setButtonBusy($('ovFastestBtn'), false);
    setButtonBusy($('srvFastestBtn'), false);
  }

  function syncHeroTimer() {
    const shouldRun = Boolean(
      state.status?.connected &&
        state.connectedAtMs &&
        state.currentPage === 'overview' &&
        !state.powerSave &&
        !document.hidden,
    );
    if (shouldRun && !state.heroTimerId) {
      $('heroTimer').textContent = formatDuration(Date.now() - state.connectedAtMs);
      state.heroTimerId = setInterval(() => {
        if (state.status?.connected && state.connectedAtMs) {
          $('heroTimer').textContent = formatDuration(Date.now() - state.connectedAtMs);
        }
      }, 1000);
    } else if (!shouldRun && state.heroTimerId) {
      clearInterval(state.heroTimerId);
      state.heroTimerId = null;
    }

    const shouldPollConn = Boolean(!state.powerSave && !document.hidden);
    if (shouldPollConn && !state.connPollId) {
      state.connPollId = setInterval(() => {
        if (!state.connectBusy && !state.lockBusy) refreshStatus();
      }, 10000);
    } else if (!shouldPollConn && state.connPollId) {
      clearInterval(state.connPollId);
      state.connPollId = null;
    }
  }

  function applyPowerSaveState() {
    const paused = Boolean(state.powerSave || document.hidden || state.currentPage !== 'overview');
    document.body.classList.toggle('power-save', paused);
    syncHeroTimer();
  }

  window.__perrouteSetPowerSave = (paused) => {
    state.powerSave = Boolean(paused);
    applyPowerSaveState();
  };
  document.addEventListener('visibilitychange', applyPowerSaveState);
  function isNetworkOffline(s = state.status) {
    return Boolean((s && s.networkOnline === false) || navigator.onLine === false);
  }

  window.addEventListener('online', () => {
    if (state.status?.connected) {
      api('POST', '/health-check', {}).then(renderStatus).catch(() => {});
    } else if (!state.connectBusy && !state.lockBusy) {
      refreshStatus();
    }
  });
  window.addEventListener('offline', () => {
    if (state.status && !state.connectBusy) {
      renderHeroAndTelemetry(state.status);
    }
    showToast('Internet connection lost — offline');
    if (state.status?.connected) {
      api('POST', '/health-check', {}).then(renderStatus).catch(() => {});
    } else if (!state.connectBusy && !state.lockBusy) {
      refreshStatus();
    }
  });

  function formatDuration(ms) {
    const sec = Math.max(0, Math.floor(ms / 1000));
    const h = String(Math.floor(sec / 3600)).padStart(2, '0');
    const m = String(Math.floor((sec % 3600) / 60)).padStart(2, '0');
    const s = String(sec % 60).padStart(2, '0');
    return `${h}:${m}:${s}`;
  }

  function formatBytes(bytes) {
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

  function formatRelativeSec(unixSec) {
    const sec = Number(unixSec);
    if (!Number.isFinite(sec) || sec <= 0) return 'Never synced';
    const diff = Math.max(0, Math.floor(Date.now() / 1000 - sec));
    if (diff < 60) return 'Just now';
    if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
    if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
    return `${Math.floor(diff / 86400)}d ago`;
  }

  function formatExpirySec(unixSec) {
    const sec = Number(unixSec);
    if (!Number.isFinite(sec) || sec <= 0) return { label: 'No expiry', expired: false, urgent: false };
    const diff = sec - Math.floor(Date.now() / 1000);
    const dateStr = new Date(sec * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
    if (diff <= 0) return { label: `Expired · ${dateStr}`, expired: true, urgent: true };
    const days = Math.ceil(diff / 86400);
    if (days <= 3) return { label: `${days}d left · ${dateStr}`, expired: false, urgent: true };
    return { label: `${days}d left · ${dateStr}`, expired: false, urgent: false };
  }

  let toastTimer = null;
  function showToast(msg) {
    const el = $('toastOut');
    el.textContent = msg;
    el.classList.remove('hidden');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.add('hidden'), 2800);
  }

  function setButtonBusy(btn, busy, busyLabel = 'Working…') {
    if (!btn) return;
    if (busy) {
      if (!btn.dataset.busySaved) {
        btn._savedHtml = btn.innerHTML;
        btn._savedClass = btn.className.replace(/\bis-loading\b/g, '').trim();
        btn._savedDisabled = btn.disabled;
        btn.dataset.busySaved = '1';
      }
      btn.disabled = true;
      btn.classList.add('is-loading');
      btn.innerHTML = `<span class="btn-spinner" aria-hidden="true"></span>${busyLabel ? `<span>${busyLabel}</span>` : ''}`;
    } else if (btn.dataset.busySaved) {
      btn.disabled = Boolean(btn._savedDisabled);
      if (btn._savedClass !== undefined) {
        btn.className = btn._savedClass;
      } else {
        btn.classList.remove('is-loading');
      }
      btn.innerHTML = btn._savedHtml || '';
      delete btn.dataset.busySaved;
      delete btn._savedHtml;
      delete btn._savedClass;
      delete btn._savedDisabled;
    }
  }

  function setStatusBtnState(btn, text, className, title) {
    if (!btn) return;
    if (title !== undefined) btn.title = title;
    if (btn.dataset.busySaved === '1') {
      btn._savedHtml = escapeHtml(text);
      if (className !== undefined) btn._savedClass = className;
      btn._savedDisabled = false;
      return;
    }
    if (className !== undefined) btn.className = className;
    btn.disabled = false;
    btn.textContent = text;
  }

  function makeSvgEl(pathD, extra = '') {
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '2');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    svg.setAttribute('class', 'lucide');
    svg.innerHTML = pathD + extra;
    return svg;
  }

  function formatLatency(ms) {
    if (ms === null || ms === undefined) return { text: '—', cls: '' };
    if (ms < 0) return { text: 'Timeout', cls: 'slow' };
    if (ms < 160) return { text: `${ms} ms`, cls: 'fast' };
    if (ms < 360) return { text: `${ms} ms`, cls: 'mid' };
    return { text: `${ms} ms`, cls: 'slow' };
  }

  const PAGE_META = {
    overview: ['Overview', 'Zero-leak desktop routing, per-app isolation & telemetry'],
    servers: ['Exit Servers', 'Latency-ranked proxy nodes, protocol parsing & multi-hop chaining'],
    subs: ['Subscriptions', 'Quota usage, expiration countdown, active status & sync controls'],
    apps: ['Split Apps & CLIs', 'Filter installed macOS/Windows apps & terminal CLIs through the shield'],
    audit: ['Desktop Leak Audit', 'Live Exit IP, DNS country match, IPv6 blackhole & TZ verification'],
    settings: ['Settings', 'Core zero-leak controls, fallback geo region & browser host sync'],
  };

  function navigateTo(page) {
    state.currentPage = page;
    document.querySelectorAll('aside .nav-btn').forEach((b) => {
      b.classList.toggle('selected', b.dataset.page === page);
    });
    const pages = {
      overview: $('pageOverview'),
      servers: $('pageServers'),
      subs: $('pageSubs'),
      apps: $('pageApps'),
      audit: $('pageAudit'),
      settings: $('pageSettings'),
    };
    for (const [key, node] of Object.entries(pages)) {
      node.classList.toggle('hidden', key !== page);
    }
    const [t, sub] = PAGE_META[page] || PAGE_META.overview;
    $('pageTitle').textContent = t;
    $('pageSubTitle').textContent = sub;
    applyPowerSaveState();
    if (page === 'overview') {
      renderAppsLists();
    } else if (page === 'apps') {
      if (state.apps.length === 0) {
        loadDiscoveredApps();
      } else {
        renderAppsLists();
      }
    }
  }

  function populateCountryDropdown() {
    const sel = $('fallbackCountry');
    const entries = Object.entries(GEO_PRESETS).sort((a, b) =>
      String(a[1].label).localeCompare(String(b[1].label)),
    );
    sel.innerHTML = '<option value="">Auto-detect from Exit IP (Recommended)</option>';
    for (const [code, meta] of entries) {
      const opt = document.createElement('option');
      opt.value = code;
      opt.textContent = `${meta.label} (${code}) · ${meta.timezone}`;
      sel.appendChild(opt);
    }
  }

  let dismissedBannerKey = '';

  function buildNoticeContent(titleText, detailText = '') {
    const icon = makeSvgEl(
      '<circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/>',
    );
    icon.classList.add('notice-icon');
    const copy = document.createElement('div');
    copy.className = 'notice-copy';
    const title = document.createElement('span');
    title.className = 'notice-title';
    title.textContent = titleText;
    copy.appendChild(title);
    if (detailText) {
      const detail = document.createElement('span');
      detail.className = 'notice-detail';
      detail.textContent = detailText;
      copy.appendChild(detail);
    }
    return { icon, copy };
  }

  function renderGlobalBanner(s) {
    const banner = $('globalBanner');
    banner.innerHTML = '';
    if (s?.connectingInProgress) {
      banner.className = 'notice hidden';
      return;
    }
    if (s?.killSwitchError) {
      banner.className = 'notice danger';
      const { icon, copy } = buildNoticeContent('Kill Switch could not apply the requested rules',
        'Check the network helper in Settings. Traffic may be blocked or unprotected.');
      banner.append(icon, copy);
      return;
    }
    const ksGlobalLocked = Boolean((!s?.connected && s?.killSwitchPfActive) || (s?.killSwitchTripped && s?.mode !== 'split'));
    const ksSplitLocked = Boolean(!s?.connected && !ksGlobalLocked && (s?.killSwitchSplitActive || (s?.killSwitchTripped && s?.mode === 'split')));
    if (ksGlobalLocked) {
      banner.className = 'notice danger';
      const { icon, copy } = buildNoticeContent(
        s?.killSwitchTripped ? 'Kill Switch Triggered' : 'Offline Lockdown Active',
        'Direct traffic is paused until you unlock or reconnect.',
      );
      const btnWrap = document.createElement('div');
      btnWrap.className = 'notice-actions';
      const disarmBtn = document.createElement('button');
      disarmBtn.className = 'btn-sm is-warn';
      disarmBtn.type = 'button';
      disarmBtn.textContent = 'Unlock Network';
      disarmBtn.onclick = async () => {
        setButtonBusy(disarmBtn, true, 'Unlocking…');
        try {
          renderStatus(await api('POST', '/killswitch/disarm', {}));
          showToast('Network unlocked — normal internet restored');
        } catch (err) {
          showToast(err.message);
        } finally {
          setButtonBusy(disarmBtn, false);
        }
      };
      const recBtn = document.createElement('button');
      recBtn.className = 'btn-sm is-lime';
      recBtn.type = 'button';
      recBtn.textContent = 'Reconnect';
      recBtn.onclick = async () => {
        setButtonBusy(recBtn, true, 'Connecting…');
        try {
          renderStatus(await api('POST', '/connect', {}));
          showToast('Tunnel reconnected cleanly');
        } catch (err) {
          showToast(err.message);
        } finally {
          setButtonBusy(recBtn, false);
        }
      };
      btnWrap.append(disarmBtn, recBtn);
      banner.append(icon, copy, btnWrap);
      return;
    }

    if (ksSplitLocked) {
      const appCount = (s?.apps || []).length;
      const key = `split-ks:${appCount}`;
      if (dismissedBannerKey !== key) {
        banner.className = 'notice warn';
        const { icon, copy } = buildNoticeContent(
          'Selected Apps Locked Offline',
          `${appCount} selected app${appCount === 1 ? '' : 's'} blocked from direct network — other apps stay direct.`,
        );
        const btnWrap = document.createElement('div');
        btnWrap.className = 'notice-actions';
        const unlockBtn = document.createElement('button');
        unlockBtn.className = 'btn-sm is-warn';
        unlockBtn.type = 'button';
        unlockBtn.textContent = 'Unlock Network';
        unlockBtn.onclick = async () => {
          setButtonBusy(unlockBtn, true, 'Unlocking…');
          try {
            renderStatus(await api('POST', '/killswitch/disarm', {}));
            showToast('Split apps unlocked');
          } catch (err) {
            showToast(err.message);
          } finally {
            setButtonBusy(unlockBtn, false);
          }
        };
        const closeBtn = document.createElement('button');
        closeBtn.className = 'notice-dismiss';
        closeBtn.type = 'button';
        closeBtn.title = 'Dismiss reminder';
        closeBtn.setAttribute('aria-label', 'Dismiss reminder');
        closeBtn.appendChild(makeSvgEl('<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>'));
        closeBtn.onclick = () => {
          dismissedBannerKey = key;
          banner.className = 'notice hidden';
        };
        btnWrap.append(unlockBtn, closeBtn);
        banner.append(icon, copy, btnWrap);
        return;
      }
      banner.className = 'notice hidden';
      return;
    }

    const findings = s?.findings || [];
    const upstreamDown = Boolean(s?.connected && s?.upstreamReachable === false);
    if (upstreamDown) {
      banner.className = 'notice danger';
      const { icon, copy } = buildNoticeContent(
        'No Internet',
        (s?.killSwitchPfActive || s?.killSwitchSplitActive)
          ? 'Kill Switch is holding traffic while the server is unreachable.'
          : 'Upstream VPN server is unreachable.',
      );
      const btnWrap = document.createElement('div');
      btnWrap.className = 'notice-actions';
      const retryBtn = document.createElement('button');
      retryBtn.className = 'btn-sm is-lime';
      retryBtn.type = 'button';
      retryBtn.textContent = 'Check Network';
      retryBtn.onclick = async () => {
        setButtonBusy(retryBtn, true, 'Checking…');
        try {
          renderStatus(await api('POST', '/health-check', {}));
        } finally {
          setButtonBusy(retryBtn, false);
        }
      };
      const discBtn = document.createElement('button');
      discBtn.className = 'btn-sm';
      discBtn.type = 'button';
      discBtn.textContent = 'Disconnect';
      discBtn.onclick = () => toggleConnection();
      btnWrap.append(retryBtn, discBtn);
      banner.append(icon, copy, btnWrap);
      return;
    }
    const preFinding = findings.find((f) => f.code === 'PRE_OPENED_APPS_NEED_RELAUNCH');
    const blockers = findings.filter((f) => f.severity === 'blocker');
    const nativeBlocker = blockers.find((f) => f.code === 'NATIVE_APP_NEEDS_TUN');
    const emptySplit = Boolean(s?.connected && s.mode === 'split' && (s.apps || []).length === 0);

    if (s?.connected && s.routesPending) {
      banner.className = 'notice warn';
      const { icon, copy } = buildNoticeContent('Routing changes pending', 'The previous rules are still running. Reconnect to apply your changes.');
      banner.append(icon, copy);
      return;
    }
    const needsTun = s?.connected && s.mode === 'split' && !emptySplit && !s.tunActive;
    if (s?.connected && (nativeBlocker || needsTun)) {
      banner.className = 'notice warn';
      const { icon, copy } = buildNoticeContent('Kernel TUN Needed', nativeBlocker?.message || 'Automatic app routing is off. Only apps using the local proxy will use this connection.');
      const btnWrap = document.createElement('div');
      btnWrap.className = 'notice-actions';
      if (s?.hasSingBox) {
        const tunBtn = document.createElement('button');
        tunBtn.className = 'btn-sm is-lime';
        tunBtn.type = 'button';
        tunBtn.textContent = 'Enable Kernel TUN';
        tunBtn.onclick = () => toggleOsTun(true);
        btnWrap.appendChild(tunBtn);
      }
      const globalBtn = document.createElement('button');
      globalBtn.className = 'btn-sm';
      globalBtn.type = 'button';
      globalBtn.textContent = 'Protect All Apps';
      globalBtn.onclick = () => setRoutingMode('global');
      btnWrap.appendChild(globalBtn);
      banner.append(icon, copy, btnWrap);
      return;
    }

    if (s?.connected && blockers.length > 0) {
      banner.className = 'notice danger';
      const { icon, copy } = buildNoticeContent('Protection Alert', blockers[0].message);
      const btn = document.createElement('button');
      btn.className = 'btn-sm is-danger';
      btn.type = 'button';
      btn.textContent = 'View Audit';
      btn.onclick = () => navigateTo('audit');
      banner.append(icon, copy, btn);
      return;
    }

    if (emptySplit) {
      banner.className = 'notice warn';
      const { icon, copy } = buildNoticeContent(
        'No Apps Selected',
        'Split mode is active with 0 apps — apps still use local network.',
      );
      const btnWrap = document.createElement('div');
      btnWrap.className = 'notice-actions';
      const globalBtn = document.createElement('button');
      globalBtn.className = 'btn-sm is-lime';
      globalBtn.type = 'button';
      globalBtn.textContent = 'Switch to All Apps';
      globalBtn.onclick = () => setRoutingMode('global');
      btnWrap.appendChild(globalBtn);
      if (s?.hasSingBox) {
        const tunBtn = document.createElement('button');
        tunBtn.className = 'btn-sm';
        tunBtn.type = 'button';
        tunBtn.textContent = 'Enable OS TUN';
        tunBtn.onclick = () => toggleOsTun(true);
        btnWrap.appendChild(tunBtn);
      }
      banner.append(icon, copy, btnWrap);
      return;
    }

    if (s?.connected && preFinding) {
      const appNames = String(preFinding.message || '').split(':').slice(1).join(':').trim();
      const bannerKey = `pre:${appNames}`;
      if (dismissedBannerKey === bannerKey) {
        banner.className = 'notice hidden';
        return;
      }
      banner.className = 'notice warn';
      const { icon, copy } = buildNoticeContent(
        'Open apps cached old timezone',
        appNames || preFinding.message,
      );
      const btnWrap = document.createElement('div');
      btnWrap.className = 'notice-actions';
      const relaunchAll = document.createElement('button');
      relaunchAll.className = 'btn-sm is-lime';
      relaunchAll.type = 'button';
      relaunchAll.textContent = 'Relaunch Shielded';
      relaunchAll.onclick = async () => {
        setButtonBusy(relaunchAll, true, 'Relaunching…');
        try {
          const res = await api('POST', '/apps/relaunch-selected', {});
          showToast(`Shielded ${res.launched ?? 0} app(s) cleanly`);
          await refreshStatus();
          await loadDiscoveredApps();
        } catch (err) {
          showToast(err.message);
        } finally {
          setButtonBusy(relaunchAll, false);
        }
      };
      const closeBtn = document.createElement('button');
      closeBtn.className = 'notice-dismiss';
      closeBtn.type = 'button';
      closeBtn.title = 'Dismiss reminder';
      closeBtn.setAttribute('aria-label', 'Dismiss reminder');
      closeBtn.appendChild(makeSvgEl('<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>'));
      closeBtn.onclick = () => {
        dismissedBannerKey = bannerKey;
        banner.className = 'notice hidden';
      };
      btnWrap.append(relaunchAll, closeBtn);
      banner.append(icon, copy, btnWrap);
      return;
    }

    const kernelWarn = findings.find((f) => f.code === 'KERNEL_TUN_RECOMMENDED');
    if (s?.connected && kernelWarn && s?.hasSingBox) {
      const bannerKey = 'tun:rec';
      if (dismissedBannerKey === bannerKey) {
        banner.className = 'notice hidden';
        return;
      }
      banner.className = 'notice warn';
      const { icon, copy } = buildNoticeContent('Kernel TUN Recommended', kernelWarn.message);
      const btnWrap = document.createElement('div');
      btnWrap.className = 'notice-actions';
      const tunBtn = document.createElement('button');
      tunBtn.className = 'btn-sm is-lime';
      tunBtn.type = 'button';
      tunBtn.textContent = 'Enable Kernel TUN';
      tunBtn.onclick = () => toggleOsTun(true);
      const closeBtn = document.createElement('button');
      closeBtn.className = 'notice-dismiss';
      closeBtn.type = 'button';
      closeBtn.title = 'Dismiss reminder';
      closeBtn.setAttribute('aria-label', 'Dismiss reminder');
      closeBtn.appendChild(makeSvgEl('<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>'));
      closeBtn.onclick = () => {
        dismissedBannerKey = bannerKey;
        banner.className = 'notice hidden';
      };
      btnWrap.append(tunBtn, closeBtn);
      banner.append(icon, copy, btnWrap);
      return;
    }

    if (!s?.connected) dismissedBannerKey = '';
    banner.className = 'notice hidden';
  }

  function renderHeroAndTelemetry(s) {
    const connected = Boolean(s.connected);
    const offline = isNetworkOffline(s);
    const upstreamDown = Boolean(connected && (s.upstreamReachable === false || s.networkOnline === false));
    const emptySplit = Boolean(connected && s.mode === 'split' && (s.apps || []).length === 0);
    const protectedOk = Boolean(s.protected) && !s.killSwitchError && !emptySplit && !upstreamDown;
    const servers = s.servers || [];
    const mainSrv = servers.find((x) => x.id === s.mainServerId) || servers[0] || null;
    const isGlobal = s.mode === 'global';
    const holdingTraffic = s.killSwitchPfActive || s.killSwitchSplitActive || s.killSwitchTripped;

    if (connected && !state.connectedAtMs) {
      state.connectedAtMs = Date.now();
    } else if (!connected) {
      state.connectedAtMs = null;
    }

    if ($('headerStatusText')) {
      $('headerStatusText').textContent = 'created by vexor';
    }
    $('navModeBadge').textContent = isGlobal ? 'GLOBAL' : 'SPLIT';
    $('navServerCount').textContent = String(servers.length);
    $('navSubCount').textContent = String((s.subscriptions || []).length);

    const sideCard = $('sideConnPill');
    sideCard.classList.toggle('is-on', connected && protectedOk);
    const lockedOffline = !connected && holdingTraffic && !s.killSwitchError;
    const lockLabel = s.killSwitchPfActive ? 'All apps blocked' : 'Selected apps blocked';
    if (lockedOffline) {
      $('sideConnTitle').textContent = lockLabel;
      $('sideConnSub').textContent = 'Kill Switch active';
    } else if (!connected && offline) {
      $('sideConnTitle').textContent = 'Offline · No Internet';
      $('sideConnSub').textContent = 'Reconnect Wi-Fi or Ethernet';
    } else if (!connected) {
      $('sideConnTitle').textContent = 'Not protected';
      $('sideConnSub').textContent = `${servers.length} server(s) · Standby`;
    } else if (upstreamDown) {
      $('sideConnTitle').textContent = holdingTraffic ? 'No Internet · Locked' : 'Tunnel unreachable';
      $('sideConnSub').textContent = holdingTraffic ? 'Kill Switch holding traffic' : 'Tunnel unreachable';
    } else if (emptySplit) {
      $('sideConnTitle').textContent = '0 Apps Selected';
      $('sideConnSub').textContent = 'Desktop apps direct — pick Global or Split';
    } else if (protectedOk) {
      $('sideConnTitle').textContent = `Protected · ${s.geo?.country || 'Exit'}`;
      $('sideConnSub').textContent = s.exitIp || `SOCKS5h :${s.socksPort}`;
    } else {
      $('sideConnTitle').textContent = 'Connected · Review Audit';
      $('sideConnSub').textContent = 'Findings detected';
    }

    const hero = $('heroSection');
    const switchBtn = $('heroSwitch');
    switchBtn.disabled = Boolean(s.disconnecting || (state.connectBusy && state.busyAction === 'disconnecting'));
    switchBtn.setAttribute('aria-checked', String(connected || (state.connectBusy && state.busyAction !== 'disconnecting')));
    switchBtn.classList.toggle('is-busy', state.connectBusy || s.connectingInProgress);
    $('heroSpinner').classList.toggle('hidden', !state.connectBusy && !s.connectingInProgress);
    $('heroLiveDot').classList.toggle('hidden', state.connectBusy || s.connectingInProgress);

    if (state.connectBusy || s.connectingInProgress) {
      const act = s.disconnecting ? 'disconnecting' : (state.connectBusy && state.busyAction) || 'connecting';
      $('heroStatusChip').textContent = act === 'disconnecting'
        ? 'DISCONNECTING'
        : (act === 'switching' ? 'SWITCHING' : 'CONNECTING');
      $('heroStatusLabel').textContent = act === 'disconnecting'
        ? 'Restoring host…'
        : (act === 'switching' ? 'Applying zero-leak route…' : 'Starting Zero-Leak Shield…');
      $('heroSubStatus').textContent = 'Verifying tunnel IP & DNS isolation';
    } else if (s.killSwitchError) {
      $('heroStatusChip').textContent = 'CHECK SETTINGS';
      $('heroStatusLabel').textContent = 'Kill Switch error';
      $('heroSubStatus').textContent = 'Network rules could not be confirmed';
    } else if (lockedOffline) {
      $('heroStatusChip').textContent = 'LOCKED';
      $('heroStatusLabel').textContent = lockLabel;
      $('heroSubStatus').textContent = s.killSwitchPfActive ? 'Reconnect or turn off Kill Switch' : 'Other apps stay direct';
    } else if (!connected && offline) {
      $('heroStatusChip').textContent = 'OFFLINE';
      $('heroStatusLabel').textContent = 'No internet connection';
      $('heroSubStatus').textContent = 'Reconnect Wi-Fi or Ethernet to connect Shield';
    } else if (!connected) {
      $('heroStatusChip').textContent = 'STANDBY';
      $('heroStatusLabel').textContent = 'Not protected';
      $('heroSubStatus').textContent = `${isGlobal ? 'Global Strict' : 'Split Per-App'} · ${s.engine}${s.tunEnabled ? ' + TUN' : ''}`;
    } else if (upstreamDown) {
      $('heroStatusChip').textContent = holdingTraffic ? 'OFFLINE · LOCKED' : 'OFFLINE';
      $('heroStatusLabel').textContent = holdingTraffic ? 'No internet — tunnel locked' : 'Tunnel unreachable';
      $('heroSubStatus').textContent = holdingTraffic
        ? 'Fail-closed Kill Switch active · Waiting for network'
        : 'Upstream server unreachable';
    } else if (emptySplit) {
      $('heroStatusChip').textContent = '0 APPS SHIELDED';
      $('heroStatusLabel').textContent = 'Desktop apps bypassed';
      $('heroSubStatus').textContent = 'Switch to Global Strict or select apps in Split Apps';
    } else if (protectedOk) {
      $('heroStatusChip').textContent = 'SHIELDED';
      $('heroStatusLabel').textContent = `Protected via ${s.geo?.country || 'Exit'}`;
      $('heroSubStatus').textContent = `${s.geo?.timezone || 'UTC'} · ${s.tunEnabled ? 'Kernel TUN + ' : ''}SOCKS5h :${s.socksPort}`;
    } else {
      $('heroStatusChip').textContent = 'REVIEW AUDIT';
      $('heroStatusLabel').textContent = 'Shield needs attention';
      $('heroSubStatus').textContent = 'Open Leak Audit to inspect blockers/warnings';
    }

    $('heroTimer').classList.toggle('hidden', !connected || state.connectBusy);
    if (connected && state.connectedAtMs) {
      $('heroTimer').textContent = formatDuration(Date.now() - state.connectedAtMs);
    }

    const disp = mainSrv ? formatServerDisplay(mainSrv, servers) : null;
    const chainSrv = s?.chainExitId ? servers.find((x) => x.id === s.chainExitId && x.id !== mainSrv?.id) : null;
    const chainDisp = chainSrv ? formatServerDisplay(chainSrv, servers) : null;
    const effectiveDisp = chainDisp || disp;
    const destCountry = (connected && s.geo?.country) || effectiveDisp?.countryCode || (mainSrv ? null : 'DE');
    $('heroDestCode').textContent = destCountry ? (COUNTRY_IATA[destCountry] || destCountry) : 'NODE';

    const flagEl = $('heroFlag');
    flagEl.innerHTML = '';
    flagEl.appendChild(makeFlagSvg(destCountry));
    if (mainSrv) {
      $('heroLocationName').textContent = chainDisp ? `${disp.title} → ${chainDisp.title}` : disp.title;
      $('heroLocationSub').textContent = chainDisp
        ? `Multi-hop · Exit ${chainSrv.server}`
        : `${disp.subtitle} · ${mainSrv.server}`;
      const lat = formatLatency(mainSrv.latencyMs);
      $('heroLatency').textContent = lat.text;
      $('heroLatencyPill').className = `lat-pill mono ${lat.cls}`;
    } else {
      $('heroLocationName').textContent = 'No exit server';
      $('heroLocationSub').textContent = 'Import a link or subscription to start';
      $('heroLatency').textContent = '—';
      $('heroLatencyPill').className = 'lat-pill mono';
    }

    updateHeroWorldMap({
      heroEl: hero,
      svgEl: $('heroWorldMap'),
      destTagEl: $('heroDestCode'),
      connected,
      reconnecting: state.connectBusy,
      hasError: connected && !protectedOk,
      destCountry,
      originCountry: s.directCountry || s.hostCountry || null,
      liveGeo: s.geo,
      prevKeyRef: state.prevRouteKey,
    });

    // Telemetry strip
    const exitValEl = $('telExitVal');
    const exitSubEl = $('telExitSub');
    const chainExitSrv = s.chainExitId
      ? (s.servers || []).find((x) => x.id === s.chainExitId && x.id !== s.mainServerId)
      : null;
    const originCC = s.directCountry || s.hostCountry || '';
    if (exitValEl) {
      exitValEl.textContent = s.killSwitchError ? 'Unknown' : lockedOffline ? lockLabel : connected
        ? (s.exitIp || 'Active tunnel')
        : offline
          ? 'Offline'
          : (originCC ? `Direct · ${originCC}` : 'Direct ISP');
    }
    if (exitSubEl) {
      if (connected && chainExitSrv) {
        const cdisp = formatServerDisplay(chainExitSrv, s.servers || []);
        exitSubEl.textContent = `${s.directIp ? `ISP: ${s.directIp} · ` : ''}Chain: ${cdisp.title}`;
      } else if (connected) {
        exitSubEl.textContent = s.directIp ? `ISP: ${s.directIp} · Single-hop` : 'Single-hop tunnel';
      } else if (lockedOffline || s.killSwitchError) {
        exitSubEl.textContent = 'Kill Switch';
      } else if (offline) {
        exitSubEl.textContent = originCC ? `Origin · ${originCC} · No internet` : 'No internet connection';
      } else {
        exitSubEl.textContent = s.directIp ? `Local ISP · ${s.directIp}` : 'Local network bypass';
      }
    }

    const findings = s.findings || [];
    const blockers = findings.filter((f) => f.severity === 'blocker');
    const warns = findings.filter((f) => f.severity === 'warning');
    const relaunchFinding = findings.find((f) => f.code === 'PRE_OPENED_APPS_NEED_RELAUNCH');
    const dot = $('navAuditDot');
    dot.className = 'nav-dot';
    const auditValEl = $('telAuditVal');
    const auditSubEl = $('telAuditSub');
    const ksQuickBtn = $('ovKillSwitchBtn');
    const guardBtn = $('ovGuardActionBtn');
    const pfLocked = Boolean(s.killSwitchPfActive || (s.killSwitchTripped && isGlobal));
    const splitKsLocked = Boolean(!connected && !pfLocked && s.killSwitchSplitActive);
    const anyLockedOffline = Boolean(s.killSwitchTripped || (!connected && pfLocked) || splitKsLocked);
    if (ksQuickBtn) {
      if (anyLockedOffline) {
        ksQuickBtn.dataset.action = 'disarm';
        setStatusBtnState(
          ksQuickBtn,
          'Unlock Network',
          'ov-action-pill is-warn',
          'Click to unlock and restore normal direct internet immediately',
        );
      } else if (s.killSwitch) {
        ksQuickBtn.dataset.action = 'toggle-ks-off';
        setStatusBtnState(
          ksQuickBtn,
          s.killSwitchError ? 'Kill Switch: Error' : 'Kill Switch: On',
          'ov-action-pill is-lime',
          s.mode === 'split'
            ? 'Drops selected apps if VPN fails (other apps stay direct) — click to turn Off'
            : 'Locks firewall if VPN fails — click to turn Off',
        );
      } else {
        ksQuickBtn.dataset.action = 'toggle-ks-on';
        setStatusBtnState(
          ksQuickBtn,
          'Kill Switch: Off',
          'ov-action-pill',
          s.mode === 'split'
            ? 'Turn On to protect selected split apps automatically if VPN drops'
            : 'Turn On to block direct traffic automatically if VPN drops',
        );
      }
    }
    if (auditValEl) auditValEl.className = 'ov-tile-val';
    if (guardBtn) {
      guardBtn.dataset.action = 'audit';
      setStatusBtnState(guardBtn, 'Run Leak Check', 'ov-action-pill');
    }
    if (!connected) {
      if (auditValEl) {
        auditValEl.textContent = anyLockedOffline ? 'Network Locked' : 'Ready to Shield';
        if (anyLockedOffline) auditValEl.classList.add('is-warn');
      }
      if (auditSubEl) {
        auditSubEl.textContent = pfLocked
          ? 'Direct traffic blocked until unlocked or reconnected'
          : splitKsLocked
            ? `${(s.apps || []).length} selected app(s) blocked · Other apps direct`
            : s.killSwitch
              ? 'Kill Switch armed on connect · TZ & WebRTC ready'
              : 'Timezone, DNS & WebRTC guard ready';
      }
    } else if (blockers.length > 0) {
      dot.classList.add('err');
      if (auditValEl) {
        auditValEl.textContent = blockers[0].code === 'NO_UPSTREAM_INTERNET'
          ? 'Connection Interrupted'
          : (blockers[0].code === 'TIMEZONE_MISMATCH' ? 'Timezone Mismatch' : 'Leak Blocked');
        auditValEl.classList.add('is-err');
      }
      if (auditSubEl) auditSubEl.textContent = blockers[0].message;
      if (guardBtn) {
        guardBtn.dataset.action = 'audit';
        guardBtn.textContent = 'Inspect Issue';
        guardBtn.classList.add('is-warn');
      }
    } else if (relaunchFinding) {
      dot.classList.add('warn');
      const cachedList = String(relaunchFinding.message || '').split(':').slice(1).join(':').trim();
      const cachedCount = cachedList ? cachedList.split(',').map((x) => x.trim()).filter(Boolean).length : 0;
      if (auditValEl) {
        auditValEl.textContent = cachedCount > 0 ? `${cachedCount} Open App${cachedCount > 1 ? 's' : ''} Need Relaunch` : 'Open Apps Cached TZ';
        auditValEl.classList.add('is-warn');
      }
      if (auditSubEl) {
        auditSubEl.textContent = cachedList ? `Restart to refresh TZ: ${cachedList}` : relaunchFinding.message;
      }
      if (guardBtn) {
        guardBtn.dataset.action = 'relaunch';
        guardBtn.textContent = 'Relaunch Shielded';
        guardBtn.classList.add('is-lime');
      }
    } else if (warns.length > 0) {
      dot.classList.add('warn');
      if (auditValEl) {
        auditValEl.textContent = 'Protected (1 Note)';
        auditValEl.classList.add('is-ok');
      }
      if (auditSubEl) auditSubEl.textContent = warns[0].message;
    } else {
      dot.classList.add('ok');
      if (auditValEl) {
        auditValEl.textContent = 'All Shields Active';
        auditValEl.classList.add('is-ok');
      }
      const shieldParts = [s.geo?.timezone || 'Protected'];
      if (s.hasSingBox && s.tunEnabled && !emptySplit) shieldParts.push('Kernel TUN');
      if (s.killSwitchPfActive || s.killSwitch) shieldParts.push('Kill Switch');
      if (auditSubEl) auditSubEl.textContent = shieldParts.join(' · ');
    }
  }

  function makeServerRow(srv, allServers, mainServerId) {
    const disp = formatServerDisplay(srv, allServers);
    const chosen = srv.id === mainServerId;
    const fav = state.favs.has(srv.id);
    const lat = formatLatency(srv.latencyMs);

    const row = document.createElement('div');
    row.className = `row item srv-row${chosen ? ' chosen' : ''}`;

    const mainBtn = document.createElement('button');
    mainBtn.className = 'srv-row-main';
    mainBtn.type = 'button';

    const flag = document.createElement('span');
    flag.className = 'flag-badge';
    flag.appendChild(makeFlagSvg(disp.countryCode));

    const meta = document.createElement('span');
    meta.className = 'srv-meta grow';
    const titleRow = document.createElement('span');
    titleRow.className = 'srv-title-row';
    const title = document.createElement('span');
    title.className = 'srv-title';
    title.textContent = disp.title;
    const protoRaw = String(srv.protocol || '').toUpperCase().replace('SHADOWSOCKS', 'SS');
    titleRow.appendChild(title);
    if (protoRaw) {
      const protoPill = document.createElement('span');
      protoPill.className = 'srv-proto-pill mono';
      protoPill.textContent = protoRaw;
      titleRow.appendChild(protoPill);
    }
    const cleanSub = disp.subtitle
      .split(' · ')
      .filter((p) => p && p.toUpperCase() !== protoRaw)
      .join(' · ');
    const sub = document.createElement('span');
    sub.className = 'srv-sub';
    sub.textContent = srv.server ? `${cleanSub ? `${cleanSub} · ` : ''}${srv.server}` : (cleanSub || disp.subtitle);
    meta.append(titleRow, sub);
    mainBtn.append(flag, meta);

    mainBtn.onclick = async () => {
      const targetId = srv.id;
      try {
        const wasConnected = Boolean(state.status?.connected);
        if (state.status) {
          state.status.mainServerId = targetId;
        }
        if (wasConnected || state.connectBusy) {
          await connectWithBusy(`Switched to ${disp.title}`, {
            loadApps: false,
            busyAction: 'switching',
            force: true,
            targetServerId: targetId,
            body: { mainServerId: targetId },
          });
        } else {
          renderStatus(await api('POST', '/servers/select', { id: targetId }));
          showToast(`Selected ${disp.title}`);
        }
      } catch (err) {
        showToast(err.message);
      }
    };

    const latPill = document.createElement('span');
    latPill.className = `lat-pill mono ${lat.cls}`;
    latPill.innerHTML = `<span class="lat-dot" aria-hidden="true"></span><span>${lat.text}</span>`;

    const starBtn = document.createElement('button');
    starBtn.className = `item-icon-btn${fav ? ' is-fav' : ''}`;
    starBtn.type = 'button';
    starBtn.title = fav ? 'Remove favorite' : 'Favorite';
    const starSvg = makeSvgEl('<polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>');
    if (fav) {
      starSvg.setAttribute('fill', 'var(--lime)');
      starSvg.setAttribute('stroke', 'var(--lime)');
    }
    starBtn.appendChild(starSvg);
    starBtn.onclick = (e) => {
      e.stopPropagation();
      if (state.favs.has(srv.id)) state.favs.delete(srv.id);
      else state.favs.add(srv.id);
      saveFavorites(state.favs);
      renderServers(state.status);
    };

    const delBtn = document.createElement('button');
    delBtn.className = 'item-icon-btn';
    delBtn.type = 'button';
    delBtn.title = 'Remove server';
    delBtn.appendChild(makeTrashSvg());
    delBtn.onclick = async (e) => {
      e.stopPropagation();
      try {
        renderStatus(await api('POST', '/servers/remove', { id: srv.id }));
      } catch (err) {
        showToast(err.message);
      }
    };

    const radio = document.createElement('span');
    radio.className = `srv-radio${chosen ? ' active' : ''}`;
    if (chosen) {
      radio.appendChild(makeSvgEl('<polyline points="20 6 9 17 4 12"/>'));
    }

    row.append(mainBtn, latPill, starBtn, delBtn, radio);
    return row;
  }

  function renderServers(s) {
    if (!s) return;
    const servers = s.servers || [];
    const srvQuery = ($('srvSearch').value || '').trim().toLowerCase();

    const matchesQuery = (srv, q) => {
      if (!q) return true;
      const disp = formatServerDisplay(srv, servers);
      return `${srv.name} ${srv.server} ${srv.protocol} ${disp.title} ${disp.subtitle}`.toLowerCase().includes(q);
    };

    const srvList = $('srvList');
    srvList.innerHTML = '';
    const srvFiltered = servers.filter((x) => (!state.favOnly || state.favs.has(x.id)) && matchesQuery(x, srvQuery));
    srvFiltered.forEach((x) => srvList.appendChild(makeServerRow(x, servers, s.mainServerId)));
    $('srvNoServersMsg').classList.toggle('hidden', srvFiltered.length > 0);
    $('srvFavFilterBtn').classList.toggle('active', state.favOnly);

    // Chained exit dropdown
    const chainSel = $('chainExitSelect');
    const prevChain = s.chainExitId || '';
    chainSel.innerHTML = '<option value="">Direct single-hop (no chain)</option>';
    for (const srv of servers) {
      if (srv.id === s.mainServerId) continue;
      const disp = formatServerDisplay(srv, servers);
      const opt = document.createElement('option');
      opt.value = srv.id;
      opt.textContent = `${disp.title} · ${disp.subtitle}`;
      chainSel.appendChild(opt);
    }
    chainSel.value = prevChain;
  }

  function renderSubscriptions(s) {
    const subs = s?.subscriptionMeta || [];
    const list = $('subsList');
    list.innerHTML = '';
    $('subsEmptyState').classList.toggle('hidden', subs.length > 0);

    for (const meta of subs) {
      const card = document.createElement('article');
      card.className = `sub-card${meta.enabled === false ? ' is-paused' : ''}`;

      const host = (() => {
        try { return new URL(meta.url.replace(/^ssconf:\/\//i, 'https://')).hostname; } catch { return 'Subscription'; }
      })();
      const used = (meta.uploadBytes || 0) + (meta.downloadBytes || 0);
      const total = meta.totalBytes || 0;
      const pct = total > 0 ? Math.min(100, Math.round((used / total) * 100)) : 0;
      const exp = formatExpirySec(meta.expireAt);

      const head = document.createElement('div');
      head.className = 'sub-head';
      head.innerHTML = `
        <div class="sub-head-meta">
          <div class="sub-title-row">
            <span class="sub-title">${escapeHtml(meta.name || host)}</span>
            <span class="sub-status-pill ${meta.enabled === false ? 'paused' : 'active'}">${meta.enabled === false ? 'Paused' : 'Active'}</span>
          </div>
          <span class="sub-url mono">${escapeHtml(meta.url)}</span>
        </div>
        <div class="sub-node-chip mono">${meta.nodeCount || 0} nodes</div>
      `;

      const stats = document.createElement('div');
      stats.className = 'sub-stats';
      stats.innerHTML = `
        <div class="sub-quota-top">
          <span>Traffic ${total > 0 ? `${formatBytes(used)} / ${formatBytes(total)}` : (used > 0 ? `${formatBytes(used)} used` : 'Unlimited / Unreported')}</span>
          <span class="mono">${total > 0 ? `${pct}%` : ''}</span>
        </div>
        <div class="sub-bar-track"><div class="sub-bar-fill" style="width:${total > 0 ? pct : (meta.enabled === false ? 0 : 100)}%; opacity:${total > 0 ? 1 : 0.28};"></div></div>
        <div class="sub-meta-row">
          <span class="sub-meta-badge${exp.expired ? ' expired' : (exp.urgent ? ' urgent' : '')}">${escapeHtml(exp.label)}</span>
          <span class="sub-meta-badge">Synced ${escapeHtml(formatRelativeSec(meta.updatedAt))}</span>
          ${meta.lastError ? `<span class="sub-meta-badge expired">${escapeHtml(meta.lastError)}</span>` : ''}
        </div>
      `;

      const foot = document.createElement('div');
      foot.className = 'sub-foot';
      const syncBtn = document.createElement('button');
      syncBtn.className = 'btn-sm is-lime';
      syncBtn.type = 'button';
      syncBtn.textContent = 'Sync now';
      syncBtn.onclick = async () => {
        setButtonBusy(syncBtn, true, 'Syncing…');
        try {
          renderStatus(await api('POST', '/subscriptions/refresh', { url: meta.url }));
          showToast('Subscription synced');
        } catch (err) {
          showToast(err.message);
        } finally {
          setButtonBusy(syncBtn, false);
        }
      };

      const editBtn = document.createElement('button');
      editBtn.className = 'btn-sm';
      editBtn.type = 'button';
      editBtn.textContent = 'Edit';
      editBtn.onclick = () => openEditSubDialog(meta);

      const delBtn = document.createElement('button');
      delBtn.className = 'btn-sm is-danger';
      delBtn.type = 'button';
      delBtn.textContent = 'Remove';
      delBtn.onclick = () => openRemoveSubDialog(meta);

      foot.append(syncBtn, editBtn, delBtn);
      card.append(head, stats, foot);
      list.appendChild(card);
    }
  }

  function appCategoryLabel(cat) {
    if (cat === 'ai-desktop') return 'AI App';
    if (cat === 'ai-cli') return 'CLI';
    if (cat === 'browser') return 'Browser';
    if (cat === 'developer') return 'Dev';
    if (cat === 'messenger') return 'Messenger';
    return 'App';
  }

  function makeAppIconBadge(app) {
    const wrap = document.createElement('span');
    wrap.className = `app-icon-wrap${app.selected ? ' vpn' : ''}`;
    const fallbackBadge = () => {
      wrap.innerHTML = '';
      if (app.category === 'ai-cli') {
        wrap.innerHTML = '<svg class="lucide" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/></svg>';
      } else {
        const span = document.createElement('span');
        span.className = 'srv-title';
        span.style.fontSize = '11px';
        span.textContent = (app.displayName || app.identifier || 'A').trim().slice(0, 2).toUpperCase();
        wrap.appendChild(span);
      }
    };
    const path = String(app.targetPath || '');
    const boot = window.__PERROUTE_BOOT__ || {};
    const port = boot.port || state.status?.controlPort || Number(localStorage.getItem('pr_port')) || 17899;
    const token = boot.token || localStorage.getItem('pr_token') || '';
    const hasNativeHost = Boolean(window.webkit?.messageHandlers?.perroute);
    if (path.toLowerCase().endsWith('.app') && (hasNativeHost || token)) {
      const img = document.createElement('img');
      img.className = 'app-icon-img';
      img.alt = '';
      img.loading = 'lazy';
      if (hasNativeHost) {
        img.src = `perroute-icon://app?path=${encodeURIComponent(path)}`;
      } else {
        const origin = /^https?:/i.test(location.origin) ? location.origin : `http://127.0.0.1:${port}`;
        img.src = `${origin}/apps/icon?path=${encodeURIComponent(path)}&token=${encodeURIComponent(token)}`;
      }
      img.onerror = fallbackBadge;
      wrap.appendChild(img);
    } else {
      fallbackBadge();
    }
    return wrap;
  }

  function makeAppRow(app, pane = 'available') {
    const isGlobal = state.status?.mode === 'global';
    const isTunnelPane = pane === 'tunnel';
    const isCompact = pane === 'compact';
    const row = document.createElement('div');
    row.className = `row item app-row-clean${app.selected && !isGlobal ? ' chosen' : ''}`;
    if (app.targetPath) row.title = app.targetPath;

    const badge = makeAppIconBadge({ ...app, selected: isGlobal || app.selected });

    const meta = document.createElement('div');
    meta.className = 'srv-meta grow';

    const titleLine = document.createElement('div');
    titleLine.className = 'app-badge-row';
    const titleSpan = document.createElement('span');
    titleSpan.className = 'srv-title';
    titleSpan.textContent = app.displayName;
    titleLine.appendChild(titleSpan);

    if (app.running) {
      const runTag = document.createElement('span');
      runTag.className = 'tag-mini running';
      runTag.textContent = 'Running';
      titleLine.appendChild(runTag);
    }

    const cat = appCategoryLabel(app.category);
    const sub = document.createElement('span');
    sub.className = 'srv-sub';
    if (isGlobal) {
      sub.textContent = app.running ? `${cat} · Via VPN (Relaunch for TZ)` : `${cat} · Via VPN`;
    } else if (isTunnelPane) {
      sub.textContent = app.running ? `${cat} · Running (relaunch to sync TZ)` : `${cat} · Protected via VPN`;
    } else {
      sub.textContent = app.selected ? `${cat} · Tunnelled` : `${cat} · Direct ISP`;
    }
    meta.append(titleLine, sub);

    if (isTunnelPane && !isGlobal) {
      row.className = 'item tunnel-card chosen';
      const topBar = document.createElement('div');
      topBar.className = 'tunnel-card-top';

      const removeBtn = document.createElement('button');
      removeBtn.className = 'tunnel-remove-btn';
      removeBtn.type = 'button';
      removeBtn.title = 'Move back to Direct';
      removeBtn.append(
        makeSvgEl('<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>'),
        document.createTextNode('Remove'),
      );
      removeBtn.onclick = async () => {
        try {
          if (state.status?.connected) state.appsDirty = true;
          renderStatus(await api('POST', '/apps/remove', { identifier: app.identifier }));
          await loadDiscoveredApps();
          scheduleLiveSplitReload();
        } catch (err) {
          showToast(err.message);
        }
      };

      topBar.append(badge, meta, removeBtn);
      row.appendChild(topBar);

      const savedApp = (state.status?.apps || []).find(
        (a) => a.identifier.toLowerCase() === app.identifier.toLowerCase(),
      );
      const hasMultiServer = (state.status?.servers || []).length > 1;
      const canLaunch = app.category !== 'ai-cli' && Boolean(state.status?.connected);

      if (hasMultiServer || canLaunch) {
        const ctrlBar = document.createElement('div');
        ctrlBar.className = 'tunnel-card-bar';

        if (hasMultiServer) {
          const srvSel = document.createElement('select');
          srvSel.className = 'tunnel-exit-sel';
          srvSel.title = 'Exit server for this app';
          srvSel.innerHTML = '<option value="">Exit: Main server (Auto)</option>';
          for (const srv of state.status.servers) {
            const opt = document.createElement('option');
            opt.value = srv.id;
            opt.textContent = `Exit: ${formatServerDisplay(srv, state.status.servers).title}`;
            srvSel.appendChild(opt);
          }
          srvSel.value = savedApp?.serverId || '';
          srvSel.onchange = async () => {
            try {
              if (state.status?.connected) state.appsDirty = true;
              renderStatus(await api('POST', '/apps', {
                identifier: app.identifier,
                displayName: app.displayName,
                serverId: srvSel.value || undefined,
              }));
              showToast(`Exit route updated for ${app.displayName}`);
              scheduleLiveSplitReload();
            } catch (err) {
              showToast(err.message);
            }
          };
          ctrlBar.appendChild(srvSel);
        } else {
          const spacer = document.createElement('span');
          spacer.className = 'srv-sub';
          spacer.textContent = 'Using main exit route';
          ctrlBar.appendChild(spacer);
        }

        if (canLaunch) {
          const launchBtn = document.createElement('button');
          launchBtn.className = `app-launch-btn${app.running ? ' is-lime' : ''}`;
          launchBtn.type = 'button';
          launchBtn.title = 'Start or restart this app inside the tunnel shield';
          launchBtn.append(
            makeSvgEl(
              app.running
                ? '<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>'
                : '<polygon points="6 3 20 12 6 21 6 3"/>',
            ),
            document.createTextNode(app.running ? 'Relaunch' : 'Launch'),
          );
          launchBtn.onclick = async () => {
            setButtonBusy(launchBtn, true, 'Launching…');
            try {
              const endpoint = app.running ? '/apps/relaunch' : '/launch';
              await api('POST', endpoint, {
                target: app.targetPath || app.identifier,
                relaunch: Boolean(app.running),
              });
              showToast(`Launched ${app.displayName} shielded`);
              await refreshStatus();
              await loadDiscoveredApps();
            } catch (err) {
              showToast(err.message);
            } finally {
              setButtonBusy(launchBtn, false);
            }
          };
          ctrlBar.appendChild(launchBtn);
        }

        row.appendChild(ctrlBar);
      }

      return row;
    }

    const actions = document.createElement('div');
    actions.className = 'app-actions';

    if (isGlobal) {
      const globalTag = document.createElement('span');
      globalTag.className = 'rule-chip vpn';
      globalTag.style.cursor = 'default';
      globalTag.textContent = 'All via VPN';
      actions.appendChild(globalTag);
      if (!isCompact && app.category !== 'ai-cli' && state.status?.connected && app.running) {
        const launchBtn = document.createElement('button');
        launchBtn.className = 'app-launch-btn';
        launchBtn.type = 'button';
        launchBtn.append(
          makeSvgEl('<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>'),
          document.createTextNode('Clean Relaunch'),
        );
        launchBtn.onclick = async () => {
          setButtonBusy(launchBtn, true, 'Launching…');
          try {
            await api('POST', '/apps/relaunch', { target: app.targetPath || app.identifier });
            showToast(`Launched ${app.displayName} shielded`);
            await refreshStatus();
            await loadDiscoveredApps();
          } catch (err) {
            showToast(err.message);
          } finally {
            setButtonBusy(launchBtn, false);
          }
        };
        actions.appendChild(launchBtn);
      }
      row.append(badge, meta, actions);
      return row;
    }

    const toggleBtn = document.createElement('button');
    const willRemove = isCompact && app.selected;
    toggleBtn.className = willRemove ? 'rule-chip vpn' : 'rule-chip';
    toggleBtn.type = 'button';
    if (isCompact) {
      toggleBtn.textContent = app.selected ? 'Tunnelled' : 'Direct';
    } else {
      toggleBtn.append(
        makeSvgEl('<line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>'),
        document.createTextNode('Tunnel'),
      );
    }
    toggleBtn.onclick = async () => {
      try {
        if (state.status?.connected) state.appsDirty = true;
        if (willRemove) {
          renderStatus(await api('POST', '/apps/remove', { identifier: app.identifier }));
        } else {
          renderStatus(await api('POST', '/apps', { identifier: app.identifier, displayName: app.displayName }));
        }
        await loadDiscoveredApps();
        scheduleLiveSplitReload();
      } catch (err) {
        showToast(err.message);
      }
    };
    actions.appendChild(toggleBtn);

    row.append(badge, meta, actions);
    return row;
  }

  function renderAppsLists() {
    const apps = state.apps || [];
    const isGlobal = state.status?.mode === 'global';
    const connected = Boolean(state.status?.connected);

    $('ovModeSplitBtn')?.classList.toggle('active', !isGlobal);
    $('ovModeGlobalBtn')?.classList.toggle('active', isGlobal);
    $('appsModeSplitBtn')?.classList.toggle('active', !isGlobal);
    $('appsModeGlobalBtn')?.classList.toggle('active', isGlobal);
    $('appsGlobalRelaunchBtn')?.classList.toggle('hidden', !isGlobal || !connected);

    $('splitWorkspace')?.classList.toggle('is-global', isGlobal);
    $('appsTunnelPane')?.classList.toggle('hidden', isGlobal);
    $('packAiBtn')?.classList.toggle('hidden', isGlobal);
    $('packBrowsersBtn')?.classList.toggle('hidden', isGlobal);
    if ($('appsAvailTitle')) {
      $('appsAvailTitle').textContent = isGlobal ? 'All apps & CLIs (via VPN)' : 'Available apps & CLIs';
    }

    const tunBtn = $('appsTunToggleBtn');
    if (tunBtn) {
      const tunOn = Boolean(state.status?.hasSingBox && state.status?.tunEnabled);
      tunBtn.disabled = !state.status?.hasSingBox;
      tunBtn.textContent = tunOn ? (state.status.tunActive ? 'OS TUN: Active' : 'OS TUN: Enabled') : (state.status?.hasSingBox ? 'OS TUN: Off' : 'OS TUN: N/A');
      tunBtn.classList.toggle('is-lime', tunOn);
    }

    const ovTunBtn = $('ovTunQuickBtn');
    if (ovTunBtn && state.status) {
      const tunOn = Boolean(state.status.hasSingBox && state.status.tunEnabled);
      ovTunBtn.disabled = !state.status.hasSingBox;
      ovTunBtn.textContent = tunOn ? (state.status.tunActive ? 'Kernel TUN: Active' : 'Kernel TUN: Enabled') : 'Enable Kernel TUN';
      ovTunBtn.classList.toggle('is-lime', tunOn);
    }

    const ovHint = $('ovModeHint');
    if (ovHint) {
      const selectedCount = apps.filter((a) => a.selected).length || (state.status?.apps || []).length;
      ovHint.textContent = isGlobal
        ? 'All macOS apps & browsers route via VPN'
        : `${selectedCount} app(s) selected for Split mode`;
    }

    $('appsModeHint').textContent = isGlobal
      ? 'Global Strict active — all installed apps and browsers enter your tunnel.'
      : 'Move apps between Direct (left) and Tunnelled queue (right), then Apply or Connect.';

    document.querySelectorAll('#appCatPills .app-cat-pill').forEach((p) => {
      p.classList.toggle('active', p.dataset.cat === state.appCategory);
    });

    const appsQ = ($('appsSearch').value || '').trim().toLowerCase();
    const appsSig = `${state.appsVersion}|${isGlobal}|${connected}|${state.appCategory}|${appsQ}`;
    if (state.currentPage !== 'apps' || appsSig === state.lastAppsSig) {
      const applyBtn = $('appsApplyLiveBtn');
      if (applyBtn) {
        applyBtn.classList.toggle('hidden', !connected || isGlobal || !state.appsDirty);
      }
      return;
    }
    state.lastAppsSig = appsSig;

    const tunnelled = apps.filter((a) => a.selected);
    const available = apps.filter((a) => {
      if (!isGlobal && a.selected) return false;
      if (state.appCategory === 'running' && !a.running) return false;
      if (!['all', 'running'].includes(state.appCategory) && a.category !== state.appCategory) {
        return false;
      }
      if (!appsQ) return true;
      return `${a.displayName} ${a.identifier} ${a.targetPath} ${a.category}`.toLowerCase().includes(appsQ);
    });

    $('appsAvailCount').textContent = isGlobal
      ? `${available.length} installed apps routed via ${state.status?.geo?.country || 'VPN'}`
      : (!connected && state.status?.killSwitchSplitActive)
        ? `${available.length} direct apps (${tunnelled.length} locked offline by Kill Switch)`
        : `${available.length} direct apps available`;
    $('appsTunnelCountBadge').textContent = String(tunnelled.length);
    $('appsTunnelSub').textContent = 'Isolated with exit IP, remote DNS & timezone lock';

    const applyBtn = $('appsApplyLiveBtn');
    if (applyBtn) {
      applyBtn.classList.toggle('hidden', !connected || isGlobal || !state.appsDirty);
    }

    const list = $('appsList');
    list.innerHTML = '';
    available.forEach((a) => list.appendChild(makeAppRow(a, 'available')));
    $('appsNoMsg').classList.toggle('hidden', available.length > 0);

    const tunList = $('appsTunnelList');
    tunList.innerHTML = '';
    tunnelled.forEach((a) => tunList.appendChild(makeAppRow(a, 'tunnel')));
    $('appsTunnelEmpty').classList.toggle('hidden', tunnelled.length > 0);
  }

  function renderAudit(s) {
    if (!s) return;
    const connected = Boolean(s.connected);
    const findings = s.findings || [];
    const blockers = findings.filter((f) => f.severity === 'blocker');
    const warns = findings.filter((f) => f.severity === 'warning');

    const badge = $('auditVerdictBadge');
    const card = $('auditVerdictCard');
    card.className = 'audit-hero-card';
    badge.className = 'audit-hero-badge';

    if (!connected) {
      badge.textContent = 'STANDBY';
      $('auditVerdictTitle').textContent = 'Connect to run Desktop Zero-Leak Gate';
      $('auditVerdictSub').textContent = 'Checks Exit IP vs Direct ISP IP, remote SOCKS5h DNS, IPv6 exposure, OS timezone sync, and pre-opened app cache.';
    } else if (blockers.length > 0) {
      card.classList.add('is-fail');
      badge.classList.add('FAIL');
      badge.textContent = 'BLOCKED';
      $('auditVerdictTitle').textContent = `${blockers.length} critical leak blocker detected`;
      $('auditVerdictSub').textContent = blockers[0].message;
    } else if (warns.length > 0) {
      card.classList.add('is-warn');
      badge.classList.add('WARN');
      badge.textContent = 'REVIEW';
      $('auditVerdictTitle').textContent = 'Tunnel active — action recommended';
      $('auditVerdictSub').textContent = warns[0].message;
    } else {
      card.classList.add('is-pass');
      badge.classList.add('PASS');
      badge.textContent = 'ZERO LEAK';
      $('auditVerdictTitle').textContent = 'All Desktop Leak Gate checks passed';
      $('auditVerdictSub').textContent = `Exit ${s.exitIp || '—'} · TZ ${s.geo?.timezone || 'UTC'} · Direct ISP hidden cleanly.`;
    }

    $('auditCompIpVal').textContent = s.exitIp ? `${s.exitIp}` : '—';
    $('auditCompIpSub').textContent = s.directIp ? `Direct ISP: ${s.directIp}` : 'Waiting for tunnel connect';
    $('auditCompDnsVal').textContent = connected ? `${s.geo?.country || 'Remote'} · DoH/SOCKS5h` : 'Standby';
    $('auditCompDnsSub').textContent = `IPv6 blackhole: ${s.blackholeIpv6 ? 'Active' : 'Off'} · QUIC: ${s.blockQuic ? 'Blocked' : 'Allowed'}`;
    $('auditCompIdVal').textContent = s.geo?.timezone || '—';
    $('auditCompIdSub').textContent = s.geo?.locale ? `Locale ${s.geo.locale} · ${s.mode === 'global' ? 'OS Global' : 'Scoped'}` : 'Startup cache clean';

    const list = $('selfTestScorecard');
    list.innerHTML = '';
    $('auditEmptyHint').classList.toggle('hidden', connected);
    if (connected) {
      const hasCode = (c) => findings.find((f) => f.code === c);
      const checks = [
        {
          name: 'Tunnel Exit Reachability',
          finding: hasCode('NO_TUNNEL_EXIT'),
          passDetail: `Verified exit IP ${s.exitIp || '—'} (${s.geo?.country || 'Unknown'})`,
        },
        {
          name: 'Real ISP IP Isolation',
          finding: hasCode('IP_LEAK_SAME_AS_DIRECT'),
          passDetail: s.directIp ? `Exit differs cleanly from direct ISP (${s.directIp})` : 'Direct IP unreachable outside tunnel',
        },
        {
          name: 'Remote DNS Country Match',
          finding: hasCode('DNS_COUNTRY_MISMATCH'),
          passDetail: `Resolver country matches ${s.geo?.country || 'exit'} (AsIs + socks5h)`,
        },
        {
          name: 'Direct IPv6 Leak Protection',
          finding: hasCode('IPV6_EXPOSED'),
          passDetail: 'No unproxied direct IPv6 reachability detected',
        },
        {
          name: 'Timezone & Locale Alignment',
          finding: hasCode('TIMEZONE_MISMATCH'),
          passDetail: `Active TZ ${s.geo?.timezone || 'UTC'} matches exit country`,
        },
        {
          name: 'Pre-Opened App Cache Audit',
          finding: hasCode('PRE_OPENED_APPS_NEED_RELAUNCH'),
          passDetail: 'No unshielded long-running sensitive apps holding stale TZ/DNS',
        },
        {
          name: 'macOS Kernel Lock (/etc/localtime + mDNS)',
          finding: hasCode('KERNEL_TUN_RECOMMENDED'),
          passDetail: s.tunEnabled
            ? 'Kernel TUN active: /etc/localtime, router DNS, UDP & IPv6 locked'
            : 'Active under Kernel TUN',
        },
        ...(hasCode('NATIVE_APP_NEEDS_TUN')
          ? [{
            name: 'Native App Kernel Capture',
            finding: hasCode('NATIVE_APP_NEEDS_TUN'),
            passDetail: 'All selected native apps routed through Kernel TUN / All Apps',
          }]
          : []),
      ];
      for (const item of checks) {
        const status = !item.finding ? 'PASS' : (item.finding.severity === 'blocker' ? 'FAIL' : 'WARN');
        const el = document.createElement('div');
        el.className = 'audit-item';
        el.innerHTML = `
          <div class="audit-top">
            <span class="audit-name">${escapeHtml(item.name)}</span>
            <span class="audit-pill ${status}">${status}</span>
          </div>
          <div class="audit-detail">${escapeHtml(item.finding ? item.finding.message : item.passDetail)}</div>
        `;
        list.appendChild(el);
      }
      const geoWarn = hasCode('GEO_DB_MISMATCH');
      if (geoWarn) {
        const el = document.createElement('div');
        el.className = 'audit-item';
        el.innerHTML = `
          <div class="audit-top">
            <span class="audit-name">GeoIP Reconciliation</span>
            <span class="audit-pill WARN">INFO</span>
          </div>
          <div class="audit-detail">${escapeHtml(geoWarn.message)}</div>
        `;
        list.appendChild(el);
      }
    }

    $('selfTestOut').textContent = JSON.stringify({
      connected: s.connected,
      protected: s.protected,
      mode: s.mode,
      engine: s.engine,
      exitIp: s.exitIp,
      directIp: s.directIp,
      geo: s.geo,
      findings: s.findings,
    }, null, 2);
  }

  function renderSettings(s) {
    if (!s) return;
    $('coreBadge').textContent = String(s.engine || 'xray').toUpperCase();
    const sbOpt = $('setEngine').querySelector('option[value="sing-box"]');
    if (sbOpt) {
      sbOpt.disabled = !s.hasSingBox;
      sbOpt.textContent = s.hasSingBox
        ? 'sing-box (SOCKS5h + HTTP + Kernel TUN)'
        : 'sing-box (not bundled — using Xray)';
    }
    $('chkKill').setAttribute('aria-checked', String(Boolean(s.killSwitch)));
    if (!state.settingsDirty) {
      $('setMode').value = s.mode === 'global' ? 'global' : 'split';
      $('setEngine').value = s.hasSingBox ? s.engine : 'xray';
      $('chkTun').setAttribute('aria-checked', String(Boolean(s.hasSingBox && s.tunEnabled)));
      $('chkIpv6').setAttribute('aria-checked', String(Boolean(s.blackholeIpv6)));
      $('chkQuic').setAttribute('aria-checked', String(Boolean(s.blockQuic)));
      $('chkLan').setAttribute('aria-checked', String(Boolean(s.isolateLan)));
      $('chkAutoShield')?.setAttribute('aria-checked', String(s.autoShieldApps !== false));
      $('setSocksPort').value = s.socksPort || 17890;
      $('setHttpPort').value = s.httpPort || 17891;
      $('fallbackCountry').value = s.countryOverride || '';
    }
    $('chkTun').disabled = !s.hasSingBox;
    $('subChkTun').textContent = s.hasSingBox
      ? 'Transparent kernel socket & process_name capture'
      : 'Requires optional sing-box core binary alongside Egress';
    const ksBtn = $('killSwitchLockBtn');
    if (ksBtn) {
      const active = Boolean(s.killSwitch || s.killSwitchPfActive || s.killSwitchSplitActive);
      setStatusBtnState(ksBtn, active ? 'Turn Off' : 'Turn On',
        `btn-sm${active ? ' is-warn' : ''}`, 'Change Kill Switch for the current routing mode');
    }
    if ($('subChkKill')) {
      $('subChkKill').textContent = s.mode === 'split'
        ? 'When disconnected, block only selected apps. Other apps stay direct.'
        : 'When disconnected, block all apps, even after quitting Egress.';
    }
    if ($('subPfLock')) {
      $('subPfLock').textContent = s.killSwitchError ? 'Rules could not be applied'
        : !s.killSwitch ? 'All apps go direct when disconnected'
        : s.mode === 'global' ? 'All apps stay blocked after disconnect or quit'
        : (s.apps || []).length ? 'Selected apps stay blocked after disconnect or quit'
        : 'No apps selected. All apps go direct when disconnected.';
    }
    const helperBtn = $('installTunHelperBtn');
    if (helperBtn) {
      const ready = Boolean(s.tunHelperInstalled);
      setStatusBtnState(
        helperBtn,
        ready ? 'Authorized' : '1-Time Setup',
        `btn-sm${s.hasSingBox ? '' : ' hidden'}${ready ? ' is-lime' : ''}`,
      );
    }
  }

  function renderStatus(s, { fromPoll = false } = {}) {
    if (!s) return;
    if (!fromPoll && !state.connectBusy) state.statusEpoch += 1;
    state.status = s;
    $('daemonStatusPill').textContent = `Daemon OK · ${s.engine}`;
    $('daemonDot').style.background = 'var(--lime)';

    renderGlobalBanner(s);
    renderHeroAndTelemetry(s);
    syncHeroTimer();
    renderServers(s);
    renderSubscriptions(s);
    renderAppsLists();
    renderAudit(s);
    renderSettings(s);
  }

  async function refreshStatus() {
    const reqEpoch = state.statusEpoch;
    try {
      const s = await api('GET', '/status');
      state.bootRetryCount = 0;
      if (state.connectBusy || state.lockBusy || reqEpoch !== state.statusEpoch) {
        return;
      }
      renderStatus(s, { fromPoll: true });
      if (s.pingInProgress && !state.connectBusy) {
        state.autoPingDone = true;
        setButtonBusy($('ovPingBtn'), true, 'Pinging…');
        setButtonBusy($('srvPingBtn'), true, 'Pinging…');
        if (!state.pingPollTimer) {
          state.pingPollTimer = setTimeout(() => {
            state.pingPollTimer = null;
            if (!state.connectBusy && !state.lockBusy) refreshStatus();
          }, 1500);
        }
      } else {
        if (!state.pingBusy || state.connectBusy) {
          clearPingBusyUi();
        }
        const hasAnyLat = (s.servers || []).some((x) => x.latencyMs !== null && x.latencyMs !== undefined);
        if (hasAnyLat) state.autoPingDone = true;
        if (!state.autoPingDone && !state.connectBusy && !isNetworkOffline(s) && !s.connected && (s.servers || []).length > 0) {
          state.autoPingDone = true;
          pingServers({ fastest: false, silent: true });
        }
      }
    } catch (err) {
      if (state.bootRetryCount < 12) {
        state.bootRetryCount += 1;
        setTimeout(refreshStatus, 350);
        return;
      }
      $('daemonStatusPill').textContent = `Daemon offline`;
      $('daemonDot').style.background = 'var(--coral)';
      showToast(err.message);
    }
  }

  async function loadDiscoveredApps() {
    try {
      const res = await api('GET', '/apps/discover');
      state.apps = res.apps || [];
      state.appsVersion += 1;
      renderAppsLists();
    } catch (err) {
      $('appsNoMsg').classList.remove('hidden');
      $('appsNoMsg').textContent = err.message;
    }
  }

  function beginConnectBusy(action, targetServerId = null) {
    clearTimeout(state.liveSplitReloadTimer);
    state.liveSplitReloadTimer = null;
    state.statusEpoch += 1;
    const reqEpoch = state.statusEpoch;
    state.connectBusy = true;
    state.busyAction = action;
    state.pendingMainServerId = targetServerId || (state.status?.mainServerId || null);
    state.connectStartSeq = Number(state.status?.stateSeq || 0);
    state.connectStartedAt = Date.now();
    clearPingBusyUi();
    if (state.connectWatchdogTimer) {
      clearInterval(state.connectWatchdogTimer);
    }
    state.connectWatchdogTimer = setInterval(async () => {
      if (!state.connectBusy || reqEpoch !== state.statusEpoch) {
        clearInterval(state.connectWatchdogTimer);
        state.connectWatchdogTimer = null;
        return;
      }
      if (Date.now() - state.connectStartedAt < 6000) return;
      try {
        const s = await api('GET', '/status');
        reconcileDaemonPush(s);
      } catch {
        /* wait for primary call or next poll */
      }
    }, 4500);
    if (state.status) renderHeroAndTelemetry(state.status);
    return reqEpoch;
  }

  function endConnectBusy(reqEpoch = null) {
    if (reqEpoch !== null && reqEpoch !== state.statusEpoch) return;
    state.connectBusy = false;
    state.pendingMainServerId = null;
    if (state.connectWatchdogTimer) {
      clearInterval(state.connectWatchdogTimer);
      state.connectWatchdogTimer = null;
    }
  }

  function reconcileDaemonPush(payload) {
    let s = payload;
    if (typeof payload === 'string') {
      try {
        s = JSON.parse(payload);
      } catch {
        return;
      }
    }
    if (!s || typeof s !== 'object' || s.connected === undefined) return;
    if (state.connectBusy) {
      const seq = Number(s.stateSeq || 0);
      const settledBySeq = seq > state.connectStartSeq && state.connectStartSeq > 0;
      const settledByServer = !state.pendingMainServerId || s.mainServerId === state.pendingMainServerId;
      const settledByState =
        !s.connectingInProgress
        && settledByServer
        && ((state.busyAction === 'connecting' && Boolean(s.connected))
          || (state.busyAction === 'switching' && Boolean(s.connected) && settledBySeq)
          || (state.busyAction === 'disconnecting' && !s.connected));
      if (s.connectingInProgress || !settledByServer || (!settledBySeq && !settledByState)) return;
      state.connectBusy = false;
      state.pendingMainServerId = null;
      if (state.connectWatchdogTimer) {
        clearInterval(state.connectWatchdogTimer);
        state.connectWatchdogTimer = null;
      }
      clearPingBusyUi();
      renderStatus(s);
      loadDiscoveredApps();
      return;
    }
    if (state.lockBusy) return;
    renderStatus(s, { fromPoll: true });
    if (!s.pingInProgress && !state.pingBusy) {
      clearPingBusyUi();
    }
  }

  async function connectWithBusy(
    toastMsg = '',
    { loadApps = true, busyAction = null, body = {}, force = false, targetServerId = null } = {},
  ) {
    if (state.lockBusy || (state.connectBusy && (!force || state.busyAction === 'disconnecting'))) return;
    const reqEpoch = beginConnectBusy(
      busyAction || (state.status?.connected ? 'switching' : 'connecting'),
      targetServerId || body?.mainServerId || null,
    );
    try {
      state.appsDirty = false;
      const res = await api('POST', '/connect', body);
      if (reqEpoch !== state.statusEpoch) return;
      endConnectBusy(reqEpoch);
      renderStatus(res);
      if (loadApps) await loadDiscoveredApps();
      if (toastMsg) showToast(toastMsg);
    } catch (err) {
      if (reqEpoch !== state.statusEpoch) return;
      showToast(err.message);
      endConnectBusy(reqEpoch);
      await refreshStatus();
    } finally {
      endConnectBusy(reqEpoch);
      if (reqEpoch === state.statusEpoch && state.status) renderHeroAndTelemetry(state.status);
    }
  }

  function scheduleLiveSplitReload() {
    if (!state.status?.connected || state.status?.mode !== 'split') return;
    if (state.liveSplitReloadTimer) clearTimeout(state.liveSplitReloadTimer);
    state.liveSplitReloadTimer = setTimeout(() => {
      state.liveSplitReloadTimer = null;
      if (!state.connectBusy && state.status?.connected && state.status?.mode === 'split') {
        connectWithBusy('Applied live split-tunnel rules', {
          loadApps: true,
          busyAction: 'switching',
          force: true,
          body: {},
        });
      }
    }, 380);
  }

  async function toggleConnection() {
    if (state.lockBusy || (state.connectBusy && state.busyAction === 'disconnecting')) return;
    const shouldDisconnect = Boolean(state.status?.connected || state.status?.connectingInProgress) || state.connectBusy;
    const reqEpoch = beginConnectBusy(shouldDisconnect ? 'disconnecting' : 'connecting');
    try {
      const path = shouldDisconnect ? '/disconnect' : '/connect';
      state.appsDirty = false;
      const res = await api('POST', path, {});
      if (reqEpoch !== state.statusEpoch) return;
      endConnectBusy(reqEpoch);
      renderStatus(res);
      await loadDiscoveredApps();
    } catch (err) {
      if (reqEpoch !== state.statusEpoch) return;
      showToast(err.message);
      endConnectBusy(reqEpoch);
      await refreshStatus();
    } finally {
      endConnectBusy(reqEpoch);
      if (reqEpoch === state.statusEpoch && state.status) renderHeroAndTelemetry(state.status);
    }
  }

  async function pingServers({ fastest = false, silent = false } = {}) {
    if (state.pingBusy || state.connectBusy) return;
    if (!state.status?.connected && isNetworkOffline(state.status)) {
      if (!silent) showToast('No internet connection — reconnect before pinging');
      return;
    }
    const reqEpoch = state.statusEpoch;
    state.pingBusy = true;
    setButtonBusy($('ovPingBtn'), true, 'Pinging…');
    setButtonBusy($('srvPingBtn'), true, 'Pinging…');
    setButtonBusy($('ovFastestBtn'), fastest, 'Finding…');
    setButtonBusy($('srvFastestBtn'), fastest, 'Finding…');
    try {
      const res = await api('POST', '/servers/ping', { selectFastest: fastest });
      if (state.connectBusy || reqEpoch !== state.statusEpoch) {
        return;
      }
      renderStatus(res, { fromPoll: !fastest });
      if (res.pingInProgress && !state.pingPollTimer) {
        state.pingPollTimer = setTimeout(() => {
          state.pingPollTimer = null;
          if (!state.connectBusy && !state.lockBusy) refreshStatus();
        }, 1500);
      }
      if (!silent && !res.pingInProgress) {
        showToast(fastest ? 'Fastest reachable server selected' : 'Latency probe updated');
      }
    } catch (err) {
      if (!silent && !state.connectBusy) showToast(err.message);
    } finally {
      state.pingBusy = false;
      setButtonBusy($('ovPingBtn'), false);
      setButtonBusy($('srvPingBtn'), false);
      setButtonBusy($('ovFastestBtn'), false);
      setButtonBusy($('srvFastestBtn'), false);
    }
  }

  function bindSwitch(btn) {
    btn.addEventListener('click', () => {
      if (btn.disabled) return;
      const next = btn.getAttribute('aria-checked') !== 'true';
      btn.setAttribute('aria-checked', String(next));
    });
  }

  function openEditSubDialog(meta) {
    $('editSubOrigUrl').value = meta.url;
    $('editSubName').value = meta.name || '';
    $('editSubUrl').value = meta.url;
    $('editSubEnabled').setAttribute('aria-checked', String(meta.enabled !== false));
    $('editSubAutoUpdate').setAttribute('aria-checked', String(meta.autoUpdate !== false));
    $('editSubRefreshNow').setAttribute('aria-checked', 'false');
    $('editSubDialog').showModal();
  }

  function openRemoveSubDialog(meta) {
    $('removeSubUrl').value = meta.url;
    $('removeSubPrompt').textContent = `Remove "${meta.name || meta.url}" from subscriptions?`;
    $('removeSubWithServers').setAttribute('aria-checked', 'true');
    $('removeSubDialog').showModal();
  }

  function openAddAppDialog() {
    const sel = $('addAppServer');
    sel.innerHTML = '<option value="">Use main exit server</option>';
    for (const srv of state.status?.servers || []) {
      const opt = document.createElement('option');
      opt.value = srv.id;
      opt.textContent = formatServerDisplay(srv, state.status.servers).title;
      sel.appendChild(opt);
    }
    $('addAppId').value = '';
    $('addAppName').value = '';
    $('addAppDialog').showModal();
  }

  function escapeHtml(str) {
    return String(str || '').replace(/[&<>"']/g, (c) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
    }[c]));
  }

  function renderHeroPopover() {
    const pop = $('heroServerPopover');
    if (!pop || pop.classList.contains('hidden')) return;
    const s = state.status || {};
    const q = ($('heroPopSearch').value || '').trim().toLowerCase();
    const list = $('heroPopList');
    list.innerHTML = '';
    const servers = (s.servers || []).filter((srv) => {
      if (!q) return true;
      const disp = formatServerDisplay(srv, s.servers);
      return `${disp.title} ${disp.subtitle} ${srv.server} ${srv.protocol}`.toLowerCase().includes(q);
    });
    if (servers.length === 0) {
      const emp = document.createElement('p');
      emp.className = 'empty-msg';
      emp.textContent = 'No servers found';
      list.appendChild(emp);
      return;
    }
    for (const srv of servers) {
      const disp = formatServerDisplay(srv, s.servers);
      const active = srv.id === s.mainServerId;
      const latInfo = formatLatency(srv.latencyMs);
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `row item srv-row${active ? ' chosen' : ''}`;

      const flag = document.createElement('span');
      flag.className = 'flag-badge';
      flag.appendChild(makeFlagSvg(disp.countryCode));

      const meta = document.createElement('span');
      meta.className = 'srv-meta grow';
      const title = document.createElement('span');
      title.className = 'srv-title';
      title.textContent = disp.title;
      const sub = document.createElement('span');
      sub.className = 'srv-sub';
      sub.textContent = disp.subtitle;
      meta.append(title, sub);

      const lat = document.createElement('span');
      lat.className = `lat-pill mono ${latInfo.cls}`;
      lat.innerHTML = `<span class="lat-dot" aria-hidden="true"></span><span>${escapeHtml(latInfo.text)}</span>`;

      btn.append(flag, meta, lat);
      btn.onclick = async () => {
        const targetId = srv.id;
        pop.classList.add('hidden');
        try {
          const wasConnected = Boolean(state.status?.connected);
          if (state.status) {
            state.status.mainServerId = targetId;
          }
          if (wasConnected || state.connectBusy) {
            await connectWithBusy(`Switched to ${disp.title}`, {
              loadApps: false,
              busyAction: 'switching',
              force: true,
              targetServerId: targetId,
              body: { mainServerId: targetId },
            });
          } else {
            renderStatus(await api('POST', '/servers/select', { id: targetId }));
            showToast(`Selected ${disp.title}`);
          }
        } catch (err) {
          showToast(err.message);
        }
      };
      list.appendChild(btn);
    }
  }

  function closeHeroPopover() {
    $('heroServerPopover')?.classList.add('hidden');
  }

  // Event bindings
  document.querySelectorAll('aside .nav-btn').forEach((b) => {
    b.addEventListener('click', () => {
      closeHeroPopover();
      navigateTo(b.dataset.page);
    });
  });
  $('sideConnPill').addEventListener('click', () => {
    closeHeroPopover();
    navigateTo('overview');
  });
  $('heroLocationBtn').addEventListener('click', (e) => {
    e.stopPropagation();
    const pop = $('heroServerPopover');
    if (!pop) return navigateTo('servers');
    const willOpen = pop.classList.contains('hidden');
    pop.classList.toggle('hidden', !willOpen);
    if (willOpen) {
      $('heroPopSearch').value = '';
      renderHeroPopover();
      $('heroPopSearch').focus();
    }
  });
  $('heroPopSearch')?.addEventListener('input', renderHeroPopover);
  $('heroPopAllBtn')?.addEventListener('click', () => {
    closeHeroPopover();
    navigateTo('servers');
  });
  document.addEventListener('click', (e) => {
    const pop = $('heroServerPopover');
    const btn = $('heroLocationBtn');
    if (pop && !pop.classList.contains('hidden') && !pop.contains(e.target) && !btn?.contains(e.target)) {
      closeHeroPopover();
    }
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeHeroPopover();
  });
  $('telAuditCard')?.addEventListener('click', () => navigateTo('audit'));
  $('ovManageAppsBtn')?.addEventListener('click', () => navigateTo('apps'));
  $('ovAllServersBtn')?.addEventListener('click', () => navigateTo('servers'));
  $('ovTunQuickBtn')?.addEventListener('click', () => toggleOsTun(null));
  const ensureKernelHelperThen = async (btn) => {
    if (state.status?.tunHelperInstalled) return true;
    setButtonBusy(btn, true, 'Authorizing…');
    showToast('Authorizing 1-time Kernel Service…');
    try {
      renderStatus(await api('POST', '/tun/install-helper', {}));
      return true;
    } catch (err) {
      showToast(err.message);
      return false;
    }
  };

  const togglePfKillSwitchLock = async (btn, mode = 'toggle') => {
    if (state.lockBusy || state.connectBusy) {
      showToast('Please wait for current action…');
      return;
    }
    const anyLocked = Boolean(
      state.status?.killSwitch || state.status?.killSwitchPfActive ||
        state.status?.killSwitchTripped ||
        (!state.status?.connected && state.status?.killSwitchSplitActive) ||
        (state.status?.connected && state.status?.mode === 'split' && state.status?.killSwitchSplitArmed),
    );
    const shouldDisarm = mode === 'disarm' || (mode === 'toggle' && anyLocked);
    if (!shouldDisarm && state.status?.mode === 'split' && (state.status?.apps || []).length === 0) {
      showToast('Select at least 1 app in Split Apps first (or switch to All Apps to lock Firewall)');
      navigateTo('apps');
      return;
    }
    state.lockBusy = true;
    try {
      if (!shouldDisarm) {
        const ok = await ensureKernelHelperThen(btn);
        if (!ok) {
          return;
        }
      }
      setButtonBusy(btn, true, shouldDisarm ? 'Unlocking…' : 'Locking…');
      const path = shouldDisarm ? '/killswitch/disarm' : '/killswitch/lock';
      const next = await api('POST', path, {});
      renderStatus(next);
      showToast(
        shouldDisarm
          ? 'Kill Switch off'
          : next.killSwitchSplitActive
            ? 'Selected split apps locked — blocked offline while Mac stays direct'
            : next.mode === 'split'
              ? 'Split App Guard armed — selected apps cut off if VPN drops'
              : 'PF Firewall locked — direct internet blocked',
      );
    } catch (err) {
      showToast(err.message);
    } finally {
      state.lockBusy = false;
      setButtonBusy(btn, false);
      if (state.status) renderStatus(state.status);
    }
  };

  $('ovKillSwitchBtn')?.addEventListener('click', async () => {
    const btn = $('ovKillSwitchBtn');
    const act = btn?.dataset.action || 'toggle-ks-on';
    if (act === 'disarm') {
      await togglePfKillSwitchLock(btn, 'disarm');
      return;
    }
    if (state.lockBusy || state.connectBusy) {
      showToast('Please wait for current action…');
      return;
    }
    const wantOn = act === 'toggle-ks-on';
    state.lockBusy = true;
    try {
      if (wantOn && (state.status?.mode === 'global' || (state.status?.apps || []).length > 0)) {
        const ok = await ensureKernelHelperThen(btn);
        if (!ok) return;
      }
      setButtonBusy(btn, true, wantOn ? 'Enabling…' : 'Updating…');
      const next = await api('POST', '/settings', { killSwitch: wantOn });
      renderStatus(next);
      showToast(
        wantOn
          ? (next.mode === 'split'
              ? 'Kill Switch On — selected apps protected against VPN drops'
              : 'Kill Switch On — PF firewall drop protection armed')
          : 'Kill Switch Off',
      );
    } catch (err) {
      showToast(err.message);
    } finally {
      state.lockBusy = false;
      setButtonBusy(btn, false);
      if (state.status) renderStatus(state.status);
    }
  });

  $('ovGuardActionBtn')?.addEventListener('click', async () => {
    const btn = $('ovGuardActionBtn');
    const act = btn?.dataset.action || 'audit';
    if (act === 'relaunch') {
      setButtonBusy(btn, true, 'Relaunching…');
      try {
        const res = await api('POST', '/apps/relaunch-selected', {});
        showToast(`Restarted ${res.launched ?? 0} app(s) shielded`);
        await refreshStatus();
        await loadDiscoveredApps();
      } catch (err) {
        showToast(err.message);
      } finally {
        setButtonBusy(btn, false);
      }
      return;
    }
    if (act === 'disarm') {
      setButtonBusy(btn, true, 'Unlocking…');
      try {
        renderStatus(await api('POST', '/killswitch/disarm', {}));
        showToast('Kill switch unlocked — normal network restored');
      } catch (err) {
        showToast(err.message);
      } finally {
        setButtonBusy(btn, false);
      }
      return;
    }
    navigateTo('audit');
    $('auditRunBtn')?.click();
  });

  $('heroSwitch').addEventListener('click', toggleConnection);

  $('ovPingBtn')?.addEventListener('click', () => pingServers({ fastest: false }));
  $('srvPingBtn').addEventListener('click', () => pingServers({ fastest: false }));
  $('ovFastestBtn')?.addEventListener('click', () => pingServers({ fastest: true }));
  $('srvFastestBtn').addEventListener('click', () => pingServers({ fastest: true }));

  $('srvFavFilterBtn').addEventListener('click', () => {
    state.favOnly = !state.favOnly;
    renderServers(state.status);
  });

  $('srvSearch').addEventListener('input', () => renderServers(state.status));
  $('appsSearch').addEventListener('input', renderAppsLists);

  document.querySelectorAll('#appCatPills .app-cat-pill').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.appCategory = btn.dataset.cat;
      renderAppsLists();
    });
  });

  const setRoutingMode = async (mode) => {
    if (state.connectBusy || state.lockBusy) {
      showToast('Connection transition in progress…');
      return;
    }
    if (state.status?.mode === mode) return;
    try {
      const wasConnected = Boolean(state.status?.connected);
      state.appsDirty = false;
      state.settingsDirty = false;
      if (wasConnected) {
        await connectWithBusy(
          `Switched to ${mode === 'global' ? 'Global Strict (All Apps)' : 'Split Per-App'} mode`,
          { busyAction: 'switching', body: { mode } },
        );
      } else {
        const next = await api('POST', '/mode', { mode });
        renderStatus(next);
        showToast(`Routing switched to ${mode === 'global' ? 'Global Strict' : 'Split Per-App'}`);
      }
    } catch (err) {
      showToast(err.message);
    }
  };

  async function addAppCategoryPack(category, label) {
    const candidates = (state.apps || []).filter((a) => a.category === category && !a.selected);
    if (state.status?.mode === 'global') {
      await api('POST', '/mode', { mode: 'split' });
    }
    if (candidates.length === 0) {
      await refreshStatus();
      showToast(`All discovered ${label} are already in Tunnelled queue`);
      return;
    }
    let lastStatus = null;
    for (const app of candidates) {
      lastStatus = await api('POST', '/apps', { identifier: app.identifier, displayName: app.displayName });
    }
    if (state.status?.connected) state.appsDirty = true;
    if (lastStatus) renderStatus(lastStatus);
    await loadDiscoveredApps();
    showToast(`Added ${candidates.length} ${label} to Split Tunnel`);
    scheduleLiveSplitReload();
  }

  $('packAiBtn')?.addEventListener('click', () => addAppCategoryPack('ai-desktop', 'AI apps'));
  $('packBrowsersBtn')?.addEventListener('click', () => addAppCategoryPack('browser', 'browsers'));
  $('appsGlobalRelaunchBtn')?.addEventListener('click', async () => {
    const btn = $('appsGlobalRelaunchBtn');
    setButtonBusy(btn, true, 'Relaunching…');
    try {
      const res = await api('POST', '/apps/relaunch-selected', {});
      showToast(`Launched ${res.launched ?? 0} app(s) cleanly shielded`);
      await refreshStatus();
      await loadDiscoveredApps();
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy(btn, false);
    }
  });

  $('appsApplyLiveBtn')?.addEventListener('click', async () => {
    const btn = $('appsApplyLiveBtn');
    setButtonBusy(btn, true, 'Applying…');
    try {
      await connectWithBusy('Updated live split-tunnel rules');
    } finally {
      setButtonBusy(btn, false);
    }
  });

  const toggleOsTun = async (forceVal = null) => {
    if (state.connectBusy || state.lockBusy) {
      showToast('Connection transition in progress…');
      return;
    }
    if (!state.status?.hasSingBox) {
      showToast('sing-box engine binary not bundled for OS TUN');
      return;
    }
    const targetTun = forceVal !== null ? Boolean(forceVal) : !Boolean(state.status?.tunEnabled);
    try {
      if (targetTun && !state.status?.tunHelperInstalled) {
        showToast('Installing 1-time passwordless Kernel TUN helper…');
        try {
          renderStatus(await api('POST', '/tun/install-helper', {}));
        } catch {
          /* continue with fallback prompt if helper install cancelled or skipped */
        }
      }
      const wasConnected = Boolean(state.status?.connected);
      const patch = {
        engine: targetTun ? 'sing-box' : state.status.engine,
        tunEnabled: targetTun,
      };
      state.settingsDirty = false;
      if (wasConnected) {
        await connectWithBusy(
          targetTun ? 'OS Kernel TUN active (Zero-Leak)' : 'OS TUN disabled',
          { busyAction: 'switching', body: patch },
        );
      } else {
        const next = await api('POST', '/settings', patch);
        renderStatus(next);
        showToast(targetTun ? 'OS Kernel TUN enabled — click Connect' : 'OS TUN disabled');
      }
    } catch (err) {
      showToast(err.message);
      await refreshStatus();
    }
  };

  $('appsTunToggleBtn')?.addEventListener('click', () => toggleOsTun(null));
  $('ovModeSplitBtn').addEventListener('click', () => setRoutingMode('split'));
  $('ovModeGlobalBtn').addEventListener('click', () => setRoutingMode('global'));
  $('appsModeSplitBtn').addEventListener('click', () => setRoutingMode('split'));
  $('appsModeGlobalBtn').addEventListener('click', () => setRoutingMode('global'));

  $('chainExitSelect').addEventListener('change', async () => {
    const sel = $('chainExitSelect');
    const prevChain = state.status?.chainExitId || '';
    const nextChain = sel.value;
    sel.disabled = true;
    try {
      const wasConnected = Boolean(state.status?.connected);
      if (wasConnected || state.connectBusy) {
        await connectWithBusy(
          nextChain ? 'Reconnected with multi-hop exit chain' : 'Reconnected on direct single-hop',
          { busyAction: 'switching', force: true, body: { chainExitId: nextChain } },
        );
      } else {
        const next = await api('POST', '/settings', { chainExitId: nextChain });
        renderStatus(next);
        showToast(nextChain ? 'Updated multi-hop chain exit' : 'Multi-hop chain cleared');
      }
    } catch (err) {
      sel.value = prevChain;
      showToast(err.message);
    } finally {
      sel.disabled = false;
    }
  });

  $('rescanAppsBtn').addEventListener('click', async () => {
    setButtonBusy($('rescanAppsBtn'), true, 'Scanning…');
    try {
      await loadDiscoveredApps();
      showToast(`Found ${state.apps.length} installed apps & CLIs`);
    } finally {
      setButtonBusy($('rescanAppsBtn'), false);
    }
  });

  $('relaunchSelectedBtn').addEventListener('click', async () => {
    setButtonBusy($('relaunchSelectedBtn'), true, 'Shielding…');
    try {
      const res = await api('POST', '/apps/relaunch-selected', {});
      showToast(`Restarted ${res.launched ?? 0} open app(s) shielded`);
      await refreshStatus();
      await loadDiscoveredApps();
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy($('relaunchSelectedBtn'), false);
    }
  });

  $('openAddAppBtn').addEventListener('click', openAddAppDialog);
  $('addAppCancelBtn').addEventListener('click', () => $('addAppDialog').close());
  $('addAppForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const id = $('addAppId').value.trim();
    if (!id) return;
    const name = $('addAppName').value.trim() || id;
    const serverId = $('addAppServer').value || undefined;
    try {
      renderStatus(await api('POST', '/apps', { identifier: id, displayName: name, serverId }));
      $('addAppDialog').close();
      await loadDiscoveredApps();
      showToast(`Added ${name} to tunnel filter`);
    } catch (err) {
      showToast(err.message);
    }
  });

  // Import dialog
  const openImport = () => {
    $('importInput').value = '';
    $('importDialog').showModal();
  };
  $('openImportBtn').addEventListener('click', openImport);
  $('srvImportBtn').addEventListener('click', openImport);
  $('addSubBtn').addEventListener('click', openImport);
  $('subsEmptyAddBtn').addEventListener('click', openImport);
  $('importCancelBtn').addEventListener('click', () => $('importDialog').close());

  async function runImport({ connectAfter = false } = {}) {
    const raw = $('importInput').value.trim();
    if (!raw) return;
    const btn = connectAfter ? $('importConnectBtn') : $('importSaveBtn');
    setButtonBusy(btn, true, 'Importing…');
    try {
      const isUrl = /^(https?|ssconf):\/\//i.test(raw) && !raw.includes('\n');
      const res = await api('POST', '/servers/import', isUrl ? { subscriptionUrl: raw } : { links: raw });
      $('importDialog').close();
      if (connectAfter) {
        await connectWithBusy(`Imported ${res.imported ?? 0} server(s) & connected`, { loadApps: true });
      } else {
        await refreshStatus();
        showToast(`Imported ${res.imported ?? 0} server(s)`);
      }
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy(btn, false);
    }
  }
  $('importSaveBtn').addEventListener('click', () => runImport({ connectAfter: false }));
  $('importConnectBtn').addEventListener('click', () => runImport({ connectAfter: true }));

  // Subscriptions sync/edit/remove
  $('refreshSubsBtn').addEventListener('click', async () => {
    setButtonBusy($('refreshSubsBtn'), true, 'Syncing…');
    try {
      renderStatus(await api('POST', '/subscriptions/refresh', {}));
      showToast('All active subscriptions synced');
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy($('refreshSubsBtn'), false);
    }
  });

  bindSwitch($('editSubEnabled'));
  bindSwitch($('editSubAutoUpdate'));
  bindSwitch($('editSubRefreshNow'));
  bindSwitch($('removeSubWithServers'));
  $('editSubCancelBtn').addEventListener('click', () => $('editSubDialog').close());
  $('removeSubCancelBtn').addEventListener('click', () => $('removeSubDialog').close());

  $('editSubForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      renderStatus(await api('POST', '/subscriptions/update', {
        url: $('editSubOrigUrl').value,
        newUrl: $('editSubUrl').value.trim(),
        name: $('editSubName').value.trim(),
        enabled: $('editSubEnabled').getAttribute('aria-checked') === 'true',
        autoUpdate: $('editSubAutoUpdate').getAttribute('aria-checked') === 'true',
        refresh: $('editSubRefreshNow').getAttribute('aria-checked') === 'true',
      }));
      $('editSubDialog').close();
      showToast('Subscription updated');
    } catch (err) {
      showToast(err.message);
    }
  });

  $('removeSubForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      renderStatus(await api('POST', '/subscriptions/remove', {
        url: $('removeSubUrl').value,
        removeServers: $('removeSubWithServers').getAttribute('aria-checked') === 'true',
      }));
      $('removeSubDialog').close();
      showToast('Subscription removed');
    } catch (err) {
      showToast(err.message);
    }
  });

  // Audit & Launch clean browser
  $('selfTestBtn').addEventListener('click', async () => {
    setButtonBusy($('selfTestBtn'), true, 'Checking…');
    try {
      renderStatus(await api('POST', '/leak-audit', {}));
      showToast('Leak Gate check complete');
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy($('selfTestBtn'), false);
    }
  });

  $('copyAuditLogBtn').addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText($('selfTestOut').textContent || '');
      showToast('Diagnostic log copied');
    } catch {
      showToast('Clipboard blocked');
    }
  });

  async function launchCleanBrowser(target = 'browser') {
    try {
      const res = await api('POST', '/launch', { target, cleanProfile: true });
      showToast(`Launched shielded ${target} (PID ${res.pid})`);
    } catch (err) {
      showToast(err.message);
    }
  }
  $('auditCleanBrowserBtn').addEventListener('click', () => launchCleanBrowser('browser'));
  $('launchChromeBtn').addEventListener('click', async () => {
    try {
      await api('POST', '/launch', { target: 'chrome', cleanProfile: false });
      showToast('Opened your regular browser profile');
    } catch (err) {
      showToast(err.message);
    }
  });
  $('launchFirefoxBtn').addEventListener('click', () => launchCleanBrowser('firefox'));

  // Settings switches & save
  const collectSettingsPayload = () => ({
    mode: $('setMode').value,
    engine: $('setEngine').value,
    tunEnabled: $('chkTun').getAttribute('aria-checked') === 'true',
    blackholeIpv6: $('chkIpv6').getAttribute('aria-checked') === 'true',
    blockQuic: $('chkQuic').getAttribute('aria-checked') === 'true',
    isolateLan: $('chkLan').getAttribute('aria-checked') === 'true',
    autoShieldApps: $('chkAutoShield') ? $('chkAutoShield').getAttribute('aria-checked') === 'true' : true,
    socksPort: Number($('setSocksPort').value),
    httpPort: Number($('setHttpPort').value),
    countryOverride: $('fallbackCountry').value,
  });

  const markSettingsDirty = () => {
    state.settingsDirty = true;
    const saveBtn = $('saveSettingsBtn');
    if (saveBtn) {
      saveBtn.textContent = 'Save changes';
      saveBtn.classList.add('is-lime');
    }
  };

  ['chkTun', 'chkIpv6', 'chkQuic', 'chkKill', 'chkLan', 'chkAutoShield'].forEach((id) => {
    if (!$(id)) return;
    bindSwitch($(id));
    $(id).addEventListener('click', async () => {
      if (id === 'chkKill') {
        const wantKill = $('chkKill').getAttribute('aria-checked') === 'true';
        const button = $('chkKill');
        button.setAttribute('aria-checked', String(Boolean(state.status?.killSwitch)));
        if (state.connectBusy || state.lockBusy || state.status?.connectingInProgress) {
          showToast('Wait for the current connection change to finish');
          return;
        }
        state.lockBusy = true;
        button.disabled = true;
        try {
          if (wantKill && (state.status?.mode === 'global' || state.status?.apps?.length)) {
            if (!await ensureKernelHelperThen(button)) return;
          }
          renderStatus(await api('POST', '/settings', { killSwitch: wantKill }));
          showToast(wantKill ? 'Kill Switch On' : 'Kill Switch Off');
        } catch (err) {
          showToast(err.message);
        } finally {
          button.disabled = false;
          state.lockBusy = false;
          await refreshStatus();
        }
        return;
      }
      if (id === 'chkTun') {
        const wantTun = $('chkTun').getAttribute('aria-checked') === 'true';
        if (wantTun && $('setEngine').querySelector('option[value="sing-box"]:not(:disabled)')) {
          $('setEngine').value = 'sing-box';
        }
        if (wantTun && !state.status?.tunHelperInstalled) {
          showToast('Installing 1-time Kernel Service…');
          try {
            renderStatus(await api('POST', '/tun/install-helper', {}));
          } catch {
            /* keep toggle responsive even if user cancels prompt */
          }
        }
      }
      try {
        const wasConnected = Boolean(state.status?.connected);
        const res = await api('POST', '/settings', collectSettingsPayload());
        if (wasConnected && id === 'chkTun') {
          const tunOn = $('chkTun').getAttribute('aria-checked') === 'true';
          await connectWithBusy(tunOn ? 'OS Kernel TUN active (Zero-Leak)' : 'OS TUN disabled');
        } else {
          renderStatus(res);
          showToast(wasConnected ? 'Shield updated live (reconnect if changing IPv6/QUIC)' : 'Shield setting saved');
        }
      } catch (err) {
        showToast(err.message);
      }
    });
  });
  ['setMode', 'setEngine', 'fallbackCountry', 'setSocksPort', 'setHttpPort'].forEach((id) => {
    $(id)?.addEventListener('change', markSettingsDirty);
    $(id)?.addEventListener('input', markSettingsDirty);
  });
  $('setEngine').addEventListener('change', () => {
    if ($('setEngine').value !== 'sing-box') {
      $('chkTun').setAttribute('aria-checked', 'false');
    }
  });
  $('killSwitchLockBtn')?.addEventListener('click', () => togglePfKillSwitchLock($('killSwitchLockBtn'), 'toggle'));

  $('installTunHelperBtn')?.addEventListener('click', async () => {
    const btn = $('installTunHelperBtn');
    setButtonBusy(btn, true, 'Authorizing…');
    try {
      renderStatus(await api('POST', '/tun/install-helper', {}));
      showToast('Passwordless Kernel TUN Service installed');
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy(btn, false);
    }
  });

  $('resetSettingsBtn')?.addEventListener('click', async () => {
    const btn = $('resetSettingsBtn');
    setButtonBusy(btn, true, 'Resetting…');
    try {
      const wasConnected = Boolean(state.status?.connected);
      state.settingsDirty = false;
      const res = await api('POST', '/settings/reset', {});
      if (wasConnected) {
        await connectWithBusy('Settings reset to defaults & reconnected');
      } else {
        renderStatus(res);
        showToast('Settings reset to defaults');
      }
      if ($('saveSettingsBtn')) {
        $('saveSettingsBtn').textContent = 'Save settings';
        $('saveSettingsBtn').classList.remove('is-lime');
      }
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy(btn, false);
    }
  });

  $('saveSettingsBtn').addEventListener('click', async () => {
    const btn = $('saveSettingsBtn');
    setButtonBusy(btn, true, 'Saving…');
    try {
      const wasConnected = Boolean(state.status?.connected);
      const payload = collectSettingsPayload();
      state.settingsDirty = false;
      const res = await api('POST', '/settings', payload);
      if (wasConnected) {
        await connectWithBusy('Settings applied & reconnected');
      } else {
        renderStatus(res);
        showToast('Settings saved');
      }
      setStatusBtnState(btn, 'Save settings', 'btn-sm');
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy(btn, false);
    }
  });

  $('installBrowserHostBtn').addEventListener('click', async () => {
    setButtonBusy($('installBrowserHostBtn'), true, 'Pairing…');
    try {
      const res = await api('POST', '/browser/install-host', {});
      $('browserHostMsg').textContent = `Installed: ${(res.paths || []).join(' | ')}`;
      showToast('Browser Native Host paired across installed browsers');
    } catch (err) {
      showToast(err.message);
    } finally {
      setButtonBusy($('installBrowserHostBtn'), false);
    }
  });

  $('restoreBtn').addEventListener('click', async () => {
    try {
      renderStatus(await api('POST', '/disconnect', {}));
      showToast('Tunnel disconnected. Kill Switch settings still apply.');
    } catch (err) {
      showToast(err.message);
    }
  });

  window.__perrouteRefreshStatus = () => refreshStatus();
  window.__perrouteDaemonStatusPush = (payload) => reconcileDaemonPush(payload);
  window.__perrouteToast = (msg) => showToast(msg);
  populateWorldMapSvg($('heroWorldMap'));
  populateCountryDropdown();
  applyPowerSaveState();
  refreshStatus().finally(() => {
    setTimeout(() => {
      if (state.apps.length === 0) loadDiscoveredApps();
    }, 150);
  });
})();
