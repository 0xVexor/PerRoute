import { classifyConnectionInput, hostMatchesRule, isValidProxyEndpoint } from '../shared/rules.js';
import { GEO_PRESETS } from '../shared/tz-math.js';
import { countryLabel, humanizeCheck, tr } from './i18n.js';
import { cleanHostFromUrl, ext, getActiveTab, rpc, setButtonBusy, subscribeStateUpdates } from './ui-common.js';
import {
  detectServerCountry,
  flagForCountry,
  formatDuration,
  formatServerDisplay,
  makeCheckCircleSvg,
  makeFlagSvg,
  makeGlobeSvg,
  makeStarSvg,
  makeTrashSvg,
  populateWorldMapSvg,
  updateHeroWorldMap,
} from './world-map.js';

const LANG = 'en';

function detectOsKey() {
  const ua = (navigator.userAgent || '').toLowerCase();
  if (ua.includes('win')) return 'helperGuideWin';
  if (ua.includes('mac')) return 'helperGuideMac';
  return 'helperGuideLinux';
}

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
  headerBrand: document.getElementById('headerBrand'),
  headerBackBtn: document.getElementById('headerBackBtn'),
  navLeakBtn: document.getElementById('navLeakBtn'),
  openOptionsBtn: document.getElementById('openOptionsBtn'),
  screenHome: document.getElementById('screenHome'),
  screenServers: document.getElementById('screenServers'),
  screenRules: document.getElementById('screenRules'),
  screenLeak: document.getElementById('screenLeak'),
  onboardingCard: document.getElementById('onboardingCard'),
  onboardingInput: document.getElementById('onboardingInput'),
  onboardingConnectBtn: document.getElementById('onboardingConnectBtn'),
  heroSection: document.getElementById('heroSection'),
  worldMapSvg: document.getElementById('worldMapSvg'),
  destCodeTag: document.getElementById('destCodeTag'),
  statusPill: document.getElementById('statusPill'),
  liveDot: document.getElementById('liveDot'),
  statusSpinner: document.getElementById('statusSpinner'),
  statusChip: document.getElementById('statusChip'),
  statusLabel: document.getElementById('statusLabel'),
  powerToggle: document.getElementById('powerToggle'),
  sessionTimer: document.getElementById('sessionTimer'),
  heroRegionDot: document.getElementById('heroRegionDot'),
  heroMetaText: document.getElementById('heroMetaText'),
  heroRetryBtn: document.getElementById('heroRetryBtn'),
  openServersBtn: document.getElementById('openServersBtn'),
  homeFlag: document.getElementById('homeFlag'),
  homeServerName: document.getElementById('homeServerName'),
  homeServerSub: document.getElementById('homeServerSub'),
  homeLatencyPill: document.getElementById('homeLatencyPill'),
  homeLatency: document.getElementById('homeLatency'),
  noticeWrap: document.getElementById('noticeWrap'),
  bannerBox: document.getElementById('bannerBox'),
  killSwitchCard: document.getElementById('killSwitchCard'),
  unlockKillSwitchBtn: document.getElementById('unlockKillSwitchBtn'),
  reloadTabsCard: document.getElementById('reloadTabsCard'),
  reloadTabsTitle: document.getElementById('reloadTabsTitle'),
  reloadOpenTabsBtn: document.getElementById('reloadOpenTabsBtn'),
  relaunchBrowserCard: document.getElementById('relaunchBrowserCard'),
  relaunchBrowserBtn: document.getElementById('relaunchBrowserBtn'),
  incognitoCard: document.getElementById('incognitoCard'),
  openExtSettingsBtn: document.getElementById('openExtSettingsBtn'),
  helperGuideCard: document.getElementById('helperGuideCard'),
  helperGuideTitle: document.getElementById('helperGuideTitle'),
  helperGuideBody: document.getElementById('helperGuideBody'),
  wakeEngineBtn: document.getElementById('wakeEngineBtn'),
  siteCard: document.getElementById('siteCard'),
  siteIconBadge: document.getElementById('siteIconBadge'),
  currentSiteName: document.getElementById('currentSiteName'),
  currentSiteSub: document.getElementById('currentSiteSub'),
  siteVpnBtn: document.getElementById('siteVpnBtn'),
  siteDirectBtn: document.getElementById('siteDirectBtn'),
  cleanSiteBtn: document.getElementById('cleanSiteBtn'),
  navRulesBtn: document.getElementById('navRulesBtn'),
  footerModeBadge: document.getElementById('footerModeBadge'),
  serverSearchInput: document.getElementById('serverSearchInput'),
  favFilterBtn: document.getElementById('favFilterBtn'),
  pingServersBtn: document.getElementById('pingServersBtn'),
  fastestServerBtn: document.getElementById('fastestServerBtn'),
  serverList: document.getElementById('serverList'),
  noServersMsg: document.getElementById('noServersMsg'),
  proxyConfigCard: document.getElementById('proxyConfigCard'),
  proxyEndpointInput: document.getElementById('proxyEndpointInput'),
  standaloneCountry: document.getElementById('standaloneCountry'),
  importRow: document.getElementById('importRow'),
  quickImportInput: document.getElementById('quickImportInput'),
  quickImportBtn: document.getElementById('quickImportBtn'),
  quickImportErr: document.getElementById('quickImportErr'),
  toggleImportBtn: document.getElementById('toggleImportBtn'),
  ruleModeAllBtn: document.getElementById('ruleModeAllBtn'),
  ruleModeSplitBtn: document.getElementById('ruleModeSplitBtn'),
  rulesModeHint: document.getElementById('rulesModeHint'),
  siteSearchInput: document.getElementById('siteSearchInput'),
  rulesList: document.getElementById('rulesList'),
  noRulesMsg: document.getElementById('noRulesMsg'),
  addRuleRow: document.getElementById('addRuleRow'),
  newRuleInput: document.getElementById('newRuleInput'),
  saveNewRuleBtn: document.getElementById('saveNewRuleBtn'),
  auditRows: document.getElementById('auditRows'),
  rerunAuditBtn: document.getElementById('rerunAuditBtn'),
};

for (const [code, info] of Object.entries(GEO_PRESETS)) {
  const opt = document.createElement('option');
  opt.value = code;
  opt.textContent = `${code} · ${info.label}`;
  opt.title = `${info.label} (${info.timezone})`;
  el.standaloneCountry.appendChild(opt);
}

let currentTabId = null;
let currentTabUrl = null;
let lastSnap = null;
let activeScreen = 'home';
let isBusy = false;
let isActionRunning = false;
let pendingTransition = null;
let favOnly = false;
let importOpen = false;
let timerInterval = null;
const mapKeyRef = { value: '' };

populateWorldMapSvg(el.worldMapSvg);

function setFlagOrGlobe(container, ccOrFlag) {
  container.innerHTML = '';
  container.appendChild(makeFlagSvg(ccOrFlag));
}

function updateTimerText() {
  const active = Boolean(lastSnap?.settings?.wantProtected && !lastSnap?.killSwitchTripped && lastSnap?.settings?.connectedAt);
  el.sessionTimer.classList.toggle('hidden', !active);
  el.heroRegionDot.classList.toggle('hidden', !active);
  if (!active) return;
  el.sessionTimer.textContent = formatDuration(Date.now() - lastSnap.settings.connectedAt);
}

function ensureTimerLoop(active) {
  if (active && !timerInterval) {
    timerInterval = setInterval(updateTimerText, 1000);
  } else if (!active && timerInterval) {
    clearInterval(timerInterval);
    timerInterval = null;
  }
  updateTimerText();
}

function showScreen(name) {
  activeScreen = name;
  const isHome = name === 'home';

  el.headerBrand.classList.toggle('hidden', !isHome);
  el.headerBackBtn.classList.toggle('hidden', isHome);

  el.screenHome.classList.toggle('hidden', name !== 'home');
  el.screenServers.classList.toggle('hidden', name !== 'servers');
  el.screenRules.classList.toggle('hidden', name !== 'rules');
  el.screenLeak.classList.toggle('hidden', name !== 'leak');

  if (lastSnap) {
    if (name === 'home') requestAnimationFrame(() => updateMapFromSnap(lastSnap));
    if (name === 'servers') renderServersScreen(lastSnap);
    if (name === 'rules') renderRulesScreen(lastSnap);
    if (name === 'leak') renderLeakScreen(lastSnap);
  }
}

function setBusy(busy, transition = null) {
  isBusy = busy;
  pendingTransition = busy ? transition : null;
  if (lastSnap) render(lastSnap);
}

function makeShieldCheckSvg() {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.9');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', 'lucide');
  svg.innerHTML = '<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/><path d="m9 12 2 2 4-4"/>';
  return svg;
}

function makeRadioCheck(active) {
  const radio = document.createElement('span');
  radio.className = `srv-radio${active ? ' active' : ''}`;
  radio.setAttribute('aria-hidden', 'true');
  if (active) radio.appendChild(makeCheckCircleSvg());
  return radio;
}

function renderServersScreen(snap) {
  const { settings, daemon } = snap;
  const query = (el.serverSearchInput.value || '').trim().toLowerCase();
  const servers = Array.isArray(daemon.servers) ? daemon.servers : [];
  const favSet = new Set(settings.favoriteIds || []);

  el.favFilterBtn.textContent = favOnly ? 'All' : 'Favorites';
  el.favFilterBtn.classList.toggle('active', favOnly);

  const enriched = servers.map((s) => ({ server: s, info: formatServerDisplay(s, servers) }));
  const filtered = enriched.filter(({ server: s, info }) => {
    if (favOnly && !favSet.has(s.id)) return false;
    if (!query) return true;
    return `${info.title} ${info.subtitle} ${s.name} ${s.server} ${s.protocol}`.toLowerCase().includes(query);
  });

  el.serverList.innerHTML = '';
  for (const { server: s, info } of filtered) {
    const isChosen = !settings.standaloneMode && s.id === daemon.mainServerId;
    const isFav = favSet.has(s.id);

    const row = document.createElement('div');
    row.className = `item srv-row${isChosen ? ' chosen' : ''}`;

    const mainBtn = document.createElement('button');
    mainBtn.type = 'button';
    mainBtn.className = 'srv-row-main';

    const flagBadge = document.createElement('span');
    flagBadge.className = 'flag-badge';
    flagBadge.setAttribute('aria-hidden', 'true');
    setFlagOrGlobe(flagBadge, info.countryCode);

    const meta = document.createElement('span');
    meta.className = 'srv-meta';
    const title = document.createElement('span');
    title.className = 'srv-title';
    title.textContent = info.title;
    const sub = document.createElement('span');
    sub.className = 'srv-sub';
    sub.textContent = info.subtitle;
    meta.append(title, sub);

    mainBtn.append(flagBadge, meta);
    mainBtn.addEventListener('click', () => {
      const wasConnected = Boolean(settings.wantProtected && !snap.killSwitchTripped);
      showScreen('home');
      runAction(async () => {
        if (settings.standaloneMode) {
          await rpc('updateConfig', { patch: { standaloneMode: false } });
        }
        render(await rpc('selectServer', { id: s.id }));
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
    starBtn.className = 'item-icon-btn';
    starBtn.setAttribute('aria-label', isFav ? 'Remove favorite' : 'Favorite server');
    starBtn.setAttribute('aria-pressed', String(isFav));
    starBtn.appendChild(makeStarSvg(isFav));
    starBtn.addEventListener('click', (ev) => {
      ev.stopPropagation();
      runAction(async () => render(await rpc('toggleFavoriteServer', { id: s.id })));
    });

    row.append(mainBtn, lat, starBtn, makeRadioCheck(isChosen));
    el.serverList.appendChild(row);
  }

  el.serverList.classList.toggle('hidden', filtered.length === 0);
  el.noServersMsg.textContent = servers.length === 0
    ? (settings.standaloneMode
      ? 'Direct proxy active below, or import a link / JSON.'
      : 'No servers added yet — import a link, JSON, or subscription below.')
    : 'No servers match your search.';
  el.noServersMsg.classList.toggle('hidden', filtered.length > 0);
  el.proxyConfigCard.classList.toggle('hidden', !settings.standaloneMode);
  if (settings.standaloneMode) {
    el.proxyEndpointInput.value = settings.proxyEndpoint || '127.0.0.1:10808';
    el.standaloneCountry.value = settings.fallbackCountry || 'DE';
  }
  el.importRow.classList.toggle('hidden', !importOpen && filtered.length > 0 && !settings.standaloneMode);
}

function renderRulesScreen(snap) {
  const { settings } = snap;
  const mode = settings.mode || 'all';
  const isAllMode = mode === 'all';

  el.ruleModeAllBtn.classList.toggle('active', isAllMode);
  el.ruleModeAllBtn.setAttribute('aria-pressed', String(isAllMode));
  el.ruleModeSplitBtn.classList.toggle('active', !isAllMode);
  el.ruleModeSplitBtn.classList.toggle('direct', !isAllMode);
  el.ruleModeSplitBtn.setAttribute('aria-pressed', String(!isAllMode));
  el.rulesModeHint.textContent = isAllMode
    ? 'All browser traffic uses VPN. Add Direct exceptions below.'
    : 'Only listed sites use VPN. Everything else stays direct.';
  el.newRuleInput.placeholder = isAllMode ? 'Add Direct bypass (e.g. bank.ir)' : 'Add VPN site (e.g. claude.ai)';

  const query = (el.siteSearchInput.value || '').trim().toLowerCase();
  const list = isAllMode ? (settings.bypassDomains || []) : (settings.domains || []);
  const domains = list.filter((d) => d.toLowerCase().includes(query));

  el.rulesList.innerHTML = '';
  for (const domain of domains) {
    const row = document.createElement('div');
    row.className = 'item';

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
    el.rulesList.appendChild(row);
  }

  el.rulesList.classList.toggle('hidden', domains.length === 0);
  el.noRulesMsg.textContent = isAllMode
    ? 'No Direct exceptions — all sites route via VPN.'
    : 'No VPN rules yet — add a domain below.';
  el.noRulesMsg.classList.toggle('hidden', domains.length > 0);
}

function renderLeakScreen(snap) {
  const audit = snap.browserAudit;
  el.auditRows.innerHTML = '';
  if (!audit || !Array.isArray(audit.checks) || audit.checks.length === 0) {
    const p = document.createElement('p');
    p.className = 'empty-msg';
    p.textContent = tr(LANG, 'optSelfTestHint');
    el.auditRows.appendChild(p);
    return;
  }
  for (const check of audit.checks) {
    const c = humanizeCheck(check, LANG);
    const row = document.createElement('div');
    row.className = 'item';
    row.style.padding = '10px 14px';

    const left = document.createElement('div');
    left.className = 'grow';
    const title = document.createElement('div');
    title.style.fontSize = '13.5px';
    title.style.fontWeight = '600';
    title.textContent = c.label;
    const detail = document.createElement('div');
    detail.style.fontSize = '11.5px';
    detail.style.color = 'var(--muted)';
    detail.textContent = c.detail || '';
    left.append(title, detail);

    const badge = document.createElement('span');
    badge.className = `audit-pill ${c.status}`;
    badge.textContent = c.badge;

    if (check.id === 'startup_tz' && check.status === 'WARN' && !snap.settings.standaloneMode) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'action-pill-btn';
      btn.textContent = 'Relaunch';
      btn.addEventListener('click', () => runAction(
        async () => render(await rpc('relaunchBrowserShielded', {})),
        { button: btn, busyLabel: 'Relaunching…' },
      ));
      row.append(left, btn, badge);
    } else {
      row.append(left, badge);
    }
    el.auditRows.appendChild(row);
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

function updateMapFromSnap(snap) {
  const { reconnecting, connected, hasErrorState, liveGeo, destCountry } = getDisplayState(snap);
  const originCountry = snap?.originCountry || snap?.daemon?.hostCountry || snap?.daemon?.directCountry || snap?.standalone?.directCountry || snap?.settings?.originCountry || null;

  updateHeroWorldMap({
    heroEl: el.heroSection,
    svgEl: el.worldMapSvg,
    destTagEl: el.destCodeTag,
    connected,
    reconnecting,
    hasError: hasErrorState,
    destCountry,
    originCountry,
    liveGeo: (connected || reconnecting) ? liveGeo : null,
    prevKeyRef: mapKeyRef,
  });
}

function transitionStatusCopy(kind) {
  if (kind === 'switching') return 'Switching…';
  if (kind === 'disconnecting') return 'Disconnecting…';
  if (kind === 'probing') return 'Finding fastest…';
  return 'Connecting…';
}

function render(snap) {
  lastSnap = snap;
  document.documentElement.lang = 'en';
  document.documentElement.dir = 'ltr';

  const { settings, daemon, standalone, activeGeo, killSwitchTripped, proxyWarning, openTunnelTabsCount } = snap;
  const hasServers = Array.isArray(daemon.servers) && daemon.servers.length > 0;
  const isFirstRun = !settings.setupDone && !hasServers && !settings.wantProtected;

  el.helperGuideTitle.textContent = 'Egress Helper offline';
  el.helperGuideBody.textContent = tr(LANG, detectOsKey());

  const allAuditPass = Boolean(snap.browserAudit?.checks?.length && snap.browserAudit.checks.every((c) => c.status === 'PASS'));
  const hasAuditFail = Boolean(snap.browserAudit?.checks?.some((c) => c.status === 'FAIL'));
  el.navLeakBtn.classList.toggle('ok', !snap.auditInProgress && allAuditPass);
  el.navLeakBtn.classList.toggle('danger', !snap.auditInProgress && hasAuditFail);
  el.navLeakBtn.title = snap.auditInProgress ? 'Leak Check (Auto-checking…)' : 'Leak Check';

  el.onboardingCard.classList.toggle('hidden', !isFirstRun);
  el.heroSection.classList.toggle('hidden', isFirstRun);

  const {
    activeErr, trans, reconnecting, connected, hasErrorState, useStandalone, activeSrv, destCountry,
  } = getDisplayState(snap);

  const switchOn = trans?.kind === 'disconnecting'
    ? false
    : Boolean((settings.wantProtected && !killSwitchTripped) || trans?.targetServer || trans?.targetServerId || trans?.kind === 'connecting' || trans?.kind === 'switching');
  el.powerToggle.setAttribute('aria-checked', String(switchOn));
  el.powerToggle.classList.toggle('is-busy', reconnecting);
  el.powerToggle.classList.toggle('is-error', hasErrorState);
  el.powerToggle.disabled = reconnecting;

  el.liveDot.classList.toggle('hidden', reconnecting);
  el.statusSpinner.classList.toggle('hidden', !reconnecting);

  el.statusLabel.classList.remove('is-error', 'is-amber', 'is-muted');
  if (reconnecting) {
    el.statusChip.textContent = String(trans?.kind || 'connecting').toUpperCase();
    el.statusLabel.textContent = transitionStatusCopy(trans?.kind);
    el.statusLabel.classList.add('is-amber');
  } else if (hasErrorState) {
    el.statusChip.textContent = killSwitchTripped ? 'BLOCKED' : 'FAILED';
    el.statusLabel.textContent = killSwitchTripped ? 'Blocked' : 'Connection failed';
    el.statusLabel.classList.add('is-error');
  } else if (connected) {
    el.statusChip.textContent = 'PROTECTED';
    el.statusLabel.textContent = 'Connected';
  } else {
    el.statusChip.textContent = 'STANDBY';
    el.statusLabel.textContent = 'Not protected';
    el.statusLabel.classList.add('is-muted');
  }
  el.heroRetryBtn.classList.toggle('hidden', !hasErrorState);
  ensureTimerLoop(Boolean(settings.wantProtected && !killSwitchTripped));

  const activeSrvInfo = activeSrv ? formatServerDisplay(activeSrv, daemon.servers || []) : null;
  const exitIpText = useStandalone ? standalone.exitIp : daemon.exitIp;
  if (connected) {
    el.heroMetaText.textContent = exitIpText || (activeGeo?.timezone || 'Shield active');
  } else if (reconnecting) {
    if (trans?.kind === 'probing') {
      el.heroMetaText.textContent = 'Testing server latencies';
    } else if (trans?.kind === 'disconnecting') {
      el.heroMetaText.textContent = 'Closing active tunnel';
    } else if (activeSrvInfo) {
      el.heroMetaText.textContent = `${activeSrvInfo.title} · ${activeSrvInfo.subtitle}`;
    } else {
      el.heroMetaText.textContent = countryLabel(destCountry, LANG);
    }
  } else {
    el.heroMetaText.textContent = 'Local network · Direct';
  }

  updateMapFromSnap(snap);

  if (useStandalone) {
    const rawProxy = String(settings.proxyEndpoint || '').trim();
    const proxyOk = isValidProxyEndpoint(rawProxy, settings.socksPort);
    const hasConfiguredProxy = proxyOk && Boolean(
      connected || (settings.setupDone && rawProxy !== '127.0.0.1:17990'),
    );
    if (hasConfiguredProxy) {
      const cc = activeGeo?.country || settings.fallbackCountry;
      setFlagOrGlobe(el.homeFlag, cc);
      const ccShort = cc ? countryLabel(cc, LANG).replace(/\s*\([^)]+\)$/, '') : '';
      el.homeServerName.textContent = ccShort ? `Direct Proxy · ${ccShort}` : 'Direct Proxy';
      el.homeServerSub.textContent = rawProxy;
      const ms = standalone.latencyMs;
      el.homeLatencyPill.className = `lat-pill mono${connected && typeof ms === 'number' ? ` ${latTone(ms)}` : ''}`;
      el.homeLatency.textContent = typeof ms === 'number' && ms > 0 ? `${ms} ms` : (connected ? 'Active' : '—');
    } else {
      setFlagOrGlobe(el.homeFlag, '');
      el.homeServerName.textContent = 'Select location';
      el.homeServerSub.textContent = 'Tap to choose or import a server';
      el.homeLatencyPill.className = 'lat-pill mono';
      el.homeLatency.textContent = '—';
    }
  } else if (activeSrv && activeSrvInfo) {
    setFlagOrGlobe(el.homeFlag, activeSrvInfo.countryCode);
    el.homeServerName.textContent = activeSrvInfo.title;
    el.homeServerSub.textContent = activeSrvInfo.subtitle;
    const ms = activeSrv.latencyMs;
    const tone = latTone(ms);
    el.homeLatencyPill.className = `lat-pill mono${tone ? ` ${tone}` : ''}`;
    el.homeLatency.textContent = typeof ms === 'number' ? (ms < 0 ? 'Timeout' : `${ms} ms`) : '—';
  } else {
    setFlagOrGlobe(el.homeFlag, '');
    el.homeServerName.textContent = 'Select location';
    el.homeServerSub.textContent = 'Tap to choose or import a server';
    el.homeLatencyPill.className = 'lat-pill mono';
    el.homeLatency.textContent = '—';
  }

  const curMode = settings.mode || 'all';
  el.footerModeBadge.textContent = curMode === 'all'
    ? (settings.bypassDomains?.length ? `All · ${settings.bypassDomains.length} bypass` : 'All via VPN')
    : `Split · ${settings.domains?.length || 0}`;
  el.footerModeBadge.classList.toggle('is-all', curMode === 'all');

  const host = cleanHostFromUrl(currentTabUrl);
  if (host && !isFirstRun) {
    el.siteCard.classList.remove('hidden');
    const mode = settings.mode || 'all';
    const isAllMode = mode === 'all';
    const bypassList = settings.bypassDomains || [];
    const isBypassed = isAllMode && bypassList.some((d) => hostMatchesRule(host, d));
    const isRuleMatched = !isAllMode && (settings.domains || []).some((d) => hostMatchesRule(host, d));
    const isRouted = isAllMode ? !isBypassed : isRuleMatched;

    el.siteCard.classList.toggle('routed', isRouted);
    el.siteIconBadge.innerHTML = '';
    el.siteIconBadge.appendChild(isRouted ? makeShieldCheckSvg() : makeGlobeSvg());

    el.currentSiteName.textContent = host;
    el.currentSiteSub.textContent = isAllMode
      ? (isBypassed ? 'Bypassed (Direct exception)' : 'Via VPN (Default)')
      : (isRouted ? 'Via VPN (Split rule)' : 'Direct (Split default)');

    el.siteVpnBtn.classList.toggle('active', isRouted);
    el.siteVpnBtn.setAttribute('aria-pressed', String(isRouted));
    el.siteDirectBtn.classList.toggle('active', !isRouted);
    el.siteDirectBtn.classList.toggle('direct', !isRouted);
    el.siteDirectBtn.setAttribute('aria-pressed', String(!isRouted));
    el.siteVpnBtn.disabled = false;
    el.siteDirectBtn.disabled = false;
  } else {
    el.siteCard.classList.add('hidden');
  }

  const msgs = [];
  let isDanger = false;
  const showOfflineHelp = !settings.standaloneMode && !daemon.reachable;
  if (killSwitchTripped) {
    isDanger = true;
    msgs.push(tr(LANG, 'killSwitchBanner'));
  }
  if (proxyWarning) {
    isDanger = true;
    msgs.push(proxyWarning);
  }
  if (activeErr) {
    isDanger = true;
    msgs.push(activeErr);
  } else if (Array.isArray(daemon.findings) && daemon.findings.length > 0) {
    const first = daemon.findings[0];
    if (first.severity === 'blocker') {
      isDanger = true;
      msgs.push(`${first.code}: ${first.message}`);
    } else if (first.code === 'GEO_DB_MISMATCH') {
      msgs.push(tr(LANG, 'geoMismatchNote', { geo: `${activeGeo?.country || ''} (${activeGeo?.timezone || ''})` }));
    }
  }
  el.bannerBox.textContent = msgs.join(' ');
  el.bannerBox.classList.toggle('danger', isDanger);
  el.bannerBox.classList.toggle('hidden', msgs.length === 0);

  const showReloadTabs = Boolean(connected && openTunnelTabsCount > 0);
  const showRelaunch = Boolean(
    connected
      && !settings.standaloneMode
      && Array.isArray(daemon.findings)
      && daemon.findings.some((f) => f.code === 'PRE_OPENED_APPS_NEED_RELAUNCH'),
  );
  const showIncog = Boolean(connected && snap.incognitoAllowed === false);
  el.reloadTabsTitle.textContent = `${openTunnelTabsCount} tunnel tab${openTunnelTabsCount === 1 ? '' : 's'} need reload`;
  el.killSwitchCard?.classList.toggle('hidden', !killSwitchTripped);
  el.reloadTabsCard.classList.toggle('hidden', !showReloadTabs);
  el.relaunchBrowserCard.classList.toggle('hidden', !showRelaunch);
  el.incognitoCard.classList.toggle('hidden', !showIncog);
  el.helperGuideCard.classList.toggle('hidden', !showOfflineHelp);
  el.noticeWrap.classList.toggle('hidden', !(msgs.length > 0 || killSwitchTripped || showOfflineHelp || showReloadTabs || showRelaunch || showIncog));

  if (activeScreen === 'servers') renderServersScreen(snap);
  if (activeScreen === 'rules') renderRulesScreen(snap);
  if (activeScreen === 'leak') renderLeakScreen(snap);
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
  if (transition) setBusy(true, transition);
  try {
    await fn();
  } catch (err) {
    el.bannerBox.textContent = err?.message || String(err);
    el.bannerBox.classList.add('danger');
    el.bannerBox.classList.remove('hidden');
    el.noticeWrap.classList.remove('hidden');
  } finally {
    if (button) setButtonBusy(button, false);
    isActionRunning = false;
    if (transition) setBusy(false, null);
  }
}

async function applyConnectionInput(raw, { autoConnect = true } = {}) {
  const parsed = classifyConnectionInput(raw);
  if (parsed.kind === 'empty') return null;
  if (parsed.kind === 'proxy') {
    await rpc('updateConfig', {
      patch: {
        standaloneMode: true,
        setupDone: true,
        proxyEndpoint: parsed.proxyEndpoint,
        fallbackCountry: el.standaloneCountry.value || 'DE',
      },
    });
  } else {
    if (lastSnap?.settings?.standaloneMode) {
      await rpc('updateConfig', { patch: { standaloneMode: false } });
    }
    const payload = parsed.kind === 'engine-sub'
      ? { subscriptionUrl: parsed.subscriptionUrl }
      : { links: parsed.links };
    await rpc('importServers', { payload });
  }
  return autoConnect ? rpc('connect') : rpc('getSnapshot');
}

el.headerBackBtn.addEventListener('click', () => showScreen('home'));
el.openServersBtn.addEventListener('click', () => showScreen('servers'));
el.navRulesBtn.addEventListener('click', () => showScreen('rules'));
el.openOptionsBtn.addEventListener('click', () => ext.runtime.openOptionsPage());

el.navLeakBtn.addEventListener('click', () => {
  showScreen('leak');
  runAction(
    async () => render(await rpc('leakAudit')),
    { button: el.rerunAuditBtn, busyLabel: 'Checking leaks…' },
  );
});

el.powerToggle.addEventListener('click', () => {
  const wantDisconnect = Boolean(lastSnap?.settings?.wantProtected);
  runAction(
    async () => render(await rpc(wantDisconnect ? 'disconnect' : 'connect')),
    { transition: { kind: wantDisconnect ? 'disconnecting' : 'connecting' } },
  );
});

el.heroRetryBtn.addEventListener('click', () => runAction(
  async () => render(await rpc('connect')),
  { transition: { kind: 'connecting' } },
));

el.onboardingConnectBtn.addEventListener('click', () => runAction(async () => {
  const raw = el.onboardingInput.value.trim();
  const snap = raw ? await applyConnectionInput(raw, { autoConnect: true }) : await rpc('connect');
  if (snap) render(snap);
}, { transition: { kind: 'connecting' }, button: el.onboardingConnectBtn, busyLabel: 'Connecting…' }));

[el.siteVpnBtn, el.siteDirectBtn].forEach((btn) => {
  btn.addEventListener('click', () => {
    if (!currentTabUrl || !lastSnap) return;
    const host = cleanHostFromUrl(currentTabUrl);
    if (!host) return;
    const { settings } = lastSnap;
    const mode = settings.mode || 'all';
    const isRouted = mode === 'all'
      ? !(settings.bypassDomains || []).some((d) => hostMatchesRule(host, d))
      : (settings.domains || []).some((d) => hostMatchesRule(host, d));
    if (btn === el.siteVpnBtn && isRouted) return;
    if (btn === el.siteDirectBtn && !isRouted) return;
    runAction(async () => render(await rpc('toggleSiteUrl', { url: currentTabUrl })));
  });
});

el.cleanSiteBtn.addEventListener('click', () => runAction(async () => {
  if (!currentTabUrl) return;
  const snap = await rpc('cleanSiteAndReload', { url: currentTabUrl, tabId: currentTabId });
  render(snap);
}, { button: el.cleanSiteBtn, busyLabel: '' }));

el.favFilterBtn.addEventListener('click', () => {
  favOnly = !favOnly;
  if (lastSnap) renderServersScreen(lastSnap);
});

el.pingServersBtn.addEventListener('click', () => runAction(
  async () => render(await rpc('pingServers', {})),
  { button: el.pingServersBtn, busyLabel: 'Pinging…' },
));

el.fastestServerBtn.addEventListener('click', () => {
  showScreen('home');
  runAction(
    async () => render(await rpc('pingServers', { selectFastest: true })),
    { transition: { kind: 'probing' }, button: el.fastestServerBtn, busyLabel: 'Checking…' },
  );
});

el.toggleImportBtn.addEventListener('click', () => {
  importOpen = !importOpen;
  el.importRow.classList.toggle('hidden', !importOpen);
  if (importOpen) el.quickImportInput.focus();
});

el.quickImportBtn.addEventListener('click', () => {
  const raw = el.quickImportInput.value.trim();
  if (!raw) return;
  el.quickImportErr.classList.add('hidden');
  runAction(async () => {
    try {
      const snap = await applyConnectionInput(raw, { autoConnect: true });
      el.quickImportInput.value = '';
      importOpen = false;
      if (snap) {
        showScreen('home');
        render(snap);
      }
    } catch (err) {
      el.quickImportErr.textContent = err.message;
      el.quickImportErr.classList.remove('hidden');
    }
  }, { transition: { kind: 'connecting' }, button: el.quickImportBtn, busyLabel: 'Adding…' });
});

el.quickImportInput.addEventListener('keydown', (ev) => {
  if (ev.key === 'Enter') {
    ev.preventDefault();
    el.quickImportBtn.click();
  }
});

el.proxyEndpointInput.addEventListener('keydown', (ev) => {
  if (ev.key === 'Enter') {
    ev.preventDefault();
    runAction(async () => {
      const raw = el.proxyEndpointInput.value.trim();
      const snap = raw ? await applyConnectionInput(raw, { autoConnect: true }) : null;
      showScreen('home');
      if (snap) render(snap);
    });
  }
});

el.standaloneCountry.addEventListener('change', () => {
  if (!lastSnap?.settings?.standaloneMode) return;
  runAction(async () => {
    const rawProxy = el.proxyEndpointInput.value.trim();
    const patch = {
      standaloneMode: true,
      fallbackCountry: el.standaloneCountry.value,
    };
    if (isValidProxyEndpoint(rawProxy, lastSnap.settings.socksPort)) {
      patch.proxyEndpoint = rawProxy;
      patch.setupDone = true;
    }
    render(await rpc('updateConfig', { patch }));
  });
});

el.serverSearchInput.addEventListener('input', () => {
  if (lastSnap) renderServersScreen(lastSnap);
});

el.siteSearchInput.addEventListener('input', () => {
  if (lastSnap) renderRulesScreen(lastSnap);
});

el.ruleModeAllBtn.addEventListener('click', () => {
  if ((lastSnap?.settings?.mode || 'all') === 'all') return;
  runAction(async () => render(await rpc('setMode', { mode: 'all' })));
});

el.ruleModeSplitBtn.addEventListener('click', () => {
  if ((lastSnap?.settings?.mode || 'all') === 'split') return;
  runAction(async () => render(await rpc('setMode', { mode: 'split' })));
});

el.saveNewRuleBtn.addEventListener('click', () => runAction(async () => {
  const domain = el.newRuleInput.value.trim();
  if (!domain) return;
  const cmd = (lastSnap?.settings?.mode || 'all') === 'all' ? 'addBypassDomain' : 'addDomain';
  const snap = await rpc(cmd, { domain });
  el.newRuleInput.value = '';
  render(snap);
}, { button: el.saveNewRuleBtn, busyLabel: 'Adding…' }));

el.newRuleInput.addEventListener('keydown', (ev) => {
  if (ev.key === 'Enter') {
    ev.preventDefault();
    el.saveNewRuleBtn.click();
  }
});

el.rerunAuditBtn.addEventListener('click', () => runAction(
  async () => render(await rpc('leakAudit')),
  { button: el.rerunAuditBtn, busyLabel: 'Checking leaks…' },
));
el.reloadOpenTabsBtn.addEventListener('click', () => runAction(
  async () => render(await rpc('reloadTunnelTabs')),
  { button: el.reloadOpenTabsBtn, busyLabel: 'Reloading…' },
));
el.relaunchBrowserBtn.addEventListener('click', () => runAction(
  async () => render(await rpc('relaunchBrowserShielded', {})),
  { button: el.relaunchBrowserBtn, busyLabel: 'Relaunching…' },
));
el.wakeEngineBtn.addEventListener('click', () => runAction(
  async () => render(await rpc('wakeEngine')),
  { button: el.wakeEngineBtn, busyLabel: 'Starting…' },
));
el.unlockKillSwitchBtn?.addEventListener('click', () => runAction(
  async () => render(await rpc('disconnect')),
  { button: el.unlockKillSwitchBtn, busyLabel: 'Unlocking…' },
));

el.openExtSettingsBtn.addEventListener('click', async () => {
  if (lastSnap?.browserFlavor === 'firefox') {
    el.bannerBox.textContent = tr(LANG, 'incognitoHelpFirefox');
    el.bannerBox.classList.remove('danger', 'hidden');
    el.noticeWrap.classList.remove('hidden');
    return;
  }
  const extId = ext?.runtime?.id;
  if (extId && ext?.tabs?.create) {
    await ext.tabs.create({ url: `chrome://extensions/?id=${extId}` });
  }
});

async function init() {
  const tab = await getActiveTab();
  currentTabId = tab.id;
  currentTabUrl = tab.url;
  try {
    render(await rpc('getSnapshot'));
  } catch (err) {
    el.bannerBox.textContent = err.message;
    el.bannerBox.classList.add('danger');
    el.bannerBox.classList.remove('hidden');
    el.noticeWrap.classList.remove('hidden');
  }
  subscribeStateUpdates((snap) => {
    render(snap);
  });
}

init();
