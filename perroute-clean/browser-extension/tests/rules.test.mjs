import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {
  buildChromiumPacScript,
  buildMatchPatterns,
  classifyConnectionInput,
  decideFirefoxProxy,
  hostMatchesRule,
  isPrivateOrLocalHost,
  normalizeDomainList,
  normalizeDomainRule,
  parseProxyEndpoint,
} from '../src/shared/rules.js';

function evalChromiumPac(script, url, host) {
  const ctx = {
    isPlainHostName: (h) => !h.includes('.'),
    dnsDomainIs: (h, domain) => h.endsWith(domain),
    isInNet: (ip, net, mask) => {
      if (!/^\d+\.\d+\.\d+\.\d+$/.test(ip)) {
        throw new Error(`DNS LEAK: isInNet called with non-IP hostname "${ip}"`);
      }
      const toInt = (s) => s.split('.').reduce((acc, oct) => (acc << 8) + Number(oct), 0) >>> 0;
      return (toInt(ip) & toInt(mask)) === (toInt(net) & toInt(mask));
    },
  };
  vm.createContext(ctx);
  vm.runInContext(script, ctx);
  return ctx.FindProxyForURL(url, host);
}

test('domain normalization & strict boundary matching', () => {
  assert.equal(normalizeDomainRule('https://www.Claude.AI/chats/123'), 'www.claude.ai');
  assert.equal(normalizeDomainRule('*.anthropic.com:443'), 'anthropic.com');
  assert.deepEqual(normalizeDomainList(['claude.ai', 'https://claude.ai/login', 'bad']), ['claude.ai']);

  assert.equal(hostMatchesRule('claude.ai', 'claude.ai'), true);
  assert.equal(hostMatchesRule('api.claude.ai', 'claude.ai'), true);
  assert.equal(hostMatchesRule('evilclaude.ai', 'claude.ai'), false);
  assert.equal(isPrivateOrLocalHost('192.168.1.1'), true);
  assert.equal(isPrivateOrLocalHost('fe80::1'), true);
  assert.equal(isPrivateOrLocalHost('claude.ai'), false);
  assert.deepEqual(buildMatchPatterns(['claude.ai']), ['*://claude.ai/*', '*://*.claude.ai/*']);
});

test('Chromium PAC splits traffic accurately and enforces fail-closed blackhole on kill switch', () => {
  const pac = buildChromiumPacScript({
    mode: 'split',
    domains: ['claude.ai'],
    socksPort: 17890,
    httpPort: 17891,
    killSwitch: true,
  });

  assert.equal(evalChromiumPac(pac, 'https://claude.ai/', 'claude.ai'), 'SOCKS5 127.0.0.1:17890; PROXY 127.0.0.1:17891; PROXY 127.0.0.1:9');
  assert.equal(evalChromiumPac(pac, 'https://api.claude.ai/v1', 'api.claude.ai'), 'SOCKS5 127.0.0.1:17890; PROXY 127.0.0.1:17891; PROXY 127.0.0.1:9');
  assert.equal(evalChromiumPac(pac, 'https://example.ir/', 'example.ir'), 'DIRECT');
  assert.equal(evalChromiumPac(pac, 'http://localhost:8080/', 'localhost'), 'DIRECT');
  assert.equal(evalChromiumPac(pac, 'http://192.168.1.50/', '192.168.1.50'), 'DIRECT');

  const blackholePac = buildChromiumPacScript({
    mode: 'split',
    domains: ['claude.ai'],
    blackholeOnly: true,
  });
  assert.equal(evalChromiumPac(blackholePac, 'https://claude.ai/', 'claude.ai'), 'PROXY 127.0.0.1:9');
  assert.equal(evalChromiumPac(blackholePac, 'https://example.ir/', 'example.ir'), 'DIRECT');
});

test('Firefox proxy.onRequest enables proxyDNS:true and blackholes on kill switch', () => {
  const cfg = {
    enabled: true,
    mode: 'split',
    domains: ['claude.ai'],
    socksPort: 17890,
    killSwitch: true,
    killSwitchTripped: false,
  };

  assert.deepEqual(decideFirefoxProxy('https://claude.ai/chat', cfg), {
    type: 'socks',
    host: '127.0.0.1',
    port: 17890,
    proxyDNS: true,
  });
  assert.deepEqual(decideFirefoxProxy('https://local.bank.ir/', cfg), { type: 'direct' });
  assert.deepEqual(decideFirefoxProxy('http://127.0.0.1:17899/status', cfg), { type: 'direct' });

  assert.deepEqual(decideFirefoxProxy('https://claude.ai/chat', { ...cfg, killSwitchTripped: true }), {
    type: 'http',
    host: '127.0.0.1',
    port: 9,
  });
  assert.deepEqual(decideFirefoxProxy('https://local.bank.ir/', { ...cfg, killSwitchTripped: true }), {
    type: 'direct',
  });
});

test('Standalone Browser-Only Proxy endpoints work for SOCKS5, HTTP, HTTPS and auth across Chrome & Firefox', () => {
  const parsed = parseProxyEndpoint('https://alice:s3cr3t@edge.example.com:8443');
  assert.deepEqual(parsed, {
    scheme: 'https',
    host: 'edge.example.com',
    port: 8443,
    username: 'alice',
    password: 's3cr3t',
  });

  const pac = buildChromiumPacScript({
    mode: 'split',
    domains: ['claude.ai'],
    standaloneProxy: parsed,
    killSwitch: true,
  });
  assert.equal(evalChromiumPac(pac, 'https://claude.ai/', 'claude.ai'), 'HTTPS edge.example.com:8443; PROXY 127.0.0.1:9');
  assert.equal(evalChromiumPac(pac, 'https://ir.example.com/', 'ir.example.com'), 'DIRECT');

  const socks = parseProxyEndpoint('socks5://u:p@127.0.0.1:10808');
  assert.deepEqual(
    decideFirefoxProxy('https://claude.ai/', {
      enabled: true,
      mode: 'split',
      domains: ['claude.ai'],
      standaloneProxy: socks,
    }),
    {
      type: 'socks',
      host: '127.0.0.1',
      port: 10808,
      proxyDNS: true,
      username: 'u',
      password: 'p',
    },
  );

  assert.deepEqual(
    decideFirefoxProxy('https://challenges.cloudflare.com/turnstile', {
      enabled: true,
      mode: 'split',
      domains: ['claude.ai'],
      standaloneProxy: socks,
      initiatorUrl: 'https://claude.ai/chat',
    }),
    {
      type: 'socks',
      host: '127.0.0.1',
      port: 10808,
      proxyDNS: true,
      username: 'u',
      password: 'p',
    },
  );

  assert.throws(
    () => parseProxyEndpoint('vless://12345678-1234-1234-1234-123456789012@example.com:443#test'),
    /Egress Engine helper/i,
  );
  assert.throws(
    () => parseProxyEndpoint('ss://YWVzLTI1Ni1nY206cGFzcw==@1.2.3.4:8388'),
    /SOCKS5, HTTP, or HTTPS proxy/i,
  );
});

test('classifyConnectionInput routes links, subscriptions, and direct proxies uniformly', () => {
  assert.deepEqual(classifyConnectionInput(''), { kind: 'empty' });
  assert.deepEqual(
    classifyConnectionInput('https://srvtogo.com:8000/sub/djMsNDA5MzAsMTc5NTg4?format=v2ray'),
    { kind: 'engine-sub', subscriptionUrl: 'https://srvtogo.com:8000/sub/djMsNDA5MzAsMTc5NTg4?format=v2ray' },
  );
  assert.deepEqual(
    classifyConnectionInput('ssconf://nocdn.npveniltuo.com/en/a9a04b45ff/3f641fcc55#a9a04b45ff'),
    { kind: 'engine-sub', subscriptionUrl: 'ssconf://nocdn.npveniltuo.com/en/a9a04b45ff/3f641fcc55#a9a04b45ff' },
  );
  assert.deepEqual(
    classifyConnectionInput('vless://uuid@example.com:443#uk'),
    { kind: 'engine-links', links: 'vless://uuid@example.com:443#uk' },
  );
  assert.deepEqual(
    classifyConnectionInput('127.0.0.1:10808'),
    { kind: 'proxy', proxyEndpoint: '127.0.0.1:10808' },
  );
  assert.deepEqual(
    classifyConnectionInput('http://127.0.0.1:10809'),
    { kind: 'proxy', proxyEndpoint: 'http://127.0.0.1:10809' },
  );
  assert.deepEqual(
    classifyConnectionInput('https://alice:s3cr3t@edge.example.com:8443'),
    { kind: 'proxy', proxyEndpoint: 'https://alice:s3cr3t@edge.example.com:8443' },
  );
});

test('all-mode routes default traffic via VPN while honoring bypassDomains exceptions', () => {
  const pac = buildChromiumPacScript({
    mode: 'all',
    domains: [],
    bypassDomains: ['bank.ir', 'digikala.com'],
    socksPort: 17890,
    httpPort: 17891,
    killSwitch: true,
  });
  assert.equal(evalChromiumPac(pac, 'https://gemini.google.com/', 'gemini.google.com'), 'SOCKS5 127.0.0.1:17890; PROXY 127.0.0.1:17891; PROXY 127.0.0.1:9');
  assert.equal(evalChromiumPac(pac, 'https://online.bank.ir/', 'online.bank.ir'), 'DIRECT');
  assert.equal(evalChromiumPac(pac, 'https://digikala.com/', 'digikala.com'), 'DIRECT');

  const fxCfg = {
    enabled: true,
    mode: 'all',
    domains: [],
    bypassDomains: ['bank.ir'],
    socksPort: 17890,
    killSwitch: true,
  };
  assert.deepEqual(decideFirefoxProxy('https://gemini.google.com/', fxCfg), {
    type: 'socks',
    host: '127.0.0.1',
    port: 17890,
    proxyDNS: true,
  });
  assert.deepEqual(decideFirefoxProxy('https://online.bank.ir/', fxCfg), { type: 'direct' });
});

test('classifyConnectionInput handles JSON, Outline, SS, Clash YAML, and Base64 blobs without corrupting proxy mode', () => {
  const xrayJson = '{\n  "outbounds": [\n    { "protocol": "vless", "settings": {} }\n  ]\n}';
  assert.deepEqual(classifyConnectionInput(xrayJson), { kind: 'engine-links', links: xrayJson });

  const outlineJson = '{"server":"1.2.3.4","server_port":8388,"password":"p","method":"aes-256-gcm"}';
  assert.deepEqual(classifyConnectionInput(outlineJson), { kind: 'engine-links', links: outlineJson });

  assert.throws(() => classifyConnectionInput('{ invalid json'), /Invalid JSON/i);

  assert.deepEqual(
    classifyConnectionInput('outline://ss://YWVzLTI1Ni1nY206cGFzcw==@1.2.3.4:8388/?outline=1#OutlineNode'),
    { kind: 'engine-links', links: 'ss://YWVzLTI1Ni1nY206cGFzcw==@1.2.3.4:8388/?outline=1#OutlineNode' },
  );

  assert.deepEqual(
    classifyConnectionInput('outline://ssconf://example.com/key.json#MyKey'),
    { kind: 'engine-sub', subscriptionUrl: 'ssconf://example.com/key.json#MyKey' },
  );

  const clashYaml = 'proxies:\n  - {name: DE, type: ss, server: 1.2.3.4, port: 443}';
  assert.deepEqual(classifyConnectionInput(clashYaml), { kind: 'engine-links', links: clashYaml });

  const b64Sub = Buffer.from('ss://YWVzLTI1Ni1nY206cGFzcw==@1.2.3.4:8388#DE', 'utf8').toString('base64');
  assert.deepEqual(classifyConnectionInput(b64Sub), { kind: 'engine-links', links: b64Sub });
});
