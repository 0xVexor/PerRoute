use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Vless,
    Vmess,
    Trojan,
    Shadowsocks,
    Socks5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyNode {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub server: String,
    pub port: u16,
    pub secret: String,
    pub params: BTreeMap<String, String>,
}

impl ProxyNode {
    pub fn param(&self, key: &str) -> Option<&str> {
        self.params.get(key).map(|s| s.as_str()).filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutingMode {
    /// Only explicitly selected apps/domains enter the tunnel; unselected apps use direct internet.
    SplitPerApp,
    /// All system traffic, DNS, and IPv6 are forced into or blackholed by the tunnel.
    GlobalStrict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelEngine {
    SingBox,
    Xray,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppTarget {
    pub display_name: String,
    /// Process executable name or absolute bundle/binary path (e.g. "claude", "Cursor.app", "chrome.exe").
    pub identifier: String,
    /// Optional dedicated server id; None uses the main exit server.
    pub server_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShieldPolicy {
    pub mode: RoutingMode,
    pub engine: TunnelEngine,
    pub socks_port: u16,
    pub http_port: u16,
    /// Remote DoH URL resolved strictly inside the tunnel (never direct ISP DNS).
    pub remote_dns: String,
    /// Block real IPv6 traffic whenever the exit server does not carry IPv6.
    pub blackhole_ipv6: bool,
    /// Block UDP/443 QUIC so browsers & apps fall back to TLS/TCP inside the tunnel cleanly.
    pub block_quic: bool,
    /// Fail-closed kill switch for tunnelled apps when the upstream disconnects.
    pub kill_switch: bool,
    /// Block private/LAN ranges for tunnelled apps (recommended on untrusted networks).
    pub isolate_lan: bool,
    /// Enable OS-level TUN inbound on `sing-box` for transparent per-app kernel capture.
    pub tun_enabled: bool,
    /// Optional second-hop exit server (e.g. VPS -> clean residential/exit SOCKS5).
    pub chain_exit: Option<ProxyNode>,
}

impl Default for ShieldPolicy {
    fn default() -> Self {
        Self {
            mode: RoutingMode::SplitPerApp,
            engine: TunnelEngine::SingBox,
            socks_port: 17890,
            http_port: 17891,
            remote_dns: "https://1.1.1.1/dns-query".to_string(),
            blackhole_ipv6: true,
            block_quic: true,
            kill_switch: true,
            isolate_lan: true,
            tun_enabled: false,
            chain_exit: None,
        }
    }
}


/// Keep command targets distinct from similarly named desktop bundles.
pub const CLI_TARGETS: &[(&str, &str)] = &[
        ("Claude Code CLI", "claude"),
        ("OpenAI Codex CLI", "codex"),
        ("Cursor CLI", "cursor"),
        ("OpenCode CLI", "opencode"),
        ("Gemini CLI", "gemini"),
        ("Ollama CLI", "ollama"),
        ("Node.js Runtime", "node"),
        ("Python Runtime", "python3"),
        ("Python", "python"),
        ("cURL CLI", "curl"),
        ("Git CLI", "git"),
    ];

impl AppTarget {
    pub fn is_catalog_command(&self) -> bool {
        CLI_TARGETS.iter().any(|&(display, bin)| {
            self.identifier == bin && self.display_name == display
        })
    }
}
