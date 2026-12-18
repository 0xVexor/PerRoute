use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use perroute_core::json_mini::{parse_json, JsonValue};
use perroute_core::model::{AppTarget, Protocol, ProxyNode, RoutingMode, ShieldPolicy, TunnelEngine};

use crate::engine::write_atomic;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SubscriptionMeta {
    pub url: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub auto_update: bool,
    pub upload_bytes: Option<u64>,
    pub download_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_at: Option<u64>,
    pub update_interval_hours: Option<u32>,
    pub support_url: Option<String>,
    pub web_page_url: Option<String>,
    pub node_count: usize,
    pub updated_at: Option<u64>,
    pub last_error: Option<String>,
}

impl SubscriptionMeta {
    pub fn from_url(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            enabled: true,
            auto_update: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppStateSnapshot {
    pub mode: RoutingMode,
    pub engine: TunnelEngine,
    pub socks_port: u16,
    pub http_port: u16,
    pub control_port: u16,
    pub blackhole_ipv6: bool,
    pub block_quic: bool,
    pub kill_switch: bool,
    pub isolate_lan: bool,
    pub tun_enabled: bool,
    pub auto_shield_apps: bool,
    pub main_server_id: Option<String>,
    pub chain_exit_id: Option<String>,
    pub country_override: Option<String>,
    pub origin_country: Option<String>,
    pub servers: Vec<ProxyNode>,
    pub subscriptions: Vec<String>,
    pub subscription_meta: Vec<SubscriptionMeta>,
    pub apps: Vec<AppTarget>,
}

impl Default for AppStateSnapshot {
    fn default() -> Self {
        Self {
            mode: RoutingMode::SplitPerApp,
            engine: TunnelEngine::Xray,
            socks_port: 17890,
            http_port: 17891,
            control_port: 17899,
            blackhole_ipv6: true,
            block_quic: true,
            kill_switch: false,
            isolate_lan: true,
            tun_enabled: false,
            auto_shield_apps: true,
            main_server_id: None,
            chain_exit_id: None,
            country_override: None,
            origin_country: None,
            servers: Vec::new(),
            subscriptions: Vec::new(),
            subscription_meta: Vec::new(),
            apps: Vec::new(),
        }
    }
}

impl AppStateSnapshot {
    pub fn resolve_main(&self) -> Option<&ProxyNode> {
        self.main_server_id
            .as_deref()
            .and_then(|id| self.servers.iter().find(|n| n.id == id))
            .or_else(|| self.servers.first())
    }

    pub fn validate_routing(&self) -> Result<(), String> {
        if self.tun_enabled && self.engine != TunnelEngine::SingBox {
            return Err("Kernel TUN requires sing-box".into());
        }
        if self.socks_port == 0 || self.http_port == 0 || self.socks_port == self.http_port
            || [self.socks_port, self.http_port].contains(&self.control_port)
        {
            return Err("Choose distinct, nonzero control, HTTP and SOCKS ports".into());
        }
        let validate = |node: &ProxyNode| {
            if self.engine == TunnelEngine::SingBox
                && matches!(node.param("type"), Some("xhttp" | "splithttp")) {
                return Err("XHTTP requires Xray in proxy mode. Choose another server for Kernel TUN.".to_string());
            }
            Ok(())
        };
        if let Some(main) = self.resolve_main() {
            validate(main)?;
        }
        if let Some(exit) = &self.chain_exit_id {
            validate(self.servers.iter().find(|n| &n.id == exit).ok_or("Missing chain exit")?)?;
        }
        if self.mode == RoutingMode::SplitPerApp {
            for id in self.apps.iter().filter_map(|app| app.server_id.as_ref()) {
                validate(self.servers.iter().find(|n| &n.id == id).ok_or("Missing server for selected app")?)?;
            }
        }
        Ok(())
    }

    pub fn shield_policy(&self) -> ShieldPolicy {
        let main_id = self.resolve_main().map(|n| n.id.as_str());
        let chain_exit = self
            .chain_exit_id
            .as_deref()
            .filter(|id| Some(*id) != main_id)
            .and_then(|id| self.servers.iter().find(|n| n.id == id))
            .cloned();
        ShieldPolicy {
            mode: self.mode,
            engine: self.engine,
            socks_port: self.socks_port,
            http_port: self.http_port,
            blackhole_ipv6: self.blackhole_ipv6,
            block_quic: self.block_quic,
            kill_switch: self.kill_switch,
            isolate_lan: self.isolate_lan,
            tun_enabled: self.tun_enabled && self.engine == TunnelEngine::SingBox
                && (self.mode == RoutingMode::GlobalStrict || !self.apps.is_empty()),
            chain_exit,
            ..ShieldPolicy::default()
        }
    }
}

pub struct AppConfigStore {
    path: PathBuf,
}

impl AppConfigStore {
    pub fn new(state_dir: &Path) -> Self {
        Self {
            path: state_dir.join("perroute-state.json"),
        }
    }

    pub fn load(&self) -> Result<AppStateSnapshot, String> {
        if !self.path.is_file() {
            return Ok(AppStateSnapshot::default());
        }
        let text = fs::read_to_string(&self.path)
            .map_err(|e| format!("Failed to read {}: {e}", self.path.display()))?;
        let root = parse_json(&text)?;
        let mut s = AppStateSnapshot::default();

        if let Some(m) = root.get("mode").and_then(|v| v.as_str()) {
            s.mode = if m == "global" { RoutingMode::GlobalStrict } else { RoutingMode::SplitPerApp };
        }
        if let Some(e) = root.get("engine").and_then(|v| v.as_str()) {
            s.engine = if e == "sing-box" { TunnelEngine::SingBox } else { TunnelEngine::Xray };
        }
        if let Some(p) = root.get("socksPort").and_then(|v| v.as_i64()).and_then(|n| u16::try_from(n).ok()) {
            s.socks_port = p;
        }
        if let Some(p) = root.get("httpPort").and_then(|v| v.as_i64()).and_then(|n| u16::try_from(n).ok()) {
            s.http_port = p;
        }
        if let Some(p) = root.get("controlPort").and_then(|v| v.as_i64()).and_then(|n| u16::try_from(n).ok()) {
            s.control_port = p;
        }
        s.blackhole_ipv6 = bool_or(root.get("blackholeIpv6"), true);
        s.block_quic = bool_or(root.get("blockQuic"), true);
        s.kill_switch = bool_or(root.get("killSwitch"), false);
        s.isolate_lan = bool_or(root.get("isolateLan"), true);
        s.tun_enabled = bool_or(root.get("tunEnabled"), false);
        s.auto_shield_apps = bool_or(root.get("autoShieldApps"), true);
        s.main_server_id = root.get("mainServerId").and_then(|v| v.as_str()).filter(|x| !x.is_empty()).map(str::to_string);
        s.chain_exit_id = root.get("chainExitId").and_then(|v| v.as_str()).filter(|x| !x.is_empty()).map(str::to_string);
        s.country_override = root.get("countryOverride").and_then(|v| v.as_str()).filter(|x| !x.is_empty()).map(|c| c.trim().to_ascii_uppercase());
        s.origin_country = root.get("originCountry").and_then(|v| v.as_str()).filter(|x| !x.is_empty()).map(|c| c.trim().to_ascii_uppercase());

        if let Some(JsonValue::Array(items)) = root.get("subscriptions") {
            s.subscriptions = items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        }
        if let Some(JsonValue::Array(items)) = root.get("subscriptionMeta") {
            for item in items {
                if let Some(meta) = decode_sub_meta(item) {
                    s.subscription_meta.push(meta);
                }
            }
        }
        if let Some(JsonValue::Array(items)) = root.get("servers") {
            for item in items {
                if let Some(node) = decode_node(item) {
                    s.servers.push(node);
                }
            }
        }
        if let Some(JsonValue::Array(items)) = root.get("apps") {
            for item in items {
                if let (Some(name), Some(id)) = (
                    item.get("displayName").and_then(|v| v.as_str()),
                    item.get("identifier").and_then(|v| v.as_str()),
                ) {
                    s.apps.push(AppTarget {
                        display_name: name.to_string(),
                        identifier: id.to_string(),
                        server_id: item.get("serverId").and_then(|v| v.as_str()).map(str::to_string),
                    });
                }
            }
        }
        Ok(s)
    }

    pub fn save(&self, state: &AppStateSnapshot) -> Result<(), String> {
        let json = JsonValue::obj(vec![
            ("version", JsonValue::Number(1)),
            (
                "mode",
                JsonValue::Str(match state.mode {
                    RoutingMode::SplitPerApp => "split".into(),
                    RoutingMode::GlobalStrict => "global".into(),
                }),
            ),
            (
                "engine",
                JsonValue::Str(match state.engine {
                    TunnelEngine::Xray => "xray".into(),
                    TunnelEngine::SingBox => "sing-box".into(),
                }),
            ),
            ("socksPort", JsonValue::Number(state.socks_port as i64)),
            ("httpPort", JsonValue::Number(state.http_port as i64)),
            ("controlPort", JsonValue::Number(state.control_port as i64)),
            ("blackholeIpv6", JsonValue::Bool(state.blackhole_ipv6)),
            ("blockQuic", JsonValue::Bool(state.block_quic)),
            ("killSwitch", JsonValue::Bool(state.kill_switch)),
            ("isolateLan", JsonValue::Bool(state.isolate_lan)),
            ("tunEnabled", JsonValue::Bool(state.tun_enabled)),
            ("autoShieldApps", JsonValue::Bool(state.auto_shield_apps)),
            (
                "mainServerId",
                state
                    .main_server_id
                    .as_ref()
                    .map(|s| JsonValue::Str(s.clone()))
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "chainExitId",
                state
                    .chain_exit_id
                    .as_ref()
                    .map(|s| JsonValue::Str(s.clone()))
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "countryOverride",
                state
                    .country_override
                    .as_ref()
                    .map(|s| JsonValue::Str(s.clone()))
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "originCountry",
                state
                    .origin_country
                    .as_ref()
                    .map(|s| JsonValue::Str(s.clone()))
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "subscriptions",
                JsonValue::Array(state.subscriptions.iter().cloned().map(JsonValue::Str).collect()),
            ),
            (
                "subscriptionMeta",
                JsonValue::Array(state.subscription_meta.iter().map(encode_sub_meta).collect()),
            ),
            (
                "servers",
                JsonValue::Array(state.servers.iter().map(encode_node).collect()),
            ),
            (
                "apps",
                JsonValue::Array(state.apps.iter().map(encode_app).collect()),
            ),
        ]);
        write_atomic(&self.path, &json.to_pretty_string())
    }
}

fn bool_or(v: Option<&JsonValue>, default: bool) -> bool {
    match v {
        Some(JsonValue::Bool(b)) => *b,
        _ => default,
    }
}

fn encode_node(node: &ProxyNode) -> JsonValue {
    let mut param_pairs = Vec::new();
    for (k, v) in &node.params {
        param_pairs.push((k.as_str(), JsonValue::Str(v.clone())));
    }
    JsonValue::obj(vec![
        ("id", JsonValue::Str(node.id.clone())),
        ("name", JsonValue::Str(node.name.clone())),
        (
            "protocol",
            JsonValue::Str(match node.protocol {
                Protocol::Vless => "vless".into(),
                Protocol::Vmess => "vmess".into(),
                Protocol::Trojan => "trojan".into(),
                Protocol::Shadowsocks => "shadowsocks".into(),
                Protocol::Socks5 => "socks5".into(),
            }),
        ),
        ("server", JsonValue::Str(node.server.clone())),
        ("port", JsonValue::Number(node.port as i64)),
        ("secret", JsonValue::Str(node.secret.clone())),
        ("params", JsonValue::obj(param_pairs)),
    ])
}

fn decode_node(v: &JsonValue) -> Option<ProxyNode> {
    let protocol = match v.get("protocol")?.as_str()? {
        "vless" => Protocol::Vless,
        "vmess" => Protocol::Vmess,
        "trojan" => Protocol::Trojan,
        "shadowsocks" => Protocol::Shadowsocks,
        "socks5" => Protocol::Socks5,
        _ => return None,
    };
    let port = u16::try_from(v.get("port")?.as_i64()?).ok()?;
    let mut params = BTreeMap::new();
    if let Some(JsonValue::Object(map)) = v.get("params") {
        for (k, val) in map {
            if let Some(s) = val.as_str() {
                params.insert(k.clone(), s.to_string());
            }
        }
    }
    Some(ProxyNode {
        id: v.get("id")?.as_str()?.to_string(),
        name: v.get("name")?.as_str()?.to_string(),
        protocol,
        server: v.get("server")?.as_str()?.to_string(),
        port,
        secret: v.get("secret")?.as_str()?.to_string(),
        params,
    })
}

fn encode_app(app: &AppTarget) -> JsonValue {
    JsonValue::obj(vec![
        ("displayName", JsonValue::Str(app.display_name.clone())),
        ("identifier", JsonValue::Str(app.identifier.clone())),
        (
            "serverId",
            app.server_id
                .as_ref()
                .map(|s| JsonValue::Str(s.clone()))
                .unwrap_or(JsonValue::Null),
        ),
    ])
}

pub fn encode_sub_meta(m: &SubscriptionMeta) -> JsonValue {
    let opt_str = |s: &Option<String>| s.as_ref().map(|v| JsonValue::Str(v.clone())).unwrap_or(JsonValue::Null);
    let opt_u64 = |n: Option<u64>| n.map(|v| JsonValue::Number(v as i64)).unwrap_or(JsonValue::Null);
    let opt_u32 = |n: Option<u32>| n.map(|v| JsonValue::Number(v as i64)).unwrap_or(JsonValue::Null);
    JsonValue::obj(vec![
        ("url", JsonValue::Str(m.url.clone())),
        ("name", opt_str(&m.name)),
        ("enabled", JsonValue::Bool(m.enabled)),
        ("autoUpdate", JsonValue::Bool(m.auto_update)),
        ("uploadBytes", opt_u64(m.upload_bytes)),
        ("downloadBytes", opt_u64(m.download_bytes)),
        ("totalBytes", opt_u64(m.total_bytes)),
        ("expireAt", opt_u64(m.expire_at)),
        ("updateIntervalHours", opt_u32(m.update_interval_hours)),
        ("supportUrl", opt_str(&m.support_url)),
        ("webPageUrl", opt_str(&m.web_page_url)),
        ("nodeCount", JsonValue::Number(m.node_count as i64)),
        ("updatedAt", opt_u64(m.updated_at)),
        ("lastError", opt_str(&m.last_error)),
    ])
}

fn decode_sub_meta(v: &JsonValue) -> Option<SubscriptionMeta> {
    let url = v.get("url")?.as_str()?.to_string();
    let get_u64 = |k: &str| v.get(k).and_then(|x| x.as_i64()).and_then(|n| u64::try_from(n).ok());
    let get_u32 = |k: &str| v.get(k).and_then(|x| x.as_i64()).and_then(|n| u32::try_from(n).ok());
    let get_str = |k: &str| v.get(k).and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
    Some(SubscriptionMeta {
        url,
        name: get_str("name"),
        enabled: bool_or(v.get("enabled"), true),
        auto_update: bool_or(v.get("autoUpdate"), true),
        upload_bytes: get_u64("uploadBytes"),
        download_bytes: get_u64("downloadBytes"),
        total_bytes: get_u64("totalBytes"),
        expire_at: get_u64("expireAt"),
        update_interval_hours: get_u32("updateIntervalHours"),
        support_url: get_str("supportUrl"),
        web_page_url: get_str("webPageUrl"),
        node_count: v.get("nodeCount").and_then(|x| x.as_i64()).and_then(|n| usize::try_from(n).ok()).unwrap_or(0),
        updated_at: get_u64("updatedAt"),
        last_error: get_str("lastError"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use perroute_core::parser::parse_share_links;

    #[test]
    fn shield_policy_ignores_self_chain_exit() {
        let mut nodes = parse_share_links(
            "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#NodeA\n\
             socks5://u:p@2.2.2.2:1080#NodeB",
        );
        let id_a = nodes[0].id.clone();
        let id_b = nodes[1].id.clone();

        let mut snap = AppStateSnapshot::default();
        snap.servers = nodes.drain(..).collect();
        snap.main_server_id = Some(id_a.clone());
        snap.chain_exit_id = Some(id_a.clone());
        assert!(snap.shield_policy().chain_exit.is_none());

        snap.chain_exit_id = Some(id_b.clone());
        let resolved = snap.shield_policy().chain_exit.expect("distinct chain exit");
        assert_eq!(resolved.id, id_b);
    }
}
