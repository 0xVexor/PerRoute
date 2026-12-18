import { classifyConnectionInput, DOMAIN_PRESETS, isValidProxyEndpoint } from '../shared/rules.js';
import { GEO_PRESETS } from '../shared/tz-math.js';
import { countryLabel, humanizeCheck, tr } from './i18n.js';
import {
  ext,
  formatBytes,
  formatExpirySec,
  formatRelativeSec,
  rpc,
  setButtonBusy,
  setStatusBtnState,
  subscribeStateUpdates,
} from './ui-common.js';
import {
  detectServerCountry,
  formatDuration,
  formatServerDisplay,
  makeCheckCircleSvg,
  makeFlagSvg,
  makeStarSvg,
  makeTrashSvg,
  populateWorldMapSvg,
  updateHeroWorldMap,
} from './world-map.js';

const LANG = 'en';

function latTone(ms) {
  if (typeof ms !== 'number') return '';
  if (ms < 0) return 'slow';
  if (ms <= 160) return 'fast';
  if (ms <= 420) return 'mid';
  return 'slow';
}

function makeLatencyPill(ms) {
  const pill = document.createElement('span');
  const tone = latTone(ms);
  pill.className = `lat-pill mono${tone ? ` ${tone}` : ''}`;
  const dot = document.createElement('span');
  dot.className = 'lat-dot';
  dot.setAttribute('aria-hidden', 'true');
  const txt = document.createElement('span');
  txt.textContent = typeof ms === 'number'
    ? (ms < 0 ? 'Timeout' : `${ms} ms`)
    : '—';
  pill.append(dot, txt);
  return pill;
}

const el = {
  navButtons: [...document.querySelectorAll('aside button[data-page]')],
  sideConnPill: document.getElementById('sideConnPill'),
  sideConnTitle: document.getElementById('sideConnTitle'),
  sideConnSub: document.getElementById('sideConnSub'),
  navServerCount: document.getElementById('navServerCount'),
  navSubCount: document.getElementById('navSubCount'),
  navModeBadge: document.getElementById('navModeBadge'),
  navAuditDot: document.getElementById('navAuditDot'),
  pageTitle: document.getElementById('pageTitle'),
  pageSubTitle: document.getElementById('pageSubTitle'),
  headerStatusText: document.getElementById('headerStatusText'),
  openImportBtn: document.getElementById('openImportBtn'),
  globalBanner: document.getElementById('globalBanner'),

  pageOverview: document.getElementById('pageOverview'),
  pageServers: document.getElementById('pageServers'),
  pageSubs: document.getElementById('pageSubs'),
  pageRules: document.getElementById('pageRules'),
  pageAudit: document.getElementById('pageAudit'),
  pageSettings: document.getElementById('pageSettings'),

  heroSection: document.getElementById('heroSection'),
  heroWorldMap: document.getElementById('heroWorldMap'),
  heroLiveDot: document.getElementById('heroLiveDot'),
  heroSpinner: document.getElementById('heroSpinner'),
  heroStatusChip: document.getElementById('heroStatusChip'),
  heroStatusLabel: document.getElementById('heroStatusLabel'),
  heroSwitch: document.getElementById('heroSwitch'),
  heroTimer: document.getElementById('heroTimer'),
  heroSubStatus: document.getElementById('heroSubStatus'),
  heroDestCode: document.getElementById('heroDestCode'),
  heroLocationBtn: document.getElementById('heroLocationBtn'),
  heroFlag: document.getElementById('heroFlag'),
  heroLocationName: document.getElementById('heroLocationName'),
  heroLocationSub: document.getElementById('heroLocationSub'),
  heroLatencyPill: document.getElementById('heroLatencyPill'),
  heroLatency: document.getElementById('heroLatency'),

  telExitVal: document.getElementById('telExitVal'),
  telExitSub: document.getElementById('telExitSub'),
  telPolicySub: document.getElementById('telPolicySub'),
  telAuditCard: document.getElementById('telAuditCard'),
  telAuditVal: document.getElementById('telAuditVal'),
  telAuditSub: document.getElementById('telAuditSub'),

  ovServersLinkBtn: document.getElementById('ovServersLinkBtn'),
  ovRulesLinkBtn: document.getElementById('ovRulesLinkBtn'),
  ovPingBtn: document.getElementById('ovPingBtn'),
  ovFastestBtn: document.getElementById('ovFastestBtn'),
  ovAddRuleBtn: document.getElementById('ovAddRuleBtn'),
  ovKillSwitchBtn: document.getElementById('ovKillSwitchBtn'),
  ovGuardActionBtn: document.getElementById('ovGuardActionBtn'),
  ovModeAllBtn: document.getElementById('ovModeAllBtn'),
  ovModeSplitBtn: document.getElementById('ovModeSplitBtn'),

  srvSearch: document.getElementById('srvSearch'),
  srvFavFilterBtn: document.getElementById('srvFavFilterBtn'),
  srvPingBtn: document.getElementById('srvPingBtn'),
  srvFastestBtn: document.getElementById('srvFastestBtn'),
  srvList: document.getElementById('srvList'),
  srvNoServersMsg: document.getElementById('srvNoServersMsg'),
  srvImportBtn: document.getElementById('srvImportBtn'),

  subsList: document.getElementById('subsList'),
  subsEmptyState: document.getElementById('subsEmptyState'),
  subsEmptyAddBtn: document.getElementById('subsEmptyAddBtn'),
  autoRefreshSwitch: document.getElementById('autoRefreshSwitch'),
  refreshSubsBtn: document.getElementById('refreshSubsBtn'),
  addSubBtn: document.getElementById('addSubBtn'),

  rulesModeAllBtn: document.getElementById('rulesModeAllBtn'),
  rulesModeSplitBtn: document.getElementById('rulesModeSplitBtn'),
  rulesModeHint: document.getElementById('rulesModeHint'),
  presetBar: document.getElementById('presetBar'),
  rulesSearch: document.getElementById('rulesSearch'),
  rulesList: document.getElementById('rulesList'),
  rulesNoMsg: document.getElementById('rulesNoMsg'),
  exportSitesBtn: document.getElementById('exportSitesBtn'),
  importSitesBtn: document.getElementById('importSitesBtn'),
  importSitesFile: document.getElementById('importSitesFile'),
  rulesAddBtn: document.getElementById('rulesAddBtn'),

  auditVerdictCard: document.getElementById('auditVerdictCard'),
  auditVerdictBadge: document.getElementById('auditVerdictBadge'),
  auditVerdictTitle: document.getElementById('auditVerdictTitle'),
  auditVerdictSub: document.getElementById('auditVerdictSub'),
  auditCompIpVal: document.getElementById('auditCompIpVal'),
  auditCompIpSub: document.getElementById('auditCompIpSub'),
  auditCompDnsVal: document.getElementById('auditCompDnsVal'),
  auditCompDnsSub: document.getElementById('auditCompDnsSub'),
  auditCompIdVal: document.getElementById('auditCompIdVal'),
  auditCompIdSub: document.getElementById('auditCompIdSub'),
  selfTestScorecard: document.getElementById('selfTestScorecard'),
  auditEmptyHint: document.getElementById('auditEmptyHint'),
  copyAuditLogBtn: document.getElementById('copyAuditLogBtn'),
  selfTestOut: document.getElementById('selfTestOut'),
  selfTestBtn: document.getElementById('selfTestBtn'),

  shTimezone: document.getElementById('shTimezone'),
  shLocale: document.getElementById('shLocale'),
  shWebrtc: document.getElementById('shWebrtc'),
  shGeo: document.getElementById('shGeo'),
  shDns: document.getElementById('shDns'),
  shKillSwitch: document.getElementById('shKillSwitch'),
  resetSettingsBtn: document.getElementById('resetSettingsBtn'),
  saveShieldsBtn: document.getElementById('saveShieldsBtn'),

  helperStatusPill: document.getElementById('helperStatusPill'),
  engineHelperBtn: document.getElementById('engineHelperBtn'),
  engineProxyBtn: document.getElementById('engineProxyBtn'),
  engineModeHint: document.getElementById('engineModeHint'),
  helperConfigWrap: document.getElementById('helperConfigWrap'),
  standaloneConfigWrap: document.getElementById('standaloneConfigWrap'),
  wakeHelperBtn: document.getElementById('wakeHelperBtn'),
  autoPairBtn: document.getElementById('autoPairBtn'),
  optProxyEndpoint: document.getElementById('optProxyEndpoint'),
  fallbackCountry: document.getElementById('fallbackCountry'),
  saveConnBtn: document.getElementById('saveConnBtn'),
  openExtPermBtn: document.getElementById('openExtPermBtn'),
  launchCleanBrowserBtn: document.getElementById('launchCleanBrowserBtn'),
  relaunchBrowserBtn: document.getElementById('relaunchBrowserBtn'),
  controlPort: document.getElementById('controlPort'),
  socksPort: document.getElementById('socksPort'),
  httpPort: document.getElementById('httpPort'),
  tokenInput: document.getElementById('tokenInput'),
  savePortsBtn: document.getElementById('savePortsBtn'),

  importDialog: document.getElementById('importDialog'),
  importInput: document.getElementById('importInput'),
  importCancelBtn: document.getElementById('importCancelBtn'),
  importSaveBtn: document.getElementById('importSaveBtn'),
  importConnectBtn: document.getElementById('importConnectBtn'),

  addRuleDialog: document.getElementById('addRuleDialog'),
  addRuleForm: document.getElementById('addRuleForm'),
  addRuleInput: document.getElementById('addRuleInput'),
  addRuleCancelBtn: document.getElementById('addRuleCancelBtn'),

  editSubDialog: document.getElementById('editSubDialog'),
  editSubForm: document.getElementById('editSubForm'),
  editSubOrigUrl: document.getElementById('editSubOrigUrl'),
  editSubName: document.getElementById('editSubName'),
  editSubUrl: document.getElementById('editSubUrl'),
  editSubEnabled: document.getElementById('editSubEnabled'),
  editSubAutoUpdate: document.getElementById('editSubAutoUpdate'),
  editSubRefreshNow: document.getElementById('editSubRefreshNow'),
  editSubCancelBtn: document.getElementById('editSubCancelBtn'),
  editSubSaveBtn: document.getElementById('editSubSaveBtn'),

  removeSubDialog: document.getElementById('removeSubDialog'),
  removeSubForm: document.getElementById('removeSubForm'),
  removeSubPrompt: document.getElementById('removeSubPrompt'),
  removeSubUrl: document.getElementById('removeSubUrl'),
  removeSubWithServers: document.getElementById('removeSubWithServers'),
  removeSubCancelBtn: document.getElementById('removeSubCancelBtn'),
  removeSubConfirmBtn: document.getElementById('removeSubConfirmBtn'),

  toastOut: document.getElementById('toastOut'),
};

const PAGE_META = {
  overview: { title: 'Overview', sub: 'Real-time browser shield & exit routing telemetry' },
  servers: { title: 'Exit Servers', sub: 'Switch locations, run latency pings, and pin favorites' },
  subs: { title: 'Subscriptions', sub: 'Manage subscription URLs, traffic quota, expiry, and auto-sync' },
  rules: { title: 'Site Rules', sub: 'Default All-VPN routing with per-domain Direct exceptions' },
  audit: { title: 'Leak Audit', sub: 'Verify exit IP, DNS resolver, timezone, locale, and WebRTC ICE' },
  settings: { title: 'Settings', sub: 'Configure privacy shields, engine mode, and local ports' },
};

let lastSnap = null;
let lastWebrtcProbe = null;
let lastAutoProbeConnAt = 0;
let autoProbeRunning = false;
let activePage = 'overview';
let srvFavOnly = false;
let isBusy = false;
let isActionRunning = false;
let pendingTransition = null;
let engineModeDraft = null;
let timerInterval = null;
let toastTimer = null;
const mapKeyRef = { value: '' };

populateWorldMapSvg(el.heroWorldMap);

for (const [code, info] of Object.entries(GEO_PRESETS)) {
  const opt = document.createElement('option');
  opt.value = code;
  opt.textContent = `${info.label} (${info.timezone})`;
  el.fallbackCountry.appendChild(opt);
}

for (const preset of DOMAIN_PRESETS) {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.textContent = `+ ${preset.label}`;
  btn.addEventListener('click', () => runAction(async () => render(await rpc('applyPreset', { domains: preset.domains }))));
  el.presetBar.appendChild(btn);
}

function setFlagOrGlobe(container, ccOrFlag) {
  container.innerHTML = '';
  container.appendChild(makeFlagSvg(ccOrFlag));
}

function toast(text) {
  if (!text) return;
  el.toastOut.textContent = text;
  el.toastOut.classList.remove('hidden');
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.toastOut.classList.add('hidden'), 2600);
}

let dismissedBannerKey = '';

function makeNoticeSvg(pathD) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '2');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.innerHTML = pathD;
  return svg;
}

function buildNoticeContent(titleText, detailText = '') {
  const icon = makeNoticeSvg('<circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/>');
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

function makeNoticeDismissBtn(onDismiss) {
  const closeBtn = document.createElement('button');
  closeBtn.className = 'notice-dismiss';
  closeBtn.type = 'button';
  closeBtn.title = 'Dismiss reminder';
  closeBtn.setAttribute('aria-label', 'Dismiss reminder');
  closeBtn.appendChild(makeNoticeSvg('<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>'));
  closeBtn.onclick = onDismiss;
  return closeBtn;
}

function showGlobalError(text, danger = true, titleOverride = '') {
  if (!text) {
    el.globalBanner.classList.add('hidden');
    return;
  }
  el.globalBanner.innerHTML = '';
  const { icon, copy } = buildNoticeContent(titleOverride || (danger ? 'Attention' : 'Notice'), text);
  const actions = document.createElement('div');
  actions.className = 'notice-actions';
  actions.appendChild(makeNoticeDismissBtn(() => el.globalBanner.classList.add('hidden')));
  el.globalBanner.append(icon, copy, actions);
  el.globalBanner.className = `notice${danger ? ' danger' : ''}`;
  el.globalBanner.classList.remove('hidden');
}

function renderGlobalBanner(snap, { activeErr, connected }) {
  const { settings, daemon, killSwitchTripped, proxyWarning } = snap;
  el.globalBanner.innerHTML = '';

  if (killSwitchTripped) {
    el.globalBanner.className = 'notice danger';
    const { icon, copy } = buildNoticeContent(
      'Kill Switch Engaged',
      'Tunnelled sites are blocked so your real IP cannot leak.',
    );
    const btnWrap = document.createElement('div');
    btnWrap.className = 'notice-actions';
    const recBtn = document.createElement('button');
    recBtn.className = 'btn-sm is-lime';
    recBtn.type = 'button';
    recBtn.textContent = 'Reconnect';
    recBtn.onclick = () => runAction(
      async () => render(await rpc('connect')),
      { transition: { kind: 'connecting' }, button: recBtn, busyLabel: 'Connecting…' },
    );
    const unlockBtn = document.createElement('button');
    unlockBtn.className = 'btn-sm';
    unlockBtn.type = 'button';
    unlockBtn.textContent = 'Unlock & Restore';
    unlockBtn.onclick = () => runAction(
      async () => {
        render(await rpc('disconnect'));
        toast('Kill Switch unlocked and normal access restored');
      },
      { button: unlockBtn, busyLabel: 'Unlocking…' },
    );
    btnWrap.append(recBtn, unlockBtn);
    el.globalBanner.append(icon, copy, btnWrap);
    return;
  }

  if (proxyWarning || activeErr) {
    showGlobalError(proxyWarning || activeErr, true, proxyWarning ? 'Proxy Alert' : 'Connection Alert');
    return;
  }

  if (!settings.standaloneMode && !daemon.reachable) {
    const key = 'helper:offline';
    if (dismissedBannerKey === key) {
      el.globalBanner.classList.add('hidden');
      return;
    }
    el.globalBanner.className = 'notice';
    const { icon, copy } = buildNoticeContent(
      'Helper Offline',
      tr(LANG, 'helperOfflineBanner'),
    );
    const btnWrap = document.createElement('div');
    btnWrap.className = 'notice-actions';
    const wakeBtn = document.createElement('button');
    wakeBtn.className = 'btn-sm is-lime';
    wakeBtn.type = 'button';
    wakeBtn.textContent = 'Start Helper';
    wakeBtn.onclick = () => runAction(async () => {
      engineModeDraft = false;
      render(await rpc('wakeEngine'));
      toast('Helper check finished');
    }, { button: wakeBtn, busyLabel: 'Starting…' });
    const pairBtn = document.createElement('button');
    pairBtn.className = 'btn-sm';
    pairBtn.type = 'button';
    pairBtn.textContent = 'Auto-pair';
    pairBtn.onclick = () => runAction(async () => {
      engineModeDraft = false;
      render(await rpc('autoPair'));
      toast('Paired with Helper');
    }, { button: pairBtn, busyLabel: 'Pairing…' });
    btnWrap.append(wakeBtn, pairBtn, makeNoticeDismissBtn(() => {
      dismissedBannerKey = key;
      el.globalBanner.classList.add('hidden');
    }));
    el.globalBanner.append(icon, copy, btnWrap);
    return;
  }

  const relaunchFinding = Array.isArray(daemon.findings)
    ? daemon.findings.find((f) => f.code === 'PRE_OPENED_APPS_NEED_RELAUNCH')
    : null;
  if (connected && !settings.standaloneMode && relaunchFinding) {
    const appNames = String(relaunchFinding.message || '').split(':').slice(1).join(':').trim();
    const key = `pre:${appNames}`;
    if (dismissedBannerKey === key) {
      el.globalBanner.classList.add('hidden');
      return;
    }
    el.globalBanner.className = 'notice';
    const { icon, copy } = buildNoticeContent(
      'Browser cached old timezone',
      appNames || relaunchFinding.message,
    );
    const btnWrap = document.createElement('div');
    btnWrap.className = 'notice-actions';
    const relaunchBtn = document.createElement('button');
    relaunchBtn.className = 'btn-sm is-lime';
    relaunchBtn.type = 'button';
    relaunchBtn.textContent = 'Relaunch Shielded';
    relaunchBtn.onclick = () => runAction(async () => {
      const res = await rpc('relaunchBrowserShielded', {});
      render(res);
      toast(`Relaunched PID ${res.launched?.pid}`);
    }, { button: relaunchBtn, busyLabel: 'Relaunching…' });
    btnWrap.append(relaunchBtn, makeNoticeDismissBtn(() => {
      dismissedBannerKey = key;
      el.globalBanner.classList.add('hidden');
    }));
    el.globalBanner.append(icon, copy, btnWrap);
    return;
  }

  if (!connected) dismissedBannerKey = '';
  el.globalBanner.classList.add('hidden');
}

function setSwitch(btn, checked) {
  btn.setAttribute('aria-checked', String(Boolean(checked)));
}

function getSwitch(btn) {
  return btn.getAttribute('aria-checked') === 'true';
}

const SHIELD_SWITCHES = [
  el.shTimezone, el.shLocale, el.shWebrtc, el.shGeo, el.shDns, el.shKillSwitch,
];

function collectShieldsPatch() {
  return {
    timezone: getSwitch(el.shTimezone),
    locale: getSwitch(el.shLocale),
    webrtc: getSwitch(el.shWebrtc),
    geo: getSwitch(el.shGeo),
    dnsPredictionOff: getSwitch(el.shDns),
    killSwitch: getSwitch(el.shKillSwitch),
  };
}

function persistShields(toastMsg = 'Shield settings saved', button = null) {
  return runAction(async () => {
    const snap = await rpc('updateConfig', { patch: { shields: collectShieldsPatch() } });
    render(snap);
    toast(toastMsg);
  }, button ? { button, busyLabel: 'Applying…' } : null);
}

SHIELD_SWITCHES.forEach((sw) => {
  sw.addEventListener('click', () => {
    setSwitch(sw, !getSwitch(sw));
    persistShields('Shield updated');
  });
});

[
  el.editSubEnabled, el.editSubAutoUpdate, el.editSubRefreshNow, el.removeSubWithServers,
].forEach((sw) => {
  sw.addEventListener('click', () => setSwitch(sw, !getSwitch(sw)));
});

el.autoRefreshSwitch.addEventListener('click', () => {
  const next = !getSwitch(el.autoRefreshSwitch);
  setSwitch(el.autoRefreshSwitch, next);
  runAction(async () => {
    render(await rpc('updateConfig', { patch: { autoRefreshSubs: next } }));
    toast(next ? 'Auto-sync enabled' : 'Auto-sync paused');
  });
});

function updateTimer() {
  const active = Boolean(lastSnap?.settings?.wantProtected && !lastSnap?.killSwitchTripped && lastSnap?.settings?.connectedAt);
  el.heroTimer.classList.toggle('hidden', !active);
  if (!active) return;
  el.heroTimer.textContent = formatDuration(Date.now() - lastSnap.settings.connectedAt);
}

function ensureTimerLoop(active) {
  if (active && !timerInterval) {
    timerInterval = setInterval(updateTimer, 1000);
  } else if (!active && timerInterval) {
    clearInterval(timerInterval);
    timerInterval = null;
  }
  updateTimer();
}

function setPage(page) {
  activePage = page;
  for (const btn of el.navButtons) {
    btn.classList.toggle('selected', btn.dataset.page === page);
  }
  el.pageOverview.classList.toggle('hidden', page !== 'overview');
  el.pageServers.classList.toggle('hidden', page !== 'servers');
  el.pageSubs.classList.toggle('hidden', page !== 'subs');
  el.pageRules.classList.toggle('hidden', page !== 'rules');
  el.pageAudit.classList.toggle('hidden', page !== 'audit');
  el.pageSettings.classList.toggle('hidden', page !== 'settings');

  const meta = PAGE_META[page] || PAGE_META.overview;
  el.pageTitle.textContent = meta.title;
  el.pageSubTitle.textContent = meta.sub;
  if (lastSnap && page === 'overview') {
    requestAnimationFrame(() => updateMapFromSnap(lastSnap));
  }
}

el.navButtons.forEach((btn) => {
  btn.addEventListener('click', () => setPage(btn.dataset.page));
});
el.sideConnPill.addEventListener('click', () => setPage('overview'));
el.ovServersLinkBtn?.addEventListener('click', () => setPage('servers'));
el.ovRulesLinkBtn?.addEventListener('click', () => setPage('rules'));
el.telAuditCard?.addEventListener('click', () => setPage('audit'));

function makeRadioCheck(active) {
  const radio = document.createElement('span');
  radio.className = `srv-radio${active ? ' active' : ''}`;
  radio.setAttribute('aria-hidden', 'true');
  if (active) radio.appendChild(makeCheckCircleSvg());
  return radio;
}

function buildServerRow(s, snap, { showTrash = false } = {}) {
  const { settings, daemon } = snap;
  const servers = Array.isArray(daemon.servers) ? daemon.servers : [];
  const favSet = new Set(settings.favoriteIds || []);
  const isFav = favSet.has(s.id);
  const isChosen = !settings.standaloneMode && s.id === daemon.mainServerId;
  const info = formatServerDisplay(s, servers);

  const row = document.createElement('div');
  row.className = `row item srv-row${isChosen ? ' chosen' : ''}`;

  const mainBtn = document.createElement('button');
  mainBtn.type = 'button';
  mainBtn.className = 'srv-row-main';

  const flagBadge = document.createElement('span');
  flagBadge.className = 'flag-badge';
  flagBadge.setAttribute('aria-hidden', 'true');
  setFlagOrGlobe(flagBadge, info.countryCode);

  const meta = document.createElement('span');
  meta.className = 'srv-meta';
  const titleRow = document.createElement('span');
  titleRow.className = 'srv-title-row';
  const title = document.createElement('span');
  title.className = 'srv-title';
  title.textContent = info.title;
  const protoRaw = String(s.protocol || '').toUpperCase().replace('SHADOWSOCKS', 'SS');
  titleRow.appendChild(title);
  if (protoRaw) {
    const protoPill = document.createElement('span');
    protoPill.className = 'srv-proto-pill mono';
    protoPill.textContent = protoRaw;
    titleRow.appendChild(protoPill);
  }
  const cleanSub = info.subtitle
    .split(' · ')
    .filter((p) => p && p.toUpperCase() !== protoRaw)
    .join(' · ');
  const sub = document.createElement('span');
  sub.className = 'srv-sub';
  sub.textContent = s.server ? `${cleanSub ? `${cleanSub} · ` : ''}${s.server}` : (cleanSub || info.subtitle);
  meta.append(titleRow, sub);

  mainBtn.append(flagBadge, meta);
  mainBtn.addEventListener('click', () => {
    const wasConnected = Boolean(settings.wantProtected && !snap.killSwitchTripped);
    setPage('overview');
    runAction(async () => {
      if (settings.standaloneMode) {
        await rpc('updateConfig', { patch: { standaloneMode: false } });
      }
      const next = await rpc('selectServer', { id: s.id });
      render(next);
      toast(`${info.title} · ${info.subtitle}`);
    }, {
      transition: {
        kind: wasConnected ? 'switching' : 'connecting',
        targetServer: s,
      },
    });
  });

  const lat = makeLatencyPill(s.latencyMs);

  const starBtn = document.createElement('button');
  starBtn.type = 'button';
  starBtn.className = `item-icon-btn${isFav ? ' is-fav' : ''}`;
  starBtn.setAttribute('aria-label', isFav ? 'Remove favorite' : 'Favorite server');
  starBtn.setAttribute('aria-pressed', String(isFav));
  starBtn.appendChild(makeStarSvg(isFav));
  starBtn.addEventListener('click', (ev) => {
    ev.stopPropagation();
    runAction(async () => render(await rpc('toggleFavoriteServer', { id: s.id })));
  });

  row.append(mainBtn, lat, starBtn, makeRadioCheck(isChosen));

  if (showTrash) {
    const delBtn = document.createElement('button');
    delBtn.type = 'button';
    delBtn.className = 'item-icon-btn';
    delBtn.setAttribute('aria-label', `Remove ${info.title}`);
    delBtn.appendChild(makeTrashSvg());
    delBtn.addEventListener('click', () => runAction(async () => render(await rpc('removeServer', { id: s.id }))));
    row.appendChild(delBtn);
  }
  return row;
}

function buildRuleRow(domain, mode = 'all') {
  const isAllMode = mode === 'all';
  const row = document.createElement('div');
  row.className = 'row item';

  const badge = document.createElement('span');
  badge.className = `domain-badge${isAllMode ? '' : ' vpn'}`;
  badge.setAttribute('aria-hidden', 'true');
  badge.textContent = (domain[0] || '?').toUpperCase();

  const meta = document.createElement('div');
  meta.className = 'srv-meta grow';
  const hostTitle = document.createElement('span');
  hostTitle.className = 'srv-title';
  hostTitle.textContent = domain;
  const sub = document.createElement('span');
  sub.className = 'srv-sub';
  sub.textContent = isAllMode ? 'Direct bypass · All subdomains' : 'Tunnelled via VPN · All subdomains';
  meta.append(hostTitle, sub);

  const chipBtn = document.createElement('button');
  chipBtn.type = 'button';
  chipBtn.className = `rule-chip${isAllMode ? '' : ' vpn'}`;
  chipBtn.textContent = isAllMode ? 'Direct' : 'Via VPN';
  chipBtn.title = isAllMode ? 'Switch back to Via VPN' : 'Remove VPN rule';
  chipBtn.addEventListener('click', () => runAction(async () => render(
    await rpc(isAllMode ? 'removeBypassDomain' : 'removeDomain', { domain }),
  )));

  const delBtn = document.createElement('button');
  delBtn.type = 'button';
  delBtn.className = 'item-icon-btn';
  delBtn.setAttribute('aria-label', `Remove ${domain}`);
  delBtn.appendChild(makeTrashSvg());
  delBtn.addEventListener('click', () => runAction(async () => render(
    await rpc(isAllMode ? 'removeBypassDomain' : 'removeDomain', { domain }),
  )));

  row.append(badge, meta, chipBtn, delBtn);
  return row;
}

function makeSubIconSvg() {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.9');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', 'lucide');
  svg.innerHTML = '<rect width="20" height="14" x="2" y="5" rx="2"/><line x1="2" x2="22" y1="10" y2="10"/>';
  return svg;
}

function buildSubscriptionCard(meta) {
  const url = meta.url || '';
  let fallbackHost = 'Subscription';
  try {
    fallbackHost = new URL(url.replace(/^ssconf:\/\//, 'https://')).host || 'Subscription';
  } catch {
    /* ignore */
  }
  const titleText = meta.name || fallbackHost;
  const enabled = meta.enabled !== false;
  const up = Number(meta.uploadBytes) || 0;
  const down = Number(meta.downloadBytes) || 0;
  const hasUsage = meta.uploadBytes != null || meta.downloadBytes != null || meta.totalBytes != null;
  const used = up + down;
  const total = Number(meta.totalBytes) || 0;
  const remaining = total > used ? total - used : 0;
  const usedPct = total > 0 ? Math.min(100, Math.round((used / total) * 100)) : 0;
  const exp = formatExpirySec(meta.expireAt);

  const card = document.createElement('div');
  card.className = `sub-card${enabled ? '' : ' is-paused'}`;

  const head = document.createElement('div');
  head.className = 'sub-head';

  const titleWrap = document.createElement('div');
  titleWrap.className = 'sub-title-wrap';
  const iconBox = document.createElement('span');
  iconBox.className = 'sub-icon';
  iconBox.appendChild(makeSubIconSvg());

  const titleMeta = document.createElement('div');
  titleMeta.className = 'srv-meta';
  const h3 = document.createElement('h3');
  h3.textContent = titleText;
  const subInfo = document.createElement('span');
  subInfo.className = 'srv-sub';
  const countTxt = `${meta.nodeCount || 0} server${meta.nodeCount === 1 ? '' : 's'}`;
  const syncTxt = formatRelativeSec(meta.updatedAt);
  const intTxt = meta.updateIntervalHours ? `Every ${meta.updateIntervalHours}h` : 'Auto 12h';
  subInfo.textContent = `${countTxt} · Synced ${syncTxt} · ${intTxt}`;
  titleMeta.append(h3, subInfo);
  titleWrap.append(iconBox, titleMeta);

  const statusPill = document.createElement('span');
  if (meta.lastError) {
    statusPill.className = 'audit-pill FAIL';
    statusPill.textContent = 'SYNC ERROR';
    statusPill.title = meta.lastError;
  } else if (exp.expired) {
    statusPill.className = 'audit-pill FAIL';
    statusPill.textContent = 'EXPIRED';
  } else if (!enabled) {
    statusPill.className = 'audit-pill WARN';
    statusPill.textContent = 'PAUSED';
  } else {
    statusPill.className = 'audit-pill PASS';
    statusPill.textContent = 'ACTIVE';
  }
  head.append(titleWrap, statusPill);
  card.appendChild(head);

  const metrics = document.createElement('div');
  metrics.className = 'sub-metrics';

  const mUsed = document.createElement('div');
  mUsed.className = 'sub-metric';
  mUsed.innerHTML = `<span class="micro-cap">USED</span><strong class="mono"></strong><span class="srv-sub mono"></span>`;
  mUsed.querySelector('strong').textContent = hasUsage ? formatBytes(used) : '—';
  mUsed.querySelector('.srv-sub').textContent = hasUsage ? `↑ ${formatBytes(up)} · ↓ ${formatBytes(down)}` : 'No usage telemetry';

  const mRem = document.createElement('div');
  mRem.className = 'sub-metric';
  mRem.innerHTML = `<span class="micro-cap">REMAINING</span><strong class="mono"></strong><span class="srv-sub mono"></span>`;
  mRem.querySelector('strong').textContent = total > 0 ? formatBytes(remaining) : (hasUsage ? 'Unlimited' : '—');
  mRem.querySelector('.srv-sub').textContent = total > 0 ? `of ${formatBytes(total)} (${usedPct}%)` : 'Provider quota unstated';

  const mExp = document.createElement('div');
  mExp.className = 'sub-metric';
  mExp.innerHTML = `<span class="micro-cap">EXPIRES</span><strong></strong><span class="srv-sub"></span>`;
  const [expDays, expDate] = exp.label.includes(' · ') ? exp.label.split(' · ') : [exp.label, 'Validity'];
  const expStrong = mExp.querySelector('strong');
  expStrong.textContent = expDays;
  if (exp.expired) expStrong.style.color = 'var(--coral)';
  else if (exp.urgent) expStrong.style.color = 'var(--amber)';
  mExp.querySelector('.srv-sub').textContent = expDate;

  metrics.append(mUsed, mRem, mExp);
  card.appendChild(metrics);

  if (total > 0) {
    const track = document.createElement('div');
    track.className = 'quota-track';
    const fill = document.createElement('div');
    fill.className = `quota-fill${usedPct >= 95 ? ' danger' : usedPct >= 80 ? ' warn' : ''}`;
    fill.style.width = `${usedPct}%`;
    track.appendChild(fill);
    card.appendChild(track);
  }

  if (meta.lastError) {
    const errBox = document.createElement('div');
    errBox.className = 'notice danger';
    errBox.textContent = meta.lastError;
    card.appendChild(errBox);
  }

  const urlRow = document.createElement('div');
  urlRow.className = 'sub-url-row';
  const urlTxt = document.createElement('span');
  urlTxt.className = 'sub-url-text mono';
  urlTxt.textContent = url;
  const copyBtn = document.createElement('button');
  copyBtn.type = 'button';
  copyBtn.className = 'btn-sm';
  copyBtn.textContent = 'Copy';
  copyBtn.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(url);
      toast('Subscription URL copied');
    } catch {
      toast('Copy failed');
    }
  });
  urlRow.append(urlTxt, copyBtn);
  card.appendChild(urlRow);

  const actions = document.createElement('div');
  actions.className = 'row';
  actions.style.flexWrap = 'wrap';

  const leftBtns = document.createElement('div');
  leftBtns.className = 'card-head-actions';

  const syncBtn = document.createElement('button');
  syncBtn.type = 'button';
  syncBtn.className = 'btn-sm is-lime';
  syncBtn.textContent = 'Sync';
  syncBtn.addEventListener('click', () => runAction(async () => {
    render(await rpc('refreshSubscriptions', { url }));
    toast(`Synced ${titleText}`);
  }, { button: syncBtn, busyLabel: 'Syncing…' }));

  const toggleBtn = document.createElement('button');
  toggleBtn.type = 'button';
  toggleBtn.className = 'btn-sm';
  toggleBtn.textContent = enabled ? 'Pause' : 'Enable';
  toggleBtn.addEventListener('click', () => runAction(async () => {
    render(await rpc('updateSubscription', { patch: { url, enabled: !enabled } }));
    toast(enabled ? 'Subscription paused' : 'Subscription enabled');
  }));

  const editBtn = document.createElement('button');
  editBtn.type = 'button';
  editBtn.className = 'btn-sm';
  editBtn.textContent = 'Edit';
  editBtn.addEventListener('click', () => openEditSubModal(meta));

  leftBtns.append(syncBtn, toggleBtn, editBtn);

  if (meta.webPageUrl) {
    const webBtn = document.createElement('button');
    webBtn.type = 'button';
    webBtn.className = 'btn-sm';
    webBtn.textContent = 'Panel';
    webBtn.addEventListener('click', () => ext?.tabs?.create?.({ url: meta.webPageUrl }));
    leftBtns.appendChild(webBtn);
  }

  const delBtn = document.createElement('button');
  delBtn.type = 'button';
  delBtn.className = 'btn-sm is-danger';
  delBtn.textContent = 'Remove';
  delBtn.addEventListener('click', () => openRemoveSubModal(meta, titleText));

  actions.append(leftBtns, delBtn);
  card.appendChild(actions);
  return card;
}

function parseIceCandidate(cand) {
  const s = String(cand || '');
  const tokens = s.trim().split(/\s+/);
  const proto = (tokens[2] || '').toLowerCase();
  const addr = (tokens[4] || '').replace(/^\[|\]$/g, '');
  const typIdx = tokens.indexOf('typ');
  const type = typIdx >= 0 ? (tokens[typIdx + 1] || '').toLowerCase() : '';
  const isMdns = /\.local$/i.test(addr);
  return { raw: s, proto, addr, type, isMdns };
}

function evaluateWebRtcProbe(snap, probe) {
  if (!probe) return null;
  const raw = Array.isArray(probe) ? probe : (probe.raw || []);
  const parsed = raw.map(parseIceCandidate);
  const ba = snap?.browserAudit;
  const knownExitIp = (ba?.exitIp || (snap?.settings?.standaloneMode ? snap?.standalone?.exitIp : snap?.daemon?.exitIp) || '').trim();
  const knownDirectIp = (ba?.directIp || (snap?.settings?.standaloneMode ? snap?.standalone?.directIp : snap?.daemon?.directIp) || '').trim();

  const allSrflx = parsed.filter((c) => c.type === 'srflx' || c.type === 'prflx');
  const proxiedExitSrflx = knownExitIp ? allSrflx.filter((c) => c.addr === knownExitIp) : [];
  const realPublicLeaks = allSrflx.filter((c) => (
    knownDirectIp ? c.addr === knownDirectIp : (!knownExitIp || c.addr !== knownExitIp)
  )).map((c) => c.raw);
  const udpHostLeaks = parsed.filter((c) => c.type === 'host' && c.proto === 'udp' && !c.isMdns).map((c) => c.raw);
  const mdnsHosts = parsed.filter((c) => c.type === 'host' && c.isMdns).map((c) => c.raw);
  const rawHostIps = parsed.filter((c) => c.type === 'host' && !c.isMdns).map((c) => c.raw);
  const verify = ba?.webRtcVerify || null;
  const tabLeaks = verify?.webTabProbe?.tested ? Number(verify.webTabProbe.count || 0) : 0;

  if (!snap?.shieldActive || !snap?.settings?.shields?.webrtc) {
    const exposed = raw.length;
    return {
      status: exposed === 0 ? 'PASS' : 'FAIL',
      detail: exposed === 0 ? '0 host/srflx ICE candidates exposed' : `${exposed} candidate(s) exposed while unprotected`,
      summaryCount: exposed,
    };
  }

  const policyOk = !verify?.policyValue || verify.policyValue === 'disable_non_proxied_udp';
  const scriptOk = verify?.scriptRegistered !== false;
  // On websites, location-shield.js locks RTCPeerConnection to iceTransportPolicy:'relay' (0 candidates).
  // In chrome-extension://options.html itself, Chrome can exempt extension origin from disable_non_proxied_udp,
  // so webTabProbe + policyOk + scriptOk determine real website WebRTC leak status cleanly.
  const criticalCount = tabLeaks + (!policyOk ? (realPublicLeaks.length + udpHostLeaks.length) : 0);

  if (criticalCount > 0 || !policyOk || !scriptOk) {
    const reasons = [];
    if (tabLeaks > 0) reasons.push(`${tabLeaks} web-tab candidate(s)`);
    if (!policyOk) {
      reasons.push(`policy=${verify.policyValue}`);
      if (realPublicLeaks.length > 0) reasons.push(`${realPublicLeaks.length} srflx/prflx`);
    }
    if (!scriptOk) reasons.push('content shield unregistered');
    return {
      status: 'FAIL',
      detail: reasons.join(' · ') || 'WebRTC leak detected',
      summaryCount: criticalCount || realPublicLeaks.length || rawHostIps.length,
    };
  }

  const notes = [
    verify?.webTabProbe?.tested
      ? '0 candidates on live web tab'
      : proxiedExitSrflx.length > 0
        ? `WebRTC UDP proxied via ${knownExitIp}`
        : '0 leaks · MAIN-world relay shield + disable_non_proxied_udp active',
  ];
  if (verify?.webTabProbe?.tested) {
    notes.push('MAIN-world relay shield + disable_non_proxied_udp');
  } else if (realPublicLeaks.length > 0 || mdnsHosts.length > 0 || rawHostIps.length > 0) {
    notes.push('open any web tab to run live tab probe');
  }
  return {
    status: 'PASS',
    detail: notes.join(' · '),
    summaryCount: 0,
  };
}

function renderScorecard(snap, webrtcProbe) {
  const checks = [...(snap.browserAudit?.checks || [])];
  const rtcEval = evaluateWebRtcProbe(snap, webrtcProbe);
  if (rtcEval) {
    checks.push({
      id: 'webrtc_probe',
      label: 'WebRTC ICE Probe',
      status: rtcEval.status,
      detail: rtcEval.detail,
    });
  }
  if (snap.incognitoAllowed === false) {
    checks.push({ id: 'incognito', label: 'Private Windows', status: 'WARN', detail: '' });
  } else if (snap.incognitoAllowed === true) {
    checks.push({ id: 'incognito', label: 'Private Windows', status: 'PASS', detail: '' });
  }

  const passCount = checks.filter((c) => c.status === 'PASS').length;
  const failCount = checks.filter((c) => c.status === 'FAIL').length;
  const warnCount = checks.filter((c) => c.status === 'WARN').length;

  el.auditEmptyHint.classList.toggle('hidden', checks.length > 0);
  el.selfTestScorecard.innerHTML = '';

  if (checks.length === 0) {
    el.auditVerdictBadge.className = 'audit-hero-badge';
    el.auditVerdictBadge.textContent = 'READY';
    el.auditVerdictTitle.textContent = 'Zero-Leak Audit';
    el.auditVerdictSub.textContent = 'Run a live probe to verify exit IP, DNS resolver, timezone, locale, and WebRTC ICE exposure.';
  } else if (failCount > 0) {
    el.auditVerdictBadge.className = 'audit-hero-badge FAIL';
    el.auditVerdictBadge.textContent = `${failCount} LEAK${failCount > 1 ? 'S' : ''} FOUND`;
    el.auditVerdictTitle.textContent = 'Leak Risk Detected';
    el.auditVerdictSub.textContent = `${failCount} critical check(s) failed and ${passCount} passed.`;
  } else if (warnCount > 0) {
    el.auditVerdictBadge.className = 'audit-hero-badge WARN';
    el.auditVerdictBadge.textContent = `${passCount}/${checks.length} PASSED`;
    el.auditVerdictTitle.textContent = 'Shield Active with Notes';
    el.auditVerdictSub.textContent = `${warnCount} informational notice(s), zero leaks detected.`;
  } else {
    el.auditVerdictBadge.className = 'audit-hero-badge PASS';
    el.auditVerdictBadge.textContent = `${passCount}/${checks.length} VERIFIED`;
    el.auditVerdictTitle.textContent = 'Zero-Leak Shield Verified';
    el.auditVerdictSub.textContent = 'Exit IP, DNS resolver, timezone, locale, and WebRTC are aligned cleanly.';
  }

  const ba = snap.browserAudit;
  const exitIp = ba?.exitIp || (snap.settings.standaloneMode ? snap.standalone?.exitIp : snap.daemon?.exitIp);
  const directIp = ba?.directIp || (snap.settings.standaloneMode ? snap.standalone?.directIp : snap.daemon?.directIp);
  el.auditCompIpVal.textContent = exitIp || '—';
  el.auditCompIpSub.textContent = directIp
    ? (directIp === exitIp ? `Matches Direct IP (${directIp})` : `Direct ISP IP: ${directIp}`)
    : (exitIp ? 'Tunnel exit verified' : 'Run check to compare');

  el.auditCompDnsVal.textContent = ba?.dnsGeo ? ba.dnsGeo : (snap.shieldActive ? 'Tunnel DoH' : '—');
  el.auditCompDnsSub.textContent = ba?.dnsIp ? `Resolver IP ${ba.dnsIp}` : 'Remote resolution enforced';

  el.auditCompIdVal.textContent = `${snap.activeGeo?.timezone || 'UTC'} · ${snap.activeGeo?.locale || 'en-US'}`;
  el.auditCompIdSub.textContent = rtcEval
    ? `${rtcEval.summaryCount} exposed ICE leak${rtcEval.summaryCount === 1 ? '' : 's'}`
    : (snap.auditInProgress ? 'Running automatic leak check…' : 'Timezone & WebRTC guard active');

  for (const rawCheck of checks) {
    const c = humanizeCheck(rawCheck, LANG);
    const row = document.createElement('div');
    row.className = 'row item';
    row.style.padding = '11px 14px';

    const left = document.createElement('div');
    left.className = 'grow';
    const lbl = document.createElement('div');
    lbl.style.fontSize = '13.5px';
    lbl.style.fontWeight = '600';
    lbl.textContent = c.label;
    const det = document.createElement('div');
    det.style.fontSize = '12px';
    det.style.color = 'var(--muted)';
    det.textContent = c.detail;
    left.append(lbl, det);

    const bdg = document.createElement('span');
    bdg.className = `audit-pill ${c.status || 'WARN'}`;
    bdg.textContent = c.badge;

    if (rawCheck.id === 'startup_tz' && rawCheck.status === 'WARN' && !snap.settings.standaloneMode) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'btn-sm is-lime';
      btn.textContent = 'Relaunch shielded';
      btn.addEventListener('click', () => runAction(async () => {
        const res = await rpc('relaunchBrowserShielded', {});
        render(res);
      }, { button: btn, busyLabel: 'Relaunching…' }));
      row.append(left, btn, bdg);
    } else {
      row.append(left, bdg);
    }
    el.selfTestScorecard.appendChild(row);
  }
}

function getDisplayState(snap) {
  const { settings, daemon, standalone, activeGeo, killSwitchTripped } = snap;
  const activeErr = settings.standaloneMode ? standalone.error : daemon.error;
  const trans = snap.transition || pendingTransition;
  const reconnecting = Boolean(isBusy || snap.transition);
  const connected = Boolean(settings.wantProtected && !killSwitchTripped && !reconnecting);
  const hasErrorState = Boolean(!reconnecting && (killSwitchTripped || (!settings.wantProtected && activeErr)));

  const servers = Array.isArray(daemon.servers) ? daemon.servers : [];
  const transTarget = trans?.targetServer
    || (trans?.targetServerId ? servers.find((s) => s.id === trans.targetServerId) : null);
  const useStandalone = settings.standaloneMode && !transTarget;
  const storedSrv = !useStandalone ? servers.find((s) => s.id === daemon.mainServerId) : null;
  const activeSrv = transTarget || storedSrv || null;
  const inferredSrvCc = activeSrv ? detectServerCountry(activeSrv) : null;
  const liveGeo = useStandalone ? standalone.geo : daemon.geo;
  const destCountry = (connected && activeGeo?.country)
    || inferredSrvCc
    || (activeSrv ? null : (activeGeo?.country || settings.fallbackCountry || 'DE'));

  return { activeErr, trans, reconnecting, connected, hasErrorState, useStandalone, activeSrv, inferredSrvCc, liveGeo, destCountry };
}

function transitionStatusCopy(kind) {
  if (kind === 'switching') return 'Switching…';
  if (kind === 'disconnecting') return 'Disconnecting…';
  if (kind === 'probing') return 'Finding fastest…';
  return 'Connecting…';
}

function updateMapFromSnap(snap, hasErrorState = false) {
  const { connected, reconnecting, liveGeo, destCountry } = getDisplayState(snap);
  const originCountry = snap?.originCountry || snap?.daemon?.hostCountry || snap?.daemon?.directCountry || snap?.standalone?.directCountry || snap?.settings?.originCountry || null;

  updateHeroWorldMap({
    heroEl: el.heroSection,
    svgEl: el.heroWorldMap,
    destTagEl: el.heroDestCode,
    connected,
    reconnecting,
    hasError: hasErrorState,
    destCountry,
    originCountry,
    liveGeo: (connected || reconnecting) ? liveGeo : null,
    prevKeyRef: mapKeyRef,
  });
}

function render(snap) {
  lastSnap = snap;
  document.documentElement.lang = 'en';
  document.documentElement.dir = 'ltr';

  const { settings, daemon, standalone, browserFlavor, activeGeo, killSwitchTripped, shieldActive, proxyWarning } = snap;
  const servers = Array.isArray(daemon.servers) ? daemon.servers : [];
  const subs = Array.isArray(daemon.subscriptions) ? daemon.subscriptions : [];
  const subMetas = Array.isArray(daemon.subscriptionMeta) && daemon.subscriptionMeta.length > 0
    ? daemon.subscriptionMeta
    : subs.map((url) => ({ url, enabled: true, autoUpdate: true, nodeCount: 0 }));
  const favSet = new Set(settings.favoriteIds || []);

  const modeTag = (settings.mode || 'all') === 'all' ? 'ALL' : 'SPLIT';
  const exitLabel = settings.standaloneMode ? (standalone.exitIp || settings.proxyEndpoint) : (daemon.exitIp || 'READY');
  if (el.headerStatusText) {
    el.headerStatusText.textContent = 'created by vexor';
  }

  el.navServerCount.textContent = String(servers.length);
  el.navSubCount.textContent = String(subMetas.length);
  el.navModeBadge.textContent = modeTag;
  el.navModeBadge.classList.toggle('is-lime', (settings.mode || 'all') === 'all');

  const auditChecks = snap.browserAudit?.checks || [];
  const auditFail = auditChecks.some((c) => c.status === 'FAIL');
  const auditWarn = auditChecks.some((c) => c.status === 'WARN');
  el.navAuditDot.className = `nav-dot${auditChecks.length === 0 ? '' : auditFail ? ' danger' : auditWarn ? ' warn' : ' ok'}`;

  const {
    activeErr, trans, reconnecting, connected, hasErrorState, useStandalone, activeSrv, destCountry,
  } = getDisplayState(snap);

  renderGlobalBanner(snap, { activeErr, connected });

  const switchOn = trans?.kind === 'disconnecting'
    ? false
    : Boolean((settings.wantProtected && !killSwitchTripped) || trans?.targetServer || trans?.targetServerId || trans?.kind === 'connecting' || trans?.kind === 'switching');
  setSwitch(el.heroSwitch, switchOn);
  el.heroSwitch.classList.toggle('is-busy', reconnecting);
  el.heroSwitch.classList.toggle('is-error', hasErrorState);
  el.heroSwitch.disabled = reconnecting;

  el.heroLiveDot.classList.toggle('hidden', reconnecting);
  el.heroSpinner.classList.toggle('hidden', !reconnecting);

  el.heroStatusLabel.classList.remove('is-error', 'is-amber');
  if (reconnecting) {
    el.heroStatusChip.textContent = String(trans?.kind || 'connecting').toUpperCase();
    el.heroStatusLabel.textContent = transitionStatusCopy(trans?.kind);
    el.heroStatusLabel.classList.add('is-amber');
  } else if (hasErrorState) {
    el.heroStatusChip.textContent = killSwitchTripped ? 'BLOCKED' : 'FAILED';
    el.heroStatusLabel.textContent = killSwitchTripped ? 'Blocked' : 'Connection failed';
    el.heroStatusLabel.classList.add('is-error');
  } else if (connected) {
    el.heroStatusChip.textContent = 'PROTECTED';
    el.heroStatusLabel.textContent = 'Connected';
  } else {
    el.heroStatusChip.textContent = 'STANDBY';
    el.heroStatusLabel.textContent = 'Not protected';
  }
  ensureTimerLoop(Boolean(settings.wantProtected && !killSwitchTripped));

  const activeSrvInfo = activeSrv ? formatServerDisplay(activeSrv, servers) : null;
  el.sideConnPill.classList.toggle('is-on', connected);
  el.sideConnTitle.textContent = connected ? 'Protected' : reconnecting ? transitionStatusCopy(trans?.kind) : 'Not protected';
  el.sideConnSub.textContent = connected
    ? `${activeSrvInfo ? activeSrvInfo.title : (activeGeo?.country || 'Tunnel')}${exitLabel && exitLabel !== 'READY' ? ` · ${exitLabel}` : ''}`
    : (activeSrvInfo ? `Selected: ${activeSrvInfo.title}` : 'Local network · Direct');

  const geoSummary = activeGeo?.country
    ? `${countryLabel(activeGeo.country, LANG)} · ${activeGeo.timezone}`
    : (activeGeo?.timezone || 'UTC');
  const liveExitIp = useStandalone ? standalone.exitIp : daemon.exitIp;
  if (connected) {
    el.heroSubStatus.textContent = `${liveExitIp ? `${liveExitIp} · ` : ''}${geoSummary}`;
  } else if (reconnecting) {
    if (trans?.kind === 'probing') {
      el.heroSubStatus.textContent = 'Testing server latencies';
    } else if (trans?.kind === 'disconnecting') {
      el.heroSubStatus.textContent = 'Closing active tunnel';
    } else if (activeSrvInfo) {
      el.heroSubStatus.textContent = `${activeSrvInfo.title} · ${activeSrvInfo.subtitle}`;
    } else {
      el.heroSubStatus.textContent = countryLabel(destCountry, LANG);
    }
  } else {
    el.heroSubStatus.textContent = 'Local network · Direct';
  }

  if (useStandalone) {
    const rawProxy = String(settings.proxyEndpoint || '').trim();
    const proxyOk = isValidProxyEndpoint(rawProxy, settings.socksPort);
    const hasConfiguredProxy = proxyOk && Boolean(
      connected || (settings.setupDone && rawProxy !== '127.0.0.1:17990'),
    );
    if (hasConfiguredProxy) {
      const cc = activeGeo?.country || settings.fallbackCountry;
      setFlagOrGlobe(el.heroFlag, cc);
      const ccShort = cc ? countryLabel(cc, LANG).replace(/\s*\([^)]+\)$/, '') : '';
      el.heroLocationName.textContent = ccShort ? `Direct Proxy · ${ccShort}` : 'Direct Proxy';
      el.heroLocationSub.textContent = rawProxy;
      const ms = standalone.latencyMs;
      el.heroLatencyPill.className = `lat-pill mono${connected && typeof ms === 'number' ? ` ${latTone(ms)}` : ''}`;
      el.heroLatency.textContent = typeof ms === 'number' && ms > 0 ? `${ms} ms` : (connected ? 'Active' : '—');
    } else {
      setFlagOrGlobe(el.heroFlag, '');
      el.heroLocationName.textContent = 'Select location';
      el.heroLocationSub.textContent = 'Choose an exit server';
      el.heroLatencyPill.className = 'lat-pill mono';
      el.heroLatency.textContent = '—';
    }
  } else if (activeSrv && activeSrvInfo) {
    setFlagOrGlobe(el.heroFlag, activeSrvInfo.countryCode);
    el.heroLocationName.textContent = activeSrvInfo.title;
    el.heroLocationSub.textContent = activeSrvInfo.subtitle;
    const ms = activeSrv.latencyMs;
    const tone = latTone(ms);
    el.heroLatencyPill.className = `lat-pill mono${tone ? ` ${tone}` : ''}`;
    el.heroLatency.textContent = typeof ms === 'number' ? (ms < 0 ? 'Timeout' : `${ms} ms`) : '—';
  } else {
    setFlagOrGlobe(el.heroFlag, '');
    el.heroLocationName.textContent = 'Select location';
    el.heroLocationSub.textContent = 'Choose an exit server';
    el.heroLatencyPill.className = 'lat-pill mono';
    el.heroLatency.textContent = '—';
  }
  updateMapFromSnap(snap, hasErrorState);

  // Overview Luxury Dock
  el.telExitVal.textContent = connected ? (liveExitIp || 'Active tunnel') : 'Direct ISP';
  el.telExitSub.textContent = connected
    ? (activeSrvInfo ? `${activeSrvInfo.title} · ${activeSrvInfo.subtitle}` : geoSummary)
    : 'Local network bypass';

  const mode = settings.mode || 'all';
  const isAllMode = mode === 'all';
  el.telPolicySub.textContent = isAllMode
    ? `${settings.bypassDomains?.length || 0} Direct exception(s)`
    : `${settings.domains?.length || 0} tunnelled site(s)`;

  el.telAuditVal.className = 'ov-tile-val';
  const ksBtn = el.ovKillSwitchBtn;
  if (ksBtn) {
    if (killSwitchTripped) {
      ksBtn.dataset.action = 'unlock';
      setStatusBtnState(
        ksBtn,
        'Unlock Kill Switch',
        'ov-action-pill is-warn',
        'Kill Switch blocked tunnel sites — click to unlock and restore normal access',
      );
    } else if (settings.shields.killSwitch) {
      ksBtn.dataset.action = 'disable';
      setStatusBtnState(
        ksBtn,
        'Kill Switch Armed',
        'ov-action-pill is-lime',
        'Fail-closed browser Kill Switch is enabled — click to disable',
      );
    } else {
      ksBtn.dataset.action = 'enable';
      setStatusBtnState(
        ksBtn,
        'Enable Kill Switch',
        'ov-action-pill',
        'Click to block tunnelled sites automatically if proxy or Helper drops',
      );
    }
  }
  const guardBtn = el.ovGuardActionBtn;
  if (guardBtn) {
    guardBtn.dataset.action = 'audit';
    setStatusBtnState(guardBtn, 'Run Leak Check', 'ov-action-pill');
  }
  const browserNeedsRelaunch = auditChecks.some((c) => c.id === 'startup_tz' && c.status === 'WARN');
  if (killSwitchTripped) {
    el.telAuditVal.textContent = 'Kill Switch Locked';
    el.telAuditVal.classList.add('is-warn');
    el.telAuditSub.textContent = 'Tunnelled sites blocked until reconnected or unlocked';
    if (guardBtn) {
      guardBtn.dataset.action = 'unlock';
      setStatusBtnState(guardBtn, 'Unlock & Restore', 'ov-action-pill is-warn');
    }
  } else if (snap.auditInProgress) {
    el.telAuditVal.textContent = 'Checking Shields…';
    el.telAuditVal.classList.add('is-warn');
    el.telAuditSub.textContent = 'Verifying exit IP, DNS & WebRTC';
  } else if (auditChecks.length === 0) {
    el.telAuditVal.textContent = connected ? 'Protected' : 'Ready to Shield';
    el.telAuditSub.textContent = connected
      ? `${activeGeo?.timezone || 'UTC'} · WebRTC locked`
      : 'Timezone & WebRTC shield armed';
  } else if (auditFail > 0) {
    el.telAuditVal.textContent = 'Leak Detected';
    el.telAuditVal.classList.add('is-err');
    el.telAuditSub.textContent = 'Inspect Leak Audit to fix blocked item';
    if (guardBtn) {
      guardBtn.dataset.action = 'audit';
      setStatusBtnState(guardBtn, 'Inspect Leak', 'ov-action-pill is-warn');
    }
  } else if (browserNeedsRelaunch) {
    el.telAuditVal.textContent = 'Browser Needs Relaunch';
    el.telAuditVal.classList.add('is-warn');
    el.telAuditSub.textContent = 'Restart browser to clear cached startup TZ';
    if (guardBtn && !settings.standaloneMode) {
      guardBtn.dataset.action = 'relaunch';
      setStatusBtnState(guardBtn, 'Relaunch Shielded', 'ov-action-pill is-lime');
    }
  } else {
    const pCount = auditChecks.filter((c) => c.status === 'PASS').length;
    el.telAuditVal.textContent = connected ? `All ${pCount} Shields Active` : `${pCount}/${auditChecks.length} Passed`;
    el.telAuditVal.classList.add(auditWarn ? 'is-warn' : 'is-ok');
    el.telAuditSub.textContent = connected
      ? `${activeGeo?.timezone || 'UTC'} · WebRTC locked`
      : (auditWarn ? 'Check notes in Audit' : 'Zero leaks observed');
  }

  // Server lists (Servers page)
  const enrichedServers = servers.map((s) => ({ server: s, info: formatServerDisplay(s, servers) }));
  const srvQ = (el.srvSearch.value || '').trim().toLowerCase();
  el.srvFavFilterBtn.textContent = srvFavOnly ? 'All' : 'Favorites';
  el.srvFavFilterBtn.classList.toggle('active', srvFavOnly);
  const filteredSrv = enrichedServers.filter(({ server: s, info }) => {
    if (srvFavOnly && !favSet.has(s.id)) return false;
    if (!srvQ) return true;
    return `${info.title} ${info.subtitle} ${s.name} ${s.server} ${s.protocol}`.toLowerCase().includes(srvQ);
  });
  el.srvList.innerHTML = '';
  for (const { server: s } of filteredSrv) {
    el.srvList.appendChild(buildServerRow(s, snap, { showTrash: true }));
  }
  el.srvList.classList.toggle('hidden', filteredSrv.length === 0);
  el.srvNoServersMsg.classList.toggle('hidden', filteredSrv.length > 0);

  // Site rules policy + lists
  for (const b of [el.ovModeAllBtn, el.rulesModeAllBtn]) {
    b.classList.toggle('active', isAllMode);
    b.setAttribute('aria-pressed', String(isAllMode));
  }
  for (const b of [el.ovModeSplitBtn, el.rulesModeSplitBtn]) {
    b.classList.toggle('active', !isAllMode);
    b.classList.toggle('direct', !isAllMode);
    b.setAttribute('aria-pressed', String(!isAllMode));
  }
  const policyCopy = isAllMode
    ? 'All browser traffic uses VPN. Add Direct exceptions below.'
    : 'Only listed sites use VPN. Everything else stays direct.';
  el.rulesModeHint.textContent = policyCopy;
  el.presetBar.classList.toggle('hidden', isAllMode);
  el.addRuleInput.placeholder = isAllMode ? 'Bypass domain (e.g. bank.ir)' : 'Tunnel domain (e.g. claude.ai)';

  const activeList = isAllMode ? (settings.bypassDomains || []) : (settings.domains || []);
  const emptyRuleCopy = isAllMode ? 'No Direct exceptions — all sites use VPN.' : 'No rules added yet.';

  const rulesQ = (el.rulesSearch.value || '').trim().toLowerCase();
  const fullDomains = activeList.filter((d) => !rulesQ || d.toLowerCase().includes(rulesQ));
  el.rulesList.innerHTML = '';
  for (const d of fullDomains) {
    el.rulesList.appendChild(buildRuleRow(d, mode));
  }
  el.rulesList.classList.toggle('hidden', fullDomains.length === 0);
  el.rulesNoMsg.textContent = emptyRuleCopy;
  el.rulesNoMsg.classList.toggle('hidden', fullDomains.length > 0);

  // Subscriptions
  el.subsList.innerHTML = '';
  setSwitch(el.autoRefreshSwitch, settings.autoRefreshSubs !== false);
  el.refreshSubsBtn.disabled = subMetas.length === 0 || settings.standaloneMode;
  el.subsEmptyState.classList.toggle('hidden', subMetas.length > 0);
  for (const meta of subMetas) {
    el.subsList.appendChild(buildSubscriptionCard(meta));
  }

  // Settings & Shields
  setSwitch(el.shTimezone, settings.shields.timezone);
  setSwitch(el.shLocale, settings.shields.locale);
  setSwitch(el.shWebrtc, settings.shields.webrtc);
  setSwitch(el.shGeo, settings.shields.geo);
  setSwitch(el.shDns, settings.shields.dnsPredictionOff);
  setSwitch(el.shKillSwitch, settings.shields.killSwitch);
  if (!snap.shieldActive) {
    lastAutoProbeConnAt = 0;
    lastWebrtcProbe = null;
  }
  renderScorecard(snap, lastWebrtcProbe);
  if (snap.browserAudit && lastWebrtcProbe) {
    updateAuditLogOutput(snap, lastWebrtcProbe);
  } else if (!el.selfTestOut.textContent) {
    el.selfTestOut.textContent = tr(LANG, 'optSelfTestHint');
  }
  if (
    snap.shieldActive
    && snap.settings?.connectedAt
    && snap.browserAudit
    && !snap.auditInProgress
    && snap.settings.connectedAt !== lastAutoProbeConnAt
    && !autoProbeRunning
  ) {
    lastAutoProbeConnAt = snap.settings.connectedAt;
    autoProbeRunning = true;
    probeWebRtcCandidates().then((probe) => {
      lastWebrtcProbe = probe;
      if (lastSnap) {
        renderScorecard(lastSnap, probe);
        updateAuditLogOutput(lastSnap, probe);
      }
    }).catch(() => {}).finally(() => {
      autoProbeRunning = false;
    });
  }

  const useStandaloneMode = engineModeDraft !== null ? engineModeDraft : Boolean(settings.standaloneMode);
  el.engineHelperBtn.classList.toggle('active', !useStandaloneMode);
  el.engineProxyBtn.classList.toggle('active', useStandaloneMode);
  el.engineProxyBtn.classList.toggle('direct', useStandaloneMode);
  el.helperConfigWrap.classList.toggle('hidden', useStandaloneMode);
  el.helperConfigWrap.classList.toggle('is-online', Boolean(daemon.reachable));
  setStatusBtnState(el.wakeHelperBtn, daemon.reachable ? 'Restart Helper' : 'Start Helper', 'btn-sm');
  setStatusBtnState(el.autoPairBtn, daemon.reachable ? 'Re-pair host' : 'Auto-pair host', 'btn-sm');
  el.standaloneConfigWrap.classList.toggle('hidden', !useStandaloneMode);
  el.saveConnBtn.classList.toggle('hidden', !useStandaloneMode);
  el.engineModeHint.textContent = useStandaloneMode
    ? 'Routes traffic directly to an external SOCKS5 / HTTP / HTTPS proxy without starting the Helper.'
    : 'Uses the local Helper daemon for VLESS, VMess, Trojan, Shadowsocks, ping tests, and subscriptions.';

  if (settings.standaloneMode) {
    el.helperStatusPill.className = 'audit-pill WARN';
    el.helperStatusPill.textContent = 'DIRECT PROXY';
  } else if (daemon.reachable) {
    el.helperStatusPill.className = 'audit-pill PASS';
    el.helperStatusPill.textContent = 'HELPER ONLINE';
  } else {
    el.helperStatusPill.className = 'audit-pill FAIL';
    el.helperStatusPill.textContent = 'OFFLINE';
  }

  el.optProxyEndpoint.value = settings.proxyEndpoint || `127.0.0.1:${settings.socksPort}`;
  el.fallbackCountry.value = settings.fallbackCountry;
  el.controlPort.value = settings.controlPort;
  el.socksPort.value = settings.socksPort;
  el.httpPort.value = settings.httpPort;
  el.tokenInput.value = settings.token;
}

async function runAction(fn, opts = null) {
  if (isActionRunning) return;
  const transition = opts && 'transition' in opts
    ? opts.transition
    : (opts?.kind ? opts : null);
  const button = opts?.button || null;
  const busyLabel = opts?.busyLabel ?? 'Working…';

  isActionRunning = true;
  if (button) setButtonBusy(button, true, busyLabel);
  if (transition) {
    isBusy = true;
    pendingTransition = transition;
    if (lastSnap) render(lastSnap);
  }
  try {
    await fn();
  } catch (err) {
    showGlobalError(err?.message || String(err), true);
  } finally {
    if (button) setButtonBusy(button, false);
    isActionRunning = false;
    if (transition) {
      isBusy = false;
      pendingTransition = null;
      if (lastSnap) render(lastSnap);
    }
  }
}

el.heroLocationBtn.addEventListener('click', () => setPage('servers'));

el.heroSwitch.addEventListener('click', () => {
  const wantDisconnect = Boolean(lastSnap?.settings?.wantProtected);
  runAction(
    async () => render(await rpc(wantDisconnect ? 'disconnect' : 'connect')),
    { transition: { kind: wantDisconnect ? 'disconnecting' : 'connecting' } },
  );
});

function wirePingBtn(btn, selectFastest) {
  btn.addEventListener('click', () => {
    if (selectFastest) setPage('overview');
    runAction(async () => {
      render(await rpc('pingServers', { selectFastest }));
      toast(selectFastest ? 'Selected fastest server' : 'Latencies updated');
    }, {
      transition: selectFastest ? { kind: 'probing' } : null,
      button: btn,
      busyLabel: selectFastest ? 'Checking…' : 'Pinging…',
    });
  });
}
wirePingBtn(el.ovPingBtn, false);
wirePingBtn(el.srvPingBtn, false);
wirePingBtn(el.ovFastestBtn, true);
wirePingBtn(el.srvFastestBtn, true);

el.ovKillSwitchBtn?.addEventListener('click', () => {
  const act = el.ovKillSwitchBtn?.dataset.action || 'enable';
  if (act === 'unlock') {
    runAction(async () => {
      render(await rpc('disconnect'));
      toast('Kill Switch unlocked and normal access restored');
    }, { button: el.ovKillSwitchBtn, busyLabel: 'Unlocking…' });
    return;
  }
  const nextKillSwitch = act === 'enable';
  runAction(async () => {
    const curShields = lastSnap?.settings?.shields || {};
    render(await rpc('updateConfig', { patch: { shields: { ...curShields, killSwitch: nextKillSwitch } } }));
    toast(nextKillSwitch ? 'Fail-Closed Kill Switch armed' : 'Fail-Closed Kill Switch disabled');
  }, { button: el.ovKillSwitchBtn, busyLabel: nextKillSwitch ? 'Arming…' : 'Disabling…' });
});

el.ovGuardActionBtn?.addEventListener('click', () => {
  const act = el.ovGuardActionBtn?.dataset.action || 'audit';
  if (act === 'unlock') {
    runAction(async () => {
      render(await rpc('disconnect'));
      toast('Kill Switch unlocked and normal access restored');
    }, { button: el.ovGuardActionBtn, busyLabel: 'Unlocking…' });
    return;
  }
  if (act === 'relaunch') {
    runAction(async () => {
      const res = await rpc('relaunchBrowserShielded', {});
      render(res);
      toast(`Relaunched PID ${res.launched?.pid}`);
    }, { button: el.ovGuardActionBtn, busyLabel: 'Relaunching…' });
    return;
  }
  setPage('audit');
  el.selfTestBtn?.click();
});

el.srvSearch.addEventListener('input', () => { if (lastSnap) render(lastSnap); });
el.rulesSearch.addEventListener('input', () => { if (lastSnap) render(lastSnap); });
el.srvFavFilterBtn.addEventListener('click', () => {
  srvFavOnly = !srvFavOnly;
  if (lastSnap) render(lastSnap);
});

[el.ovModeAllBtn, el.rulesModeAllBtn].forEach((btn) => {
  btn.addEventListener('click', () => {
    if ((lastSnap?.settings?.mode || 'all') === 'all') return;
    runAction(async () => render(await rpc('setMode', { mode: 'all' })));
  });
});
[el.ovModeSplitBtn, el.rulesModeSplitBtn].forEach((btn) => {
  btn.addEventListener('click', () => {
    if ((lastSnap?.settings?.mode || 'all') === 'split') return;
    runAction(async () => render(await rpc('setMode', { mode: 'split' })));
  });
});

el.exportSitesBtn.addEventListener('click', async () => {
  try {
    const cfg = await rpc('exportRulesConfig');
    const blob = new Blob([JSON.stringify(cfg, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'perroute-rules.json';
    a.click();
    URL.revokeObjectURL(url);
  } catch (err) {
    showGlobalError(err.message, true);
  }
});

el.importSitesBtn.addEventListener('click', () => el.importSitesFile.click());
el.importSitesFile.addEventListener('change', async () => {
  const file = el.importSitesFile.files?.[0];
  el.importSitesFile.value = '';
  if (!file) return;
  runAction(async () => {
    const jsonText = await file.text();
    const snap = await rpc('importRulesConfig', { jsonText });
    render(snap);
    toast('Site rules imported');
  });
});

el.refreshSubsBtn.addEventListener('click', () => runAction(async () => {
  render(await rpc('refreshSubscriptions'));
  toast('Subscriptions synced');
}, { button: el.refreshSubsBtn, busyLabel: 'Syncing…' }));

function openImportModal() {
  el.importDialog.showModal();
  el.importInput.focus();
}
[el.openImportBtn, el.srvImportBtn, el.addSubBtn, el.subsEmptyAddBtn].forEach((b) => {
  b.addEventListener('click', openImportModal);
});
el.importCancelBtn.addEventListener('click', () => el.importDialog.close());

async function runImport(andConnect = false) {
  const raw = el.importInput.value.trim();
  if (!raw) return;
  if (andConnect) {
    el.importDialog.close();
    setPage('overview');
  }
  await runAction(async () => {
    const parsed = classifyConnectionInput(raw);
    if (parsed.kind === 'empty') return;
    let snap;
    if (parsed.kind === 'proxy') {
      snap = await rpc('updateConfig', {
        patch: {
          standaloneMode: true,
          setupDone: true,
          proxyEndpoint: parsed.proxyEndpoint,
          fallbackCountry: el.fallbackCountry.value || 'DE',
        },
      });
      if (andConnect) snap = await rpc('connect');
      toast(parsed.proxyEndpoint);
    } else {
      if (lastSnap?.settings?.standaloneMode) {
        await rpc('updateConfig', { patch: { standaloneMode: false } });
      }
      const payload = parsed.kind === 'engine-sub'
        ? { subscriptionUrl: parsed.subscriptionUrl }
        : { links: parsed.links };
      snap = await rpc('importServers', { payload });
      const count = snap.imported ?? 0;
      if (andConnect) snap = await rpc('connect');
      toast(`${count} imported`);
    }
    el.importInput.value = '';
    if (el.importDialog.open) el.importDialog.close();
    render(snap);
  }, {
    transition: andConnect ? { kind: 'connecting' } : null,
    button: andConnect ? el.importConnectBtn : el.importSaveBtn,
    busyLabel: 'Importing…',
  });
}

el.importSaveBtn.addEventListener('click', () => runImport(false));
el.importConnectBtn.addEventListener('click', () => runImport(true));

function openAddRuleModal() {
  el.addRuleDialog.showModal();
  el.addRuleInput.focus();
}
[el.ovAddRuleBtn, el.rulesAddBtn].filter(Boolean).forEach((b) => b.addEventListener('click', openAddRuleModal));
el.addRuleCancelBtn.addEventListener('click', () => el.addRuleDialog.close());
el.addRuleForm.addEventListener('submit', (ev) => {
  ev.preventDefault();
  const raw = el.addRuleInput.value.trim();
  if (!raw) return;
  const cmd = (lastSnap?.settings?.mode || 'all') === 'all' ? 'addBypassDomain' : 'addDomain';
  runAction(async () => {
    const snap = await rpc(cmd, { domain: raw });
    el.addRuleInput.value = '';
    el.addRuleDialog.close();
    render(snap);
    toast(raw);
  });
});

function openEditSubModal(meta) {
  el.editSubOrigUrl.value = meta.url || '';
  el.editSubName.value = meta.name || '';
  el.editSubUrl.value = meta.url || '';
  setSwitch(el.editSubEnabled, meta.enabled !== false);
  setSwitch(el.editSubAutoUpdate, meta.autoUpdate !== false);
  setSwitch(el.editSubRefreshNow, false);
  el.editSubDialog.showModal();
  el.editSubName.focus();
}

el.editSubCancelBtn.addEventListener('click', () => el.editSubDialog.close());
el.editSubForm.addEventListener('submit', (ev) => {
  ev.preventDefault();
  const origUrl = el.editSubOrigUrl.value.trim();
  const newUrl = el.editSubUrl.value.trim();
  if (!origUrl || !newUrl) return;
  runAction(async () => {
    const snap = await rpc('updateSubscription', {
      patch: {
        url: origUrl,
        newUrl,
        name: el.editSubName.value.trim(),
        enabled: getSwitch(el.editSubEnabled),
        autoUpdate: getSwitch(el.editSubAutoUpdate),
        refresh: getSwitch(el.editSubRefreshNow),
      },
    });
    el.editSubDialog.close();
    render(snap);
    toast('Subscription updated');
  }, { button: el.editSubSaveBtn, busyLabel: 'Saving…' });
});

function openRemoveSubModal(meta, label) {
  el.removeSubUrl.value = meta.url || '';
  el.removeSubPrompt.textContent = `Remove "${label}" from saved subscriptions?`;
  setSwitch(el.removeSubWithServers, true);
  el.removeSubDialog.showModal();
}

el.removeSubCancelBtn.addEventListener('click', () => el.removeSubDialog.close());
el.removeSubForm.addEventListener('submit', (ev) => {
  ev.preventDefault();
  const url = el.removeSubUrl.value.trim();
  if (!url) return;
  const removeServers = getSwitch(el.removeSubWithServers);
  runAction(async () => {
    const snap = await rpc('removeSubscription', { url, removeServers });
    el.removeSubDialog.close();
    render(snap);
    toast('Subscription removed');
  }, { button: el.removeSubConfirmBtn, busyLabel: 'Removing…' });
});

el.resetSettingsBtn?.addEventListener('click', () => runAction(async () => {
  engineModeDraft = null;
  const snap = await rpc('resetSettings');
  render(snap);
  toast('Settings reset to defaults');
}, { button: el.resetSettingsBtn, busyLabel: 'Resetting…' }));

el.saveShieldsBtn.addEventListener('click', () => persistShields('Shield settings synced', el.saveShieldsBtn));

el.launchCleanBrowserBtn.addEventListener('click', () => runAction(async () => {
  const res = await rpc('launchCleanBrowser', { target: 'browser' });
  render(res);
  toast(`Launched PID ${res.launched?.pid}`);
}, { button: el.launchCleanBrowserBtn, busyLabel: 'Launching…' }));

el.relaunchBrowserBtn.addEventListener('click', () => runAction(async () => {
  const res = await rpc('relaunchBrowserShielded', {});
  render(res);
  toast(`Relaunched PID ${res.launched?.pid}`);
}, { button: el.relaunchBrowserBtn, busyLabel: 'Relaunching…' }));

el.openExtPermBtn.addEventListener('click', async () => {
  if (lastSnap?.browserFlavor === 'firefox') {
    toast(tr(LANG, 'incognitoHelpFirefox'));
    return;
  }
  const extId = ext?.runtime?.id;
  if (extId && ext?.tabs?.create) {
    await ext.tabs.create({ url: `chrome://extensions/?id=${extId}` });
  }
});

async function probeWebRtcCandidates() {
  if (typeof RTCPeerConnection !== 'function') {
    return { raw: [], publicLeaks: [], udpLeaks: [], rawHostIps: [], mdnsHosts: [], unsupported: true };
  }
  const byKey = new Map();
  const addCand = (line) => {
    const clean = String(line || '').replace(/^a=/i, '').trim();
    if (!clean) return;
    const key = clean.replace(/\s+ufrag\s+\S+/i, '');
    if (!byKey.has(key)) byKey.set(key, clean);
  };
  const pc = new RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] });
  pc.createDataChannel('probe');
  pc.onicecandidate = (ev) => {
    if (ev?.candidate?.candidate) addCand(ev.candidate.candidate);
  };
  try {
    const offer = await pc.createOffer();
    await pc.setLocalDescription(offer);
    await new Promise((r) => setTimeout(r, 900));
    const sdp = pc.localDescription?.sdp || '';
    for (const line of sdp.split(/\r?\n/)) {
      if (/^a=candidate:/i.test(line)) addCand(line);
    }
  } catch {
    /* ignore */
  } finally {
    pc.close();
  }
  const raw = [...byKey.values()];
  const parsed = raw.map(parseIceCandidate);
  return {
    raw,
    publicLeaks: parsed.filter((c) => c.type === 'srflx' || c.type === 'prflx').map((c) => c.raw),
    udpLeaks: parsed.filter((c) => c.proto === 'udp' && c.type !== 'relay').map((c) => c.raw),
    rawHostIps: parsed.filter((c) => c.type === 'host' && !c.isMdns).map((c) => c.raw),
    mdnsHosts: parsed.filter((c) => c.type === 'host' && c.isMdns).map((c) => c.raw),
  };
}

function updateAuditLogOutput(snap, webrtcProbe) {
  const ba = snap.browserAudit;
  const exitIp = ba?.exitIp || (snap.settings.standaloneMode ? (snap.standalone?.exitIp || 'n/a') : (snap.daemon.exitIp || 'n/a'));
  const directIp = ba?.directIp || (snap.settings.standaloneMode ? (snap.standalone?.directIp || 'n/a') : (snap.daemon.directIp || 'n/a'));
  const engineLine = snap.settings.standaloneMode
    ? `Proxy Endpoint : ${snap.settings.proxyEndpoint}`
    : `Helper Engine  : ${snap.daemon.reachable ? `Reachable (connected=${snap.daemon.connected}, protected=${snap.daemon.protected})` : `Offline (${snap.daemon.error || 'n/a'})`}`;
  const rtcEval = evaluateWebRtcProbe(snap, webrtcProbe);
  const v = ba?.webRtcVerify;
  const verifyTag = v
    ? `policy=${v.policyValue || 'n/a'}, shieldScript=${v.scriptRegistered === true ? 'registered' : v.scriptRegistered === false ? 'missing' : 'n/a'}${v.webTabProbe?.tested ? `, webTab=${v.webTabProbe.count}` : ''}`
    : 'n/a';
  const dnsCheck = (ba?.checks || []).find((c) => c.id === 'dns_leak');
  const dnsSummary = ba?.dnsGeo
    ? `${ba.dnsGeo}${ba.dnsIp ? ` (${ba.dnsIp})` : ''}`
    : (dnsCheck?.detail || 'n/a');
  const lines = [
    `Browser Flavor : ${snap.browserFlavor} (Incognito: ${snap.incognitoAllowed === true ? 'Allowed' : snap.incognitoAllowed === false ? 'Disabled' : 'n/a'})`,
    `Routing Mode   : ${snap.settings.mode} (Protected: ${snap.shieldActive})`,
    `Kill Switch    : ${snap.killSwitchTripped ? 'TRIPPED (Blocked)' : (snap.settings.shields.killSwitch ? 'Armed' : 'Disabled')}`,
    `Active Shield  : TZ=${snap.activeGeo.timezone}, Locale=${snap.activeGeo.locale}, Accept-Language=${snap.activeGeo.acceptLanguage}`,
    engineLine,
    `Exit / Direct  : Exit=${exitIp} | Direct=${directIp}`,
    `DNS Resolver   : ${dnsSummary}`,
    `WebRTC Guard   : ${verifyTag}`,
    `WebRTC Probe   : ${rtcEval ? `${rtcEval.status} — ${rtcEval.detail}` : 'n/a'}`,
  ];
  for (const c of (webrtcProbe?.raw || [])) lines.push(`  ext cand: ${c}`);
  const findings = snap.settings.standaloneMode ? (snap.standalone?.findings || []) : (snap.daemon.findings || []);
  for (const f of findings) {
    lines.push(`Finding [${f.severity}]: ${f.code} - ${f.message}`);
  }
  el.selfTestOut.textContent = lines.join('\n');
}

el.selfTestBtn.addEventListener('click', () => runAction(async () => {
  el.selfTestOut.textContent = tr(LANG, 'optRunningTest');
  const snap = await rpc('leakAudit');
  const webrtcProbe = await probeWebRtcCandidates();
  lastWebrtcProbe = webrtcProbe;
  if (snap?.settings?.connectedAt) lastAutoProbeConnAt = snap.settings.connectedAt;
  renderScorecard(snap, webrtcProbe);
  updateAuditLogOutput(snap, webrtcProbe);
  render(snap);
}, { button: el.selfTestBtn, busyLabel: 'Checking leaks…' }));

el.copyAuditLogBtn.addEventListener('click', async () => {
  try {
    await navigator.clipboard.writeText(el.selfTestOut.textContent || '');
    toast('Audit report copied');
  } catch {
    toast('Copy failed');
  }
});

el.engineHelperBtn.addEventListener('click', () => {
  engineModeDraft = false;
  if (lastSnap?.settings?.standaloneMode) {
    runAction(async () => {
      render(await rpc('updateConfig', { patch: { standaloneMode: false } }));
      engineModeDraft = null;
      toast('Switched to Egress Helper');
    });
  } else if (lastSnap) {
    render(lastSnap);
  }
});
el.engineProxyBtn.addEventListener('click', () => {
  engineModeDraft = true;
  if (lastSnap) render(lastSnap);
});

el.fallbackCountry.addEventListener('change', () => runAction(async () => {
  const snap = await rpc('updateConfig', {
    patch: { fallbackCountry: el.fallbackCountry.value },
  });
  render(snap);
  toast('Fallback region updated');
}));

el.saveConnBtn.addEventListener('click', () => runAction(async () => {
  const standalone = engineModeDraft !== null ? engineModeDraft : Boolean(lastSnap?.settings?.standaloneMode);
  const rawProxy = el.optProxyEndpoint.value.trim();
  const patch = {
    standaloneMode: standalone,
    fallbackCountry: el.fallbackCountry.value,
  };
  if (standalone || isValidProxyEndpoint(rawProxy, lastSnap?.settings?.socksPort)) {
    patch.proxyEndpoint = rawProxy;
  }
  const snap = await rpc('updateConfig', { patch });
  engineModeDraft = null;
  render(snap);
  toast('Connection settings saved');
}, { button: el.saveConnBtn, busyLabel: 'Saving…' }));

el.savePortsBtn.addEventListener('click', () => runAction(async () => {
  const snap = await rpc('updateConfig', {
    patch: {
      controlPort: Number(el.controlPort.value) || 17999,
      socksPort: Number(el.socksPort.value) || 17990,
      httpPort: Number(el.httpPort.value) || 17991,
      token: el.tokenInput.value.trim(),
    },
  });
  render(snap);
  toast('Ports & token updated');
}, { button: el.savePortsBtn, busyLabel: 'Applying…' }));

el.wakeHelperBtn.addEventListener('click', () => runAction(async () => {
  engineModeDraft = false;
  render(await rpc('wakeEngine'));
  toast('Helper check finished');
}, { button: el.wakeHelperBtn, busyLabel: 'Starting…' }));

el.autoPairBtn.addEventListener('click', () => runAction(async () => {
  engineModeDraft = false;
  render(await rpc('autoPair'));
  toast('Paired with Helper');
}, { button: el.autoPairBtn, busyLabel: 'Pairing…' }));

window.addEventListener('resize', () => {
  if (lastSnap && activePage === 'overview') updateMapFromSnap(lastSnap);
});

subscribeStateUpdates((snap) => {
  render(snap);
});

rpc('getSnapshot').then(render).catch((err) => showGlobalError(err.message, true));
