# PerRoute Next (`perroute-clean`) — Architecture & MVP Specification

> **Status:** Architecture & MVP Design (Pre-Implementation)  
> **Target Platforms:** macOS, Windows, Linux, Android, iOS, Browser (MV3 Extension)

---

## 1. Non-Negotiable Core Pillars

### Pillar 1 — Zero-Leak Location Shield
Strict services (such as **Claude Desktop**, **Claude Code**, **ChatGPT**, **Cursor**, financial/AI platforms, and modern browsers) must **never** be able to detect the user's real geographic location through any network, DNS, OS, or runtime fingerprint vector:
1. **Network & IPv6 Isolation:** All tunnelled traffic flows over the encrypted upstream. If the exit node lacks IPv6, real ISP IPv6 traffic is blackholed/dropped so the ISP prefix cannot leak.
2. **DNS Leak Prevention:** Zero plain ISP DNS queries for tunnelled apps; DNS resolves remotely inside the tunnel (`FakeDNS` / remote `DoH`/`DoT` over proxy).
3. **UDP / QUIC Control:** Tunnelled apps either route UDP/QUIC cleanly through the tunnel or block QUIC cleanly so browsers cannot silently fall back to direct UDP.
4. **macOS Kill Switch** uses the saved setting on disconnect, failed connection, desktop quit and daemon startup. A fresh installation defaults to off.

| Tunnel offline | Global | Split |
| --- | --- | --- |
| Switch off | All apps direct | All apps direct |
| Switch on | Block outbound app traffic with PF | Block selected apps with sing-box. Others stay direct. An empty selection blocks nothing. |

Unlock saves the off setting. Desktop quit keeps the daemon running when the switch is on. Force-stopping the daemon releases the helper lock for recovery. The browser daemon has no host firewall role. Split attribution uses process and bundle matches with service domains for shared helpers. Shared macOS services and TUN replacement during restarts limit isolation. A policy error means enforcement is unconfirmed.
5. **OS, Shell & Runtime Timezone/Locale Sync:** Automatically align `TZ`, `LC_TIME`, `LANG`, and runtime proxy flags (`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY=socks5h://`, `NODE_USE_ENV_PROXY=1`) with the exit server's geographic profile (`GeoProfile`), and restore prior host values atomically on disconnect or crash.
6. **Browser & Electron Fingerprint Shield:** Override `Intl.DateTimeFormat`, `Date.prototype.getTimezoneOffset`, `navigator.language`/`languages`, `Accept-Language`, `Geolocation` (matched to exit city), disable non-proxied WebRTC UDP (`disable_non_proxied_udp`), scrub leaking headers (`Server-Timing`), and launch Chromium/Electron with `--disable-features=AsyncDns` + isolated profiles.
7. **Smart Relaunch Guard:** Detect sensitive GUI/Electron apps (e.g. Claude Desktop, Cursor) that were already running *before* Connect (and therefore cached startup DNS/timezone/sockets), and offer a one-click **Clean Relaunch** inside the shielded environment.
8. **Pre-Flight Leak Gate:** Before showing **"Protected"**, automatically verify through the live tunnel:
   - Exit IP ≠ Direct ISP IP (and no IPv6 leak)
   - Remote DNS resolver country == Exit server country
   - Active OS/shell `TZ` & browser `Intl` timezone == Exit server timezone
   - WebRTC host/srflx candidates do not expose ISP/LAN IP
9. **Clean Exit Awareness (ASN / Chain Proxy):** Surface IP reputation / Datacenter vs Residential risk, and support multi-hop Chain Proxy (e.g., personal VPS → clean residential/exit SOCKS5) because no client software can hide a blacklisted datacenter IP ASN on its own.

---

### Pillar 2 — True Per-App Split-Tunneling
Users can precisely choose **which apps go through the tunnel** and **which apps stay on direct normal internet**:
- **Tunnelled Apps:** Route exclusively through the assigned exit server (Main, Custom, or Auto-Best), receive full **Location/Timezone/WebRTC/DNS Shield**, and are protected by the **Fail-Closed Kill Switch**.
- **Direct Apps:** Use the normal ISP connection at full speed with zero proxy overhead and zero interference with local/domestic services.

#### Solving the Split-Tunnel vs. Global Shield Conflict
- In **Per-App Split Mode**, PerRoute must **not** blindly force global `HTTP_PROXY` onto unselected apps.
- Instead:
  - Kernel/OS per-app capture routes **only** selected executables/apps through the tunnel.
  - CLI/Electron wrappers (`Claude Code`, `Node`, `Terminal`, `Workspaces`) inject `TZ`/`LC_TIME`/loopback proxy strictly into shielded shells & launched/selected apps, leaving unselected apps direct.
  - In **Global Strict Mode**, everything (system traffic + DNS + IPv6 blackhole + OS `TZ`) is locked inside the tunnel.

#### Platform Per-App Implementation Strategy
| Platform | Per-App Split Mechanism | Notes |
|---|---|---|
| **Windows** | `sing-box` TUN (`process_path` / `process_name` rules) or `WinDivert` + Scoped Env | True kernel-level per-app split + Kill Switch |
| **macOS** | Signed `NETransparentProxyProvider` (`sing-box`) + Scoped App/CLI Shield Launcher | Socket-level per-app split when helper is installed; scoped wrapper + Workspaces fallback in standalone mode |
| **Linux** | `sing-box` TUN (process/cgroup/UID rules) + Scoped Env | Native kernel routing + shell shield |
| **Android** | `VpnService.Builder.addAllowedApplication` / `addDisallowedApplication` | OS-native per-app split-tunneling |
| **iOS** | `NEPacketTunnelProvider` full-device TUN + Domain/Geo/CIDR split rules | Apple restricts third-party app-level VPN splitting outside MDM; iOS achieves split routing via smart domain/geo/CIDR rules + Safari/Web shield |
| **Browser** | MV3 Extension + Native Messaging / Local Helper | Per-domain/profile routing + full JS/DNR/WebRTC Location Shield |

---

## 2. Recommended Tech Stack

- **Shared Core (`perroute-core` in Rust + `UniFFI` / `flutter_rust_bridge`):**
  - Protocol link & subscription parsers (`VLESS`, `VMess`, `Trojan`, `Shadowsocks`, JSON)
  - Config generator (`sing-box` / `xray-core`) with strict anti-leak DNS & routing rules
  - `GeoProfile` resolver (`Country/Colo/City -> IANA TZ, Locale, Accept-Language, Coords`)
  - `LeakGate` verifier (Exit IP, DNS country, IPv6 leak, WebRTC, TZ match)
  - Encrypted state & backup store
- **Tunnel Engine (`libbox / sing-box` + `xray-core`):**
  - Embedded static library (`XCFramework` on iOS, `.aar`/`.so` on Android)
  - Managed child process / TUN service on Desktop (macOS, Windows, Linux)
- **Unified UI:**
  - **Primary Pick:** **Flutter + Rust Core** (most mature single UI across iOS, Android, macOS, Windows, Linux with clean background VPN lifecycle bridging)
  - **Alternative:** **Tauri v2 (Rust + React/TypeScript)** (smallest desktop footprint + UI code sharing with MV3 Browser Extension)

---

## 3. Clean Module Structure (`perroute-clean/`)

```text
perroute-clean/
├── DESIGN.md                  # This architectural contract
├── perroute-core/             # Rust shared core (parsers, config, geo-shield, leak-gate, crypto)
├── engine-adapters/           # Desktop binary/TUN runner, Android VpnService, iOS PacketTunnelProvider
├── platform-shields/          # Atomic OS proxy/TZ/shell shields + crash recovery guards
├── app-ui/                    # Single unified UI (Connect + LeakGate | Servers | Apps | Settings)
└── browser-extension/         # MV3 Location, Timezone & WebRTC Shield extension
```

---

## 4. Phase 1 MVP Scope (Clean-Room Launch)

1. **Servers & Subscriptions:** Import links/subscriptions, real-tunnel latency probe, clean server list.
2. **Split-Tunnel + Tunnel Engine:**
   - Per-App selection (Tunnelled vs. Direct) + Global mode toggle.
   - `sing-box` / `xray` lifecycle with zero loopback env pollution.
3. **Zero-Leak Shield + Leak Gate:**
   - Auto `TZ`/Locale/Proxy shield for selected apps & CLIs (`Claude Code`, `Claude Desktop`, terminals, Workspaces).
   - Automatic Pre-Flight Leak Gate before showing **"Protected"**.
   - Atomic crash-proof restore on Disconnect / Quit / Crash.
4. **Single Clean UI (4 Screens):**
   - **Connect** (Big status + Leak Gate badge + active tunnelled/direct summary)
   - **Servers** (Nodes + Subscriptions + Ping)
   - **Apps** (Split-tunnel app selector + Clean Relaunch + Workspaces)
   - **Settings** (Mode, Auto-Shield, Kill Switch, Recovery)

### Browser helper isolation

The extension uses the native host `perroute.browser.host` and a dedicated
`browser-daemon` process. Its state and token live in `~/.perroute-browser`.
The control, SOCKS and HTTP listeners use loopback ports 17999, 17990 and
17991. Legacy desktop pairing is cleared on upgrade. Import server links
separately in the browser helper. Existing external proxies remain configurable.

The browser helper cannot install or change TUN, PF, system proxies or desktop
app rules. Its outbound sockets still obey system routing and firewall rules.
A global desktop lock can therefore prevent browser connections.
