import { GEO_PRESETS } from '../shared/tz-math.js';

export function normalizeLang(lang) {
  return lang === 'fa' ? 'fa' : 'en';
}

const COUNTRY_NAMES_FA = {
  GB: 'انگلیس',
  UK: 'انگلیس',
  US: 'آمریکا',
  DE: 'آلمان',
  FR: 'فرانسه',
  NL: 'هلند',
  FI: 'فنلاند',
  SE: 'سوئد',
  CH: 'سوئیس',
  EE: 'استونی',
  TR: 'ترکیه',
  AE: 'امارات',
  SG: 'سنگاپور',
  JP: 'ژاپن',
  CA: 'کانادا',
  AU: 'استرالیا',
  PL: 'لهستان',
  AT: 'اتریش',
  IT: 'ایتالیا',
  ES: 'اسپانیا',
  IR: 'ایران',
};

export function countryLabel(code, lang = 'fa') {
  const cc = String(code || '').toUpperCase();
  if (!cc) return '';
  if (lang === 'fa' && COUNTRY_NAMES_FA[cc]) return `${COUNTRY_NAMES_FA[cc]} (${cc})`;
  return GEO_PRESETS[cc]?.label ? `${GEO_PRESETS[cc].label} (${cc})` : cc;
}

const STRINGS = {
  fa: {
    subtitle: 'محافظ مرورگر',
    pillOff: 'خاموش',
    pillErr: 'خطا',
    pillKill: 'مسدودشده',
    pillSplit: 'هوشمند',
    pillAll: 'کامل',
    onboardingTitle: 'شروع سریع',
    onboardingDesc: 'لینک اتصال، آدرس اشتراک یا پراکسی لوکال خود را وارد کنید.',
    inputPlaceholder: 'vless://، لینک اشتراک یا 127.0.0.1:10808…',
    localPortsToggle: 'پورت‌های آماده سیستم',
    connectAndVerify: 'اتصال',
    connectShield: 'اتصال',
    disconnectShield: 'قطع اتصال',
    connecting: 'در حال اتصال…',
    disconnecting: 'در حال قطع…',
    applyAndConnect: 'اعمال و اتصال',
    applying: 'در حال اعمال…',
    exitIp: 'IP خروجی',
    directIp: 'IP مستقیم',
    timezone: 'منطقه زمانی',
    localeGeo: 'زبان و کشور',
    routingMode: 'مسیریابی',
    modeSplit: 'سایت‌های منتخب',
    modeAll: 'کل مرورگر',
    currentTab: 'سایت فعلی',
    siteTunnelled: 'از تونل',
    siteDirect: 'مستقیم',
    cleanSiteTitle: 'پاک‌سازی کوکی این سایت و بارگذاری مجدد',
    reloadTabTitle: 'رفرش تب برای اعمال تنظیمات',
    exitServer: 'انتخاب سرور',
    activeProxy: 'پراکسی مستقیم',
    savedServers: 'سرورها',
    addLinkOrProxy: 'افزودن سرور یا پراکسی',
    fallbackGeoTitle: 'کشور پیش‌فرض',
    wakeHelper: 'اجرای کمکی',
    startingHelper: 'در حال اجرا…',
    reloadOpenTabs: 'رفرش {n} تبِ باز برای اعمال هویت',
    enableIncognito: 'فعال‌سازی در پنجره ناشناس',
    incognitoWarnTitle: 'دسترسی در پنجره ناشناس (Incognito) بسته است.',
    incognitoHelpFirefox: 'در Add-ons فایرفاکس، دسترسی Run in Private Windows را برای Egress فعال کنید.',
    killSwitchBanner: 'محافظ اضطراری (Kill Switch) فعال است: برای جلوگیری از نشت IP، دسترسی سایت‌های تونل مسدود شد.',
    helperOfflineBanner: 'کمکی دسکتاپ آفلاین است؛ یک پراکسی مستقیم وارد کنید یا کمکی را اجرا نمایید.',
    desktopConnectedHint: 'هسته دسکتاپ آماده است؛ برای فعال‌سازی روی مرورگر متصل شوید.',
    preOpenedTip: 'تب‌های از قبل باز را رفرش کنید تا هویت جدید روی آن‌ها اعمال شود.',
    geoMismatchNote: 'اختلاف جزئی در دیتابیس GeoIP؛ ساعت و زبان مرورگر یکپارچه روی {geo} قفل است.',
    cleanedNotice: 'داده‌های {origin} پاک شد و صفحه مجدد بارگذاری گردید.',
    leakCheck: 'تست نشت',
    auditing: 'در حال بررسی…',
    settingsAndSites: 'تنظیمات',
    switchingServer: 'تغییر سرور…',
    passBadge: 'امن',
    warnBadge: 'هشدار',
    failBadge: 'نشت',
    checkTunnelIp: 'آی‌پی خروجی تونل',
    checkDns: 'رزولور DNS',
    checkTz: 'منطقه زمانی و زبان',
    checkGeo: 'تطابق کشور و ASN',
    checkWebrtc: 'محافظ WebRTC و IPv6',
    checkWebrtcIce: 'پروب زنده WebRTC',
    checkIncognito: 'پنجره ناشناس',
    optTitle: 'Egress',
    optSplitTitle: 'قوانین سایت‌ها',
    optSplitHint: 'فقط سایت‌های زیر با ساعت و WebRTC هم‌تراز از تونل عبور می‌کنند؛ بقیه سایت‌ها مستقیم باز می‌شوند.',
    optAddSitePlaceholder: 'نمونه: claude.ai',
    optAddSiteBtn: 'افزودن سایت',
    optShieldTitle: 'ماتریس محافظت مرورگر',
    optShTz: 'تطبیق ساعت و منطقه زمانی (Intl و Workerها)',
    optShLocale: 'تطبیق زبان و هدر Accept-Language',
    optShWebrtc: 'مسدودسازی نشت IP در WebRTC',
    optShGeo: 'رد دسترسی موقعیت مکانی مرورگر',
    optShDns: 'توقف پیش‌خوانی DNS مرورگر',
    optShKill: 'قطع اضطراری هنگام افت تونل (Kill Switch)',
    optSaveShield: 'ذخیره تغییرات',
    optSelfTest: 'اجرای تست نشت',
    optLaunchClean: 'مرورگر ایزوله',
    optSelfTestHint: 'برای بررسی نبود نشت، تست نشت را اجرا کنید.',
    optAddConnTitle: 'افزودن سرور، اشتراک یا پراکسی',
    optAddConnLabel: 'لینک اتصال (vless، vmess، ss)، آدرس اشتراک یا پراکسی مستقیم را پیست کنید.',
    optAddConnPlaceholder: 'vless://… یا https://sub… یا 127.0.0.1:10808',
    optImportOnly: 'ذخیره',
    optImportConnect: 'ذخیره و اتصال',
    optAdvSummary: 'تنظیمات هسته و پورت‌ها',
    optUseDirectProxy: 'حالت پراکسی مستقیم (بدون نیاز به کمکی)',
    optProxyAddrLabel: 'آدرس پراکسی مستقیم',
    optControlPort: 'پورت کنترل',
    optFallbackGeo: 'کشور پیش‌فرض',
    optSocksPort: 'پورت SOCKS5h',
    optHttpPort: 'پورت HTTP',
    optTokenLabel: 'توکن محلی',
    optRePair: 'جفت‌سازی مجدد',
    optSaveAdv: 'ذخیره تنظیمات',
    optRunningTest: 'در حال بررسی IP خروجی، DNS، GeoIP، WebRTC و تایم‌زون…',
    pingBtn: 'تست پینگ',
    pinging: 'در حال تست پینگ…',
    fastestBtn: 'سریع‌ترین',
    pingTimeout: 'تایم‌اوت',
    helperGuideTitle: 'راه‌اندازی یک‌کلیکه کمکی',
    helperGuideWin: 'برای اجرای لینک‌ها در ویندوز، فایل PerRoute-Helper-Windows.bat را یک‌بار اجرا کنید.',
    helperGuideMac: 'برای اجرای لینک‌ها در مک، فایل PerRoute-Helper-macOS.command را یک‌بار باز کنید.',
    helperGuideLinux: 'برای اجرای لینک‌ها در لینوکس، اسکریپت install-perroute-helper.sh را اجرا کنید.',
    refreshSubBtn: 'به‌روزرسانی',
    refreshingSub: 'در حال همگام‌سازی…',
    removeServerBtn: 'حذف',
    exportRulesBtn: 'خروجی JSON',
    importRulesBtn: 'ورودی JSON',
    autoRefreshSubLabel: 'همگام‌سازی خودکار اشتراک‌ها (هر ۱۲ ساعت)',
    rulesImportedMsg: 'قوانین سایت‌ها جایگذاری شد',
    connectedState: 'متصل',
    disconnectedState: 'قطع',
    connectingState: 'در حال اتصال…',
    errorState: 'خطای اتصال',
    readySub: 'ترافیک از شبکه عادی عبور می‌کند',
    currentSiteCap: 'این سایت',
    viaVpn: 'از تونل',
    directRoute: 'مستقیم',
    siteRules: 'قوانین سایت‌ها',
    allServers: 'همه سرورها',
    serversTitle: 'سرورها',
    searchServers: 'جستجوی سرور…',
    fastestTitle: 'سریع‌ترین',
    fastestSub: 'انتخاب خودکار کم‌ترین تاخیر',
    favoritesCap: 'برگزیده‌ها',
    allServersCap: 'سرورها',
    defaultRoute: 'سایر سایت‌ها',
    searchSites: 'جستجوی سایت…',
    addRuleBtn: 'افزودن سایت',
    addRulePlaceholder: 'نمونه: claude.ai',
    removeOption: 'حذف',
    homeLabel: 'بازگشت',
    favoritesOnly: 'برگزیده‌ها',
    showAll: 'نمایش همه',
    importLabel: 'افزودن سرور',
    retryConnection: 'تلاش مجدد',
    noMatchingServers: 'سروری پیدا نشد.',
    noMatchingRules: 'سایتی در لیست نیست.',
    leakShort: 'ضد نشت',
  },
  en: {
    subtitle: 'Browser Shield',
    pillOff: 'OFF',
    pillErr: 'ERROR',
    pillKill: 'BLOCKED',
    pillSplit: 'SPLIT',
    pillAll: 'ALL',
    onboardingTitle: 'Connect in seconds',
    onboardingDesc: 'Paste a server link (vless, ss), subscription URL, or local proxy.',
    inputPlaceholder: 'vless://…, subscription URL, or 127.0.0.1:10808',
    localPortsToggle: 'Local proxy ports',
    connectAndVerify: 'Connect',
    connectShield: 'Connect',
    disconnectShield: 'Disconnect',
    connecting: 'Connecting…',
    disconnecting: 'Disconnecting…',
    applyAndConnect: 'Apply & Connect',
    applying: 'Applying…',
    exitIp: 'Exit IP',
    directIp: 'Direct IP',
    timezone: 'Timezone',
    localeGeo: 'Locale',
    routingMode: 'Routing',
    modeSplit: 'Split sites',
    modeAll: 'All traffic',
    currentTab: 'Current tab',
    siteTunnelled: 'Via VPN',
    siteDirect: 'Direct',
    cleanSiteTitle: 'Reset site cookies and reload tab',
    reloadTabTitle: 'Reload tab to apply shield',
    exitServer: 'Select location',
    activeProxy: 'Direct proxy',
    savedServers: 'Servers',
    addLinkOrProxy: 'Add server or proxy',
    fallbackGeoTitle: 'Default exit region',
    wakeHelper: 'Start Helper',
    startingHelper: 'Starting…',
    reloadOpenTabs: 'Reload {n} open tab(s) to apply shield',
    enableIncognito: 'Allow in Incognito',
    incognitoWarnTitle: 'Incognito access is off; private windows stay direct.',
    incognitoHelpFirefox: 'Open Add-ons -> Egress -> allow "Run in Private Windows".',
    killSwitchBanner: 'Kill Switch active: tunnel sites are blocked so your real IP cannot leak.',
    helperOfflineBanner: 'Egress Helper is offline — use a direct proxy or start Helper.',
    desktopConnectedHint: 'Desktop core is ready — turn on to shield this browser.',
    preOpenedTip: 'Reload open tunnel tabs so timezone and WebRTC protection takes effect.',
    geoMismatchNote: 'GeoIP sources differ slightly; browser timezone and locale stay locked to {geo}.',
    cleanedNotice: 'Cleared cookies & cache for {origin} and reloaded.',
    leakCheck: 'Leak Check',
    auditing: 'Auditing…',
    settingsAndSites: 'Settings',
    switchingServer: 'Switching…',
    passBadge: 'PASS',
    warnBadge: 'WARN',
    failBadge: 'FAIL',
    checkTunnelIp: 'Exit IP',
    checkDns: 'DNS resolver',
    checkTz: 'Timezone & locale',
    checkGeo: 'Region & ASN match',
    checkWebrtc: 'WebRTC & IPv6 guard',
    checkWebrtcIce: 'WebRTC ICE probe',
    checkIncognito: 'Private windows',
    optTitle: 'Egress',
    optSplitTitle: 'Site rules',
    optSplitHint: 'Only listed domains tunnel with synced timezone and WebRTC guard. Other sites stay direct.',
    optAddSitePlaceholder: 'e.g. claude.ai',
    optAddSiteBtn: 'Add site',
    optShieldTitle: 'Privacy Matrix',
    optShTz: 'Sync timezone & Date (Intl, Workers)',
    optShLocale: 'Match locale & Accept-Language header',
    optShWebrtc: 'Block WebRTC IP & ICE exposure',
    optShGeo: 'Deny Geolocation API',
    optShDns: 'Disable browser DNS prefetch',
    optShKill: 'Fail-closed Kill Switch',
    optSaveShield: 'Save changes',
    optSelfTest: 'Run leak check',
    optLaunchClean: 'Clean profile',
    optSelfTestHint: 'Run a leak check to verify exit IP, DNS, WebRTC, and timezone.',
    optAddConnTitle: 'Add server or proxy',
    optAddConnLabel: 'Paste vless://, vmess://, ss://, subscription URL, or local proxy address.',
    optAddConnPlaceholder: 'vless://…, https://sub…, or 127.0.0.1:10808',
    optImportOnly: 'Save',
    optImportConnect: 'Save & Connect',
    optAdvSummary: 'Engine & Ports',
    optUseDirectProxy: 'Standalone proxy mode (no Helper)',
    optProxyAddrLabel: 'Proxy address',
    optControlPort: 'Control port',
    optFallbackGeo: 'Default exit region',
    optSocksPort: 'SOCKS5 port',
    optHttpPort: 'HTTP port',
    optTokenLabel: 'Local token',
    optRePair: 'Auto-pair',
    optSaveAdv: 'Save settings',
    optRunningTest: 'Checking exit IP, DNS, GeoIP, WebRTC ICE, and timezone…',
    pingBtn: 'Ping',
    pinging: 'Pinging…',
    fastestBtn: 'Fastest',
    pingTimeout: 'Timeout',
    helperGuideTitle: '1-Click Helper Setup',
    helperGuideWin: 'Run PerRoute-Helper-Windows.bat once on Windows (no Admin required).',
    helperGuideMac: 'Open PerRoute-Helper-macOS.command once on macOS to pair.',
    helperGuideLinux: 'Run install-perroute-helper.sh once on Linux.',
    refreshSubBtn: 'Sync now',
    refreshingSub: 'Syncing…',
    removeServerBtn: 'Remove',
    exportRulesBtn: 'Export JSON',
    importRulesBtn: 'Import JSON',
    autoRefreshSubLabel: 'Auto-sync subscriptions every 12h',
    rulesImportedMsg: 'Site rules imported',
    connectedState: 'Connected',
    disconnectedState: 'Disconnected',
    connectingState: 'Connecting…',
    errorState: 'Connection failed',
    readySub: 'Using your local network',
    currentSiteCap: 'THIS SITE',
    viaVpn: 'Via VPN',
    directRoute: 'Direct',
    siteRules: 'Site rules',
    allServers: 'All servers',
    serversTitle: 'Servers',
    searchServers: 'Search servers…',
    fastestTitle: 'Fastest',
    fastestSub: 'Lowest measured latency',
    favoritesCap: 'FAVORITES',
    allServersCap: 'SERVERS',
    defaultRoute: 'Other sites',
    searchSites: 'Search sites…',
    addRuleBtn: 'Add site',
    addRulePlaceholder: 'e.g. claude.ai',
    removeOption: 'Remove',
    homeLabel: 'Back',
    favoritesOnly: 'Favorites',
    showAll: 'All servers',
    importLabel: 'Import',
    retryConnection: 'Retry',
    noMatchingServers: 'No servers match your search.',
    noMatchingRules: 'No rules added yet.',
    leakShort: 'Audit',
  },
};

export function formatServerLabel(server, lang = 'fa') {
  const base = `${server.name} (${server.server}:${server.port})`;
  if (typeof server.latencyMs === 'number') {
    if (server.latencyMs < 0) return `❌ ${tr(lang, 'pingTimeout')} · ${server.name}`;
    return `${server.latencyMs}ms · ${server.name}`;
  }
  return base;
}

export function tr(lang, key, vars = {}) {
  const l = normalizeLang(lang);
  let text = STRINGS[l]?.[key] ?? STRINGS.en[key] ?? key;
  for (const [k, v] of Object.entries(vars)) {
    text = text.replaceAll(`{${k}}`, String(v));
  }
  return text;
}

export function badgeText(status, lang = 'fa') {
  const norm = String(status || 'WARN').toUpperCase();
  if (norm === 'PASS') return tr(lang, 'passBadge');
  if (norm === 'FAIL') return tr(lang, 'failBadge');
  return tr(lang, 'warnBadge');
}

export function humanizeCheck(check, lang = 'fa') {
  const l = normalizeLang(lang);
  const labelMap = {
    tunnel_ip: 'checkTunnelIp',
    dns_leak: 'checkDns',
    timezone: 'checkTz',
    startup_tz: 'checkStartupTz',
    geo_consistency: 'checkGeo',
    webrtc: 'checkWebrtc',
    webrtc_probe: 'checkWebrtcIce',
    incognito: 'checkIncognito',
  };
  const label = labelMap[check.id]
    ? (check.id === 'startup_tz' ? (l === 'fa' ? 'تایم‌زون استارتاپ و Workerهای https' : 'Strict-CSP Workers & Startup TZ') : tr(l, labelMap[check.id]))
    : check.label;
  let detail = check.detail || '';

  if (l === 'fa') {
    if (check.id === 'webrtc') {
      detail = check.status === 'PASS'
        ? 'مسدودسازی نشت IP و پاک‌سازی SDP فعال است'
        : 'محافظت WebRTC در تنظیمات خاموش است';
    } else if (check.id === 'webrtc_probe') {
      detail = check.status === 'PASS'
        ? 'هیچ IP لوکال یا عمومی از WebRTC نشت نکرد'
        : `${detail}`;
    } else if (check.id === 'incognito') {
      detail = check.status === 'PASS'
        ? 'در پنجره‌های ناشناس فعال است'
        : 'بسته است — از تنظیمات افزونه Allow in Incognito را روشن کنید';
    } else if (check.id === 'dns_leak' && detail.startsWith('Remote resolution')) {
      detail = 'استعلام DNS امن از طریق تونل انجام می‌شود';
    } else if (check.id === 'tunnel_ip' && detail.startsWith('Exit IP lookup not routed')) {
      detail = 'دامنه‌های بررسی IP در لیست تونل نیستند';
    }
  } else if (check.id === 'webrtc' && check.status === 'PASS') {
    detail = 'Non-proxied UDP disabled + relay ICE active';
  }

  return {
    ...check,
    label,
    detail,
    badge: badgeText(check.status, l),
  };
}
