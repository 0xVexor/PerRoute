// Cross-browser Split-Tunnel domain matching, Chromium PAC generation, and Firefox proxy decision logic.

export const DEFAULT_TUNNEL_DOMAINS = Object.freeze([
  'claude.ai',
  'anthropic.com',
  'claudeusercontent.com',
  'openai.com',
  'chatgpt.com',
  'oaistatic.com',
  'oaiusercontent.com',
  'cursor.com',
  'cursor.sh',
  'gemini.google.com',
  'aistudio.google.com',
  'generativelanguage.googleapis.com',
  'perplexity.ai',
  'challenges.cloudflare.com',
  'ipinfo.io',
  'ipwho.is',
  'ip-api.com',
  'ipleak.net',
  'browserleaks.com',
  'whoer.net',
]);

export const DOMAIN_PRESETS = Object.freeze([
  { id: 'ai-claude', label: 'Claude & Anthropic', domains: ['claude.ai', 'anthropic.com', 'claudeusercontent.com'] },
  { id: 'ai-openai', label: 'ChatGPT & OpenAI', domains: ['chatgpt.com', 'openai.com', 'oaistatic.com', 'oaiusercontent.com'] },
  { id: 'ai-google', label: 'Gemini & AI Studio', domains: ['gemini.google.com', 'aistudio.google.com', 'generativelanguage.googleapis.com', 'makersuite.google.com'] },
  { id: 'ai-cursor', label: 'Cursor & Dev AI', domains: ['cursor.com', 'cursor.sh', 'perplexity.ai'] },
  { id: 'auth-oauth', label: 'OAuth Login (Google / Apple)', domains: ['accounts.google.com', 'appleid.apple.com', 'challenges.cloudflare.com'] },
  { id: 'leak-check', label: 'Leak & IP Checkers', domains: ['ipinfo.io', 'ipwho.is', 'ip-api.com', 'ipleak.net', 'browserleaks.com', 'whoer.net', 'ifconfig.me', 'cloudflare.com'] },
]);

export const PRIVATE_HOST_SUFFIXES = ['.local', '.localhost', '.internal', '.lan', '.home', '.arpa'];

export function normalizeDomainRule(raw) {
  if (typeof raw !== 'string') return null;
  let s = raw.trim().toLowerCase();
  if (!s) return null;
  if (s.includes('://')) {
    try {
      s = new URL(s).hostname;
    } catch {
      return null;
    }
  }
  s = s.split('/')[0].split(':')[0].trim();
  if (s.startsWith('*.')) s = s.slice(2);
  if (s.startsWith('.')) s = s.slice(1);
  if (!s || s.length > 253 || !/^[a-z0-9.-]+$/.test(s) || s.includes('..') || !s.includes('.')) {
    return null;
  }
  return s;
}

export function normalizeDomainList(list) {
  const seen = new Set();
  const out = [];
  for (const item of Array.isArray(list) ? list : []) {
    const clean = normalizeDomainRule(item);
    if (clean && !seen.has(clean)) {
      seen.add(clean);
      out.push(clean);
    }
  }
  return out;
}

export function extractHostname(urlStr) {
  if (typeof urlStr !== 'string') return null;
  try {
    const u = new URL(urlStr);
    if (u.protocol !== 'http:' && u.protocol !== 'https:' && u.protocol !== 'ws:' && u.protocol !== 'wss:') {
      return null;
    }
    return u.hostname.toLowerCase().replace(/^\[|\]$/g, '');
  } catch {
    return null;
  }
}

export function isPrivateOrLocalHost(host) {
  if (!host) return true;
  const h = host.toLowerCase().replace(/^\[|\]$/g, '');
  if (h === 'localhost' || h === '::1' || h === '0.0.0.0') return true;
  for (const suf of PRIVATE_HOST_SUFFIXES) {
    if (h.endsWith(suf)) return true;
  }
  if (/^127\./.test(h) || /^10\./.test(h) || /^192\.168\./.test(h) || /^169\.254\./.test(h)) return true;
  const m172 = h.match(/^172\.(\d{1,3})\./);
  if (m172) {
    const oct = Number(m172[1]);
    if (oct >= 16 && oct <= 31) return true;
  }
  const m100 = h.match(/^100\.(\d{1,3})\./);
  if (m100) {
    const oct = Number(m100[1]);
    if (oct >= 64 && oct <= 127) return true;
  }
  if (/^(fe80|fc00|fd[0-9a-f]{2}):/i.test(h)) return true;
  return false;
}

export function hostMatchesRule(host, domainRule) {
  if (!host || !domainRule) return false;
  const h = host.toLowerCase();
  const d = domainRule.toLowerCase();
  return h === d || h.endsWith(`.${d}`);
}

export function shouldRouteHost(host, mode, domains, bypassDomains = []) {
  if (!host || isPrivateOrLocalHost(host)) return false;
  if (mode === 'all') {
    const bypass = normalizeDomainList(bypassDomains);
    return !bypass.some((rule) => hostMatchesRule(host, rule));
  }
  if (mode !== 'split') return false;
  const normalized = normalizeDomainList(domains);
  return normalized.some((rule) => hostMatchesRule(host, rule));
}

export function buildMatchPatterns(domains) {
  const clean = normalizeDomainList(domains);
  const patterns = [];
  for (const d of clean) {
    patterns.push(`*://${d}/*`, `*://*.${d}/*`);
  }
  return patterns;
}

const ALLOWED_PROXY_SCHEMES = new Set(['socks', 'socks4', 'socks5', 'socks5h', 'http', 'https']);

export function parseProxyEndpoint(raw, fallbackPort = 17990) {
  const input = typeof raw === 'string' ? raw.trim() : '';
  if (!input) {
    return { scheme: 'socks5', host: '127.0.0.1', port: Number(fallbackPort) || 17990, username: '', password: '' };
  }
  const hasExplicitScheme = /^[a-z0-9+.-]+:\/\//i.test(input);
  const withScheme = hasExplicitScheme ? input : `socks5://${input}`;
  const u = new URL(withScheme);
  const rawScheme = u.protocol.replace(/:$/, '').toLowerCase();
  if (!ALLOWED_PROXY_SCHEMES.has(rawScheme)) {
    throw new Error(
      `${rawScheme}:// links require the Egress Engine helper (Chrome/Firefox extensions cannot run ${rawScheme} directly). Enter a SOCKS5, HTTP, or HTTPS proxy (e.g. 127.0.0.1:10808 or https://user:pass@host:443).`,
    );
  }
  const scheme = rawScheme === 'https' ? 'https' : rawScheme === 'http' ? 'http' : 'socks5';
  const port = Number(u.port) || (scheme === 'https' ? 443 : scheme === 'http' ? 8080 : Number(fallbackPort) || 17990);
  const cleanHost = u.hostname.replace(/^\[|\]$/g, '').toLowerCase();
  const validHost = /^[a-z0-9.-]+$/i.test(cleanHost) || /^[0-9a-f:]+$/i.test(cleanHost);
  if (!cleanHost || !validHost || port < 1 || port > 65535) {
    throw new Error('Invalid proxy address (example: 127.0.0.1:10808 or https://user:pass@proxy.example.com:443)');
  }
  if (!hasExplicitScheme && !u.port) {
    throw new Error('Include a port number for direct proxy addresses (example: 127.0.0.1:10808)');
  }
  return {
    scheme,
    host: u.hostname,
    port,
    username: decodeURIComponent(u.username || ''),
    password: decodeURIComponent(u.password || ''),
  };
}

export function isValidProxyEndpoint(raw, fallbackPort = 17990) {
  if (typeof raw !== 'string' || !raw.trim()) return false;
  try {
    parseProxyEndpoint(raw, fallbackPort);
    return true;
  } catch {
    return false;
  }
}

/**
 * Classifies one pasted user input as a direct SOCKS/HTTP/HTTPS proxy,
 * a PerRoute share link / JSON / Clash YAML batch (vless/vmess/trojan/ss/outline/json),
 * or a subscription URL (https/ssconf).
 */
export function classifyConnectionInput(raw) {
  const input = typeof raw === 'string' ? raw.trim().replace(/^\uFEFF/, '') : '';
  if (!input) return { kind: 'empty' };

  // 1. JSON configs (Xray, Sing-box, Outline JSON, SIP008 server arrays, raw VMess JSON)
  if (input.startsWith('{') || input.startsWith('[')) {
    try {
      JSON.parse(input);
    } catch {
      throw new Error('Invalid JSON configuration. Check brackets/quotes and try again.');
    }
    return { kind: 'engine-links', links: input };
  }

  // 2. Clash YAML proxy lists
  if (/^\s*proxies\s*:/m.test(input) || /^\s*-\s*\{?\s*name\s*:/m.test(input)) {
    return { kind: 'engine-links', links: input };
  }

  const normalizedLines = input
    .split(/\r?\n/)
    .map((rawLine) => {
      const t = rawLine.trim();
      if (/^outline:\/\/(?:ss|ssconf|https?):\/\//i.test(t)) {
        return t.slice('outline://'.length);
      }
      return t;
    })
    .filter(Boolean);
  const first = normalizedLines[0] || '';

  if (/^ssconf:\/\//i.test(first) && normalizedLines.length === 1) {
    return { kind: 'engine-sub', subscriptionUrl: first };
  }

  if (normalizedLines.some((l) => /^(?:vless|vmess|trojan|ss|ssr|ssconf|hy2|hysteria2|tuic|wg|wireguard):\/\//i.test(l))) {
    return { kind: 'engine-links', links: normalizedLines.join('\n') };
  }

  // 3. Base64-encoded subscription content pasted directly (without http URL)
  if (normalizedLines.length === 1 && /^[A-Za-z0-9+/=_-]{24,}$/.test(first) && !first.includes(':')) {
    try {
      const b64 = first.replace(/-/g, '+').replace(/_/g, '/');
      const pad = b64.length % 4 === 0 ? b64 : b64 + '='.repeat(4 - (b64.length % 4));
      const decoded = atob(pad).trim();
      if (
        decoded.startsWith('{')
        || decoded.startsWith('[')
        || /(?:vless|vmess|trojan|ss|ssr|ssconf):\/\//i.test(decoded)
        || /^\s*proxies\s*:/m.test(decoded)
      ) {
        return { kind: 'engine-links', links: input };
      }
    } catch {
      /* not valid base64 payload; continue to proxy parser */
    }
  }

  if (/^socks(?:4|5|5h)?:\/\//i.test(first)) {
    parseProxyEndpoint(first);
    return { kind: 'proxy', proxyEndpoint: first };
  }

  if (/^https?:\/\//i.test(first) && normalizedLines.length === 1) {
    const u = new URL(first);
    const hasSubPath = (u.pathname && u.pathname !== '/') || Boolean(u.search);
    if (hasSubPath && !u.username && !u.password) {
      return { kind: 'engine-sub', subscriptionUrl: first };
    }
    parseProxyEndpoint(first);
    return { kind: 'proxy', proxyEndpoint: first };
  }

  // Bare host:port (e.g., 127.0.0.1:10808) -> direct SOCKS5 proxy
  parseProxyEndpoint(first);
  return { kind: 'proxy', proxyEndpoint: first };
}

/**
 * Generates a Chromium PAC script.
 * - Direct/LAN addresses always bypass.
 * - In `split` mode, only matched domains enter the tunnel.
 * - Supports both PerRoute Engine dual loopback listeners and standalone SOCKS5/HTTP/HTTPS proxies.
 */
export function buildChromiumPacScript({
  mode,
  domains,
  bypassDomains = [],
  socksPort = 17990,
  httpPort = 17991,
  standaloneProxy = null,
  killSwitch = true,
  blackholeOnly = false,
}) {
  const cleanDomains = normalizeDomainList(domains);
  const cleanBypass = normalizeDomainList(bypassDomains);
  const domainsJson = JSON.stringify(cleanDomains);
  const bypassJson = JSON.stringify(cleanBypass);
  let baseProxy;
  if (standaloneProxy?.host && standaloneProxy?.port) {
    const kw = standaloneProxy.scheme === 'https' ? 'HTTPS' : standaloneProxy.scheme === 'http' ? 'PROXY' : 'SOCKS5';
    baseProxy = `${kw} ${standaloneProxy.host}:${standaloneProxy.port}`;
  } else {
    baseProxy = `SOCKS5 127.0.0.1:${socksPort}; PROXY 127.0.0.1:${httpPort}`;
  }
  const tunnelChain = blackholeOnly
    ? 'PROXY 127.0.0.1:9'
    : killSwitch
      ? `${baseProxy}; PROXY 127.0.0.1:9`
      : `${baseProxy}; DIRECT`;
  const isAll = mode === 'all';

  return `function FindProxyForURL(url, host) {
  var h = (host || "").toLowerCase();
  if (!h || isPlainHostName(h) || h === "localhost" || h === "127.0.0.1" || h === "::1") return "DIRECT";
  if (dnsDomainIs(h, ".local") || dnsDomainIs(h, ".localhost") || dnsDomainIs(h, ".internal")) return "DIRECT";
  if (/^\\d{1,3}(\\.\\d{1,3}){3}$/.test(h)) {
    if (isInNet(h, "127.0.0.0", "255.0.0.0") || isInNet(h, "10.0.0.0", "255.0.0.0") || isInNet(h, "172.16.0.0", "255.240.0.0") || isInNet(h, "192.168.0.0", "255.255.0.0") || isInNet(h, "169.254.0.0", "255.255.0.0")) {
      return "DIRECT";
    }
  }
  if (${isAll ? 'true' : 'false'}) {
    var bypass = ${bypassJson};
    for (var j = 0; j < bypass.length; j++) {
      var b = bypass[j];
      if (h === b || dnsDomainIs(h, "." + b)) {
        return "DIRECT";
      }
    }
    return ${JSON.stringify(tunnelChain)};
  }
  var rules = ${domainsJson};
  for (var i = 0; i < rules.length; i++) {
    var d = rules[i];
    if (h === d || dnsDomainIs(h, "." + d)) {
      return ${JSON.stringify(tunnelChain)};
    }
  }
  return "DIRECT";
}`;
}

/**
 * Computes Firefox `browser.proxy.onRequest` response object.
 * Guarantees `proxyDNS: true` on SOCKS5 routes to eliminate Firefox local DNS leaks.
 */
export function decideFirefoxProxy(
  url,
  { enabled, mode, domains, bypassDomains = [], socksPort = 17990, standaloneProxy = null, killSwitch = true, killSwitchTripped = false, initiatorUrl = '' },
) {
  const host = extractHostname(url);
  if (!host || isPrivateOrLocalHost(host)) {
    return { type: 'direct' };
  }
  const cleanBypass = normalizeDomainList(bypassDomains);
  const hostExplicitlyBypassed = mode === 'all' && cleanBypass.some((rule) => hostMatchesRule(host, rule));
  const originHost = initiatorUrl ? extractHostname(initiatorUrl) : null;
  const route = !hostExplicitlyBypassed && (
    shouldRouteHost(host, mode, domains, cleanBypass)
    || (Boolean(originHost) && !isPrivateOrLocalHost(originHost) && shouldRouteHost(originHost, mode, domains, cleanBypass))
  );
  if (!route) {
    return { type: 'direct' };
  }
  if (killSwitchTripped) {
    return killSwitch ? { type: 'http', host: '127.0.0.1', port: 9 } : { type: 'direct' };
  }
  if (!enabled) {
    return { type: 'direct' };
  }
  if (standaloneProxy?.host && standaloneProxy?.port) {
    const out = {
      type: standaloneProxy.scheme === 'https' ? 'https' : standaloneProxy.scheme === 'http' ? 'http' : 'socks',
      host: standaloneProxy.host,
      port: Number(standaloneProxy.port),
    };
    if (out.type === 'socks') {
      out.proxyDNS = true;
      if (standaloneProxy.username) out.username = standaloneProxy.username;
      if (standaloneProxy.password) out.password = standaloneProxy.password;
    }
    return out;
  }
  return {
    type: 'socks',
    host: '127.0.0.1',
    port: Number(socksPort) || 17990,
    proxyDNS: true,
  };
}
