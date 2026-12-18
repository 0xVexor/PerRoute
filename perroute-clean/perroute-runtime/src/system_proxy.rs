use std::fs;
use std::path::PathBuf;

use perroute_core::json_mini::{parse_json, JsonValue};

use crate::engine::write_atomic;
use crate::os_shield::{OsKind, ShieldCommandExecutor};

const PROXY_BACKUP_FILE: &str = "system-proxy-backup.json";
const WIN_INET_KEY: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedMacService {
    pub service: String,
    pub http_enabled: bool,
    pub http_host: String,
    pub http_port: u16,
    pub https_enabled: bool,
    pub https_host: String,
    pub https_port: u16,
    pub socks_enabled: bool,
    pub socks_host: String,
    pub socks_port: u16,
}

/// Manages OS system-wide proxy state with atomic pre-mutation snapshots for crash-proof recovery.
pub struct AtomicSystemProxy {
    state_dir: PathBuf,
    os_kind: OsKind,
}

impl AtomicSystemProxy {
    pub fn new(state_dir: PathBuf, os_kind: OsKind) -> Self {
        Self { state_dir, os_kind }
    }

    pub fn backup_path(&self) -> PathBuf {
        self.state_dir.join(PROXY_BACKUP_FILE)
    }

    pub fn has_pending_restore(&self) -> bool {
        self.backup_path().is_file()
    }

    pub fn apply(
        &self,
        socks_port: u16,
        http_port: u16,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        self.apply_with_ipv6_block(socks_port, http_port, false, exec)
    }

    pub fn apply_with_ipv6_block(
        &self,
        socks_port: u16,
        http_port: u16,
        disable_ipv6: bool,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        if self.has_pending_restore() {
            self.restore(exec)?;
        }
        fs::create_dir_all(&self.state_dir).map_err(|e| format!("State dir error: {e}"))?;

        match self.os_kind {
            OsKind::MacOs => self.apply_mac(socks_port, http_port, disable_ipv6, exec),
            OsKind::Windows => self.apply_windows(socks_port, http_port, exec),
            OsKind::Linux => self.apply_linux(socks_port, http_port, exec),
        }
    }

    pub fn restore(&self, exec: &dyn ShieldCommandExecutor) -> Result<(), String> {
        let path = self.backup_path();
        if !path.is_file() {
            return Ok(());
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("Read proxy backup failed: {e}"))?;
        let root = parse_json(&text)?;

        match self.os_kind {
            OsKind::MacOs => restore_mac(&root, exec)?,
            OsKind::Windows => restore_windows(&root, exec)?,
            OsKind::Linux => restore_linux(&root, exec),
        }
        fs::remove_file(&path).map_err(|e| format!("Delete proxy backup failed: {e}"))?;
        Ok(())
    }

    fn apply_mac(
        &self,
        socks_port: u16,
        http_port: u16,
        disable_ipv6: bool,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        let services = detect_mac_active_services(exec)?;
        let mut service_entries = Vec::with_capacity(services.len());
        let mut first_bypass: Option<Vec<String>> = None;

        for service in &services {
            let saved = read_mac_service(service, exec)?;
            let prev_v6 = if disable_ipv6 {
                read_mac_ipv6_mode(service, exec)
            } else {
                None
            };
            let mut disabled_v6 = false;
            if disable_ipv6 {
                if let Ok((0, _)) = exec.exec("networksetup", &["-setv6off", service]) {
                    disabled_v6 = true;
                }
            }
            let prev_bypass = read_mac_bypass_domains(service, exec);
            if first_bypass.is_none() {
                first_bypass = prev_bypass.clone();
            }
            service_entries.push(JsonValue::obj(vec![
                ("service", JsonValue::Str(saved.service.clone())),
                ("httpEnabled", JsonValue::Bool(saved.http_enabled)),
                ("httpHost", JsonValue::Str(saved.http_host.clone())),
                ("httpPort", JsonValue::Number(saved.http_port as i64)),
                ("httpsEnabled", JsonValue::Bool(saved.https_enabled)),
                ("httpsHost", JsonValue::Str(saved.https_host.clone())),
                ("httpsPort", JsonValue::Number(saved.https_port as i64)),
                ("socksEnabled", JsonValue::Bool(saved.socks_enabled)),
                ("socksHost", JsonValue::Str(saved.socks_host.clone())),
                ("socksPort", JsonValue::Number(saved.socks_port as i64)),
                ("ipv6Disabled", JsonValue::Bool(disabled_v6)),
                (
                    "ipv6Mode",
                    prev_v6.map(JsonValue::Str).unwrap_or(JsonValue::Null),
                ),
                (
                    "bypassDomains",
                    prev_bypass
                        .as_ref()
                        .map(|list| JsonValue::Array(list.iter().cloned().map(JsonValue::Str).collect()))
                        .unwrap_or(JsonValue::Null),
                ),
            ]));
        }

        let primary = services.first().cloned().unwrap_or_default();
        let backup = JsonValue::obj(vec![
            ("os", JsonValue::Str("macos".into())),
            ("service", JsonValue::Str(primary)),
            ("services", JsonValue::Array(service_entries)),
            (
                "bypassDomains",
                first_bypass
                    .as_ref()
                    .map(|list| JsonValue::Array(list.iter().cloned().map(JsonValue::Str).collect()))
                    .unwrap_or(JsonValue::Null),
            ),
        ]);
        write_atomic(&self.backup_path(), &backup.to_pretty_string())?;

        let http_p = http_port.to_string();
        let socks_p = socks_port.to_string();
        for (idx, service) in services.iter().enumerate() {
            let _ = exec.exec(
                "networksetup",
                &["-setproxybypassdomains", service, "localhost", "127.0.0.1", "::1"],
            );
            for (cmd, port) in [
                ("-setwebproxy", http_p.as_str()),
                ("-setsecurewebproxy", http_p.as_str()),
                ("-setsocksfirewallproxy", socks_p.as_str()),
            ] {
                let res = exec.exec("networksetup", &[cmd, service, "127.0.0.1", port]);
                if idx == 0 {
                    let (code, out) = res?;
                    if code != 0 {
                        let _ = self.restore(exec);
                        return Err(format!("networksetup {cmd} failed: {}", out.trim()));
                    }
                }
            }
            for state_cmd in [
                "-setwebproxystate",
                "-setsecurewebproxystate",
                "-setsocksfirewallproxystate",
            ] {
                let _ = exec.exec("networksetup", &[state_cmd, service, "on"]);
            }
        }
        Ok(())
    }

    fn apply_windows(
        &self,
        socks_port: u16,
        http_port: u16,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        let prev_enable = reg_query(WIN_INET_KEY, "ProxyEnable", exec);
        let prev_server = reg_query(WIN_INET_KEY, "ProxyServer", exec);
        let prev_override = reg_query(WIN_INET_KEY, "ProxyOverride", exec);

        let backup = JsonValue::obj(vec![
            ("os", JsonValue::Str("windows".into())),
            (
                "ProxyEnable",
                prev_enable.map(JsonValue::Str).unwrap_or(JsonValue::Null),
            ),
            (
                "ProxyServer",
                prev_server.map(JsonValue::Str).unwrap_or(JsonValue::Null),
            ),
            (
                "ProxyOverride",
                prev_override.map(JsonValue::Str).unwrap_or(JsonValue::Null),
            ),
        ]);
        write_atomic(&self.backup_path(), &backup.to_pretty_string())?;

        let server = format!("http=127.0.0.1:{http_port};https=127.0.0.1:{http_port};socks=127.0.0.1:{socks_port}");
        let _ = exec.exec("reg.exe", &["add", WIN_INET_KEY, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "1", "/f"]);
        let _ = exec.exec("reg.exe", &["add", WIN_INET_KEY, "/v", "ProxyServer", "/t", "REG_SZ", "/d", &server, "/f"]);
        let _ = exec.exec("reg.exe", &["add", WIN_INET_KEY, "/v", "ProxyOverride", "/t", "REG_SZ", "/d", "<local>;localhost;127.*;[::1]", "/f"]);
        notify_wininet(exec);
        Ok(())
    }

    fn apply_linux(
        &self,
        socks_port: u16,
        http_port: u16,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        let prev_mode = exec
            .exec("gsettings", &["get", "org.gnome.system.proxy", "mode"])
            .ok()
            .filter(|(c, _)| *c == 0)
            .map(|(_, s)| s.trim().trim_matches('\'').to_string());
        let backup = JsonValue::obj(vec![
            ("os", JsonValue::Str("linux".into())),
            (
                "mode",
                prev_mode.map(JsonValue::Str).unwrap_or(JsonValue::Null),
            ),
        ]);
        write_atomic(&self.backup_path(), &backup.to_pretty_string())?;

        let http_p = http_port.to_string();
        let socks_p = socks_port.to_string();
        let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy.http", "host", "127.0.0.1"]);
        let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy.http", "port", &http_p]);
        let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy.https", "host", "127.0.0.1"]);
        let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy.https", "port", &http_p]);
        let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy.socks", "host", "127.0.0.1"]);
        let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy.socks", "port", &socks_p]);
        let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy", "mode", "manual"]);
        Ok(())
    }
}

fn detect_mac_active_services(exec: &dyn ShieldCommandExecutor) -> Result<Vec<String>, String> {
    let primary = detect_mac_active_service(exec)?;
    let mut services = vec![primary];
    if let Ok((0, list_out)) = exec.exec("networksetup", &["-listallnetworkservices"]) {
        for line in list_out.lines() {
            let clean = line.trim();
            if clean.is_empty() || clean.starts_with("An asterisk") || clean.starts_with('*') {
                continue;
            }
            if is_mac_hardware_service_name(clean) && !services.iter().any(|s| s == clean) {
                services.push(clean.to_string());
            }
        }
    }
    Ok(services)
}

fn is_mac_hardware_service_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !lower.contains("tailscale")
        && !lower.contains("wireguard")
        && !lower.contains("openvpn")
        && !lower.contains("vpn")
        && !lower.contains("happ")
        && !lower.contains("sing-box")
        && !lower.contains("clash")
        && !lower.contains("utun")
}

fn detect_mac_active_service(exec: &dyn ShieldCommandExecutor) -> Result<String, String> {
    let (_, route_out) = exec.exec("route", &["-n", "get", "default"])?;
    let iface = route_out
        .lines()
        .find_map(|l| l.trim().strip_prefix("interface:"))
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (code, order_out) = exec.exec("networksetup", &["-listnetworkserviceorder"])?;
    if code == 0 {
        if let Some(target_dev) = iface {
            let mut last_service: Option<String> = None;
            for line in order_out.lines() {
                let t = line.trim();
                if t.contains(&format!("Device: {target_dev}")) {
                    if let Some(svc) = last_service.take() {
                        return Ok(svc);
                    }
                } else if let Some(rest) = t.strip_prefix('(') {
                    if let Some((index_part, name)) = rest.split_once(')') {
                        let clean = name.trim();
                        if !clean.starts_with('*')
                            && !clean.is_empty()
                            && index_part.trim().chars().all(|c| c.is_ascii_digit() || c == '*')
                        {
                            last_service = Some(clean.to_string());
                        }
                    }
                }
            }
        }
    }

    let (_, list_out) = exec.exec("networksetup", &["-listallnetworkservices"])?;
    list_out
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("An asterisk") && !l.starts_with('*'))
        .map(str::to_string)
        .ok_or_else(|| "No active macOS network service found".to_string())
}

fn read_mac_service(service: &str, exec: &dyn ShieldCommandExecutor) -> Result<SavedMacService, String> {
    let (he, hh, hp) = parse_mac_proxy(exec, "-getwebproxy", service);
    let (se, sh, sp) = parse_mac_proxy(exec, "-getsecurewebproxy", service);
    let (ke, kh, kp) = parse_mac_proxy(exec, "-getsocksfirewallproxy", service);
    Ok(SavedMacService {
        service: service.to_string(),
        http_enabled: he,
        http_host: hh,
        http_port: hp,
        https_enabled: se,
        https_host: sh,
        https_port: sp,
        socks_enabled: ke,
        socks_host: kh,
        socks_port: kp,
    })
}

fn parse_mac_proxy(exec: &dyn ShieldCommandExecutor, subcmd: &str, service: &str) -> (bool, String, u16) {
    let Ok((0, text)) = exec.exec("networksetup", &[subcmd, service]) else {
        return (false, String::new(), 0);
    };
    let mut enabled = false;
    let mut host = String::new();
    let mut port = 0u16;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let val = v.trim();
            match k.trim() {
                "Enabled" => enabled = val.eq_ignore_ascii_case("Yes"),
                "Server" => host = val.to_string(),
                "Port" => port = val.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    (enabled, host, port)
}

fn restore_mac(root: &JsonValue, exec: &dyn ShieldCommandExecutor) -> Result<(), String> {
    let entries = match root.get("services") {
        Some(JsonValue::Array(entries)) => entries.as_slice(),
        _ => std::slice::from_ref(root),
    };
    // Attempt every service and proxy type. Retain the backup for retry on any failure.
    let mut failed = false;
    for entry in entries {
        let Some(service) = entry.get("service").and_then(|v| v.as_str()) else {
            failed = true;
            continue;
        };
        restore_mac_entry(entry, service, |args| {
            if !matches!(exec.exec("networksetup", args), Ok((0, _))) {
                failed = true;
            }
        });
    }
    if failed {
        return Err("Could not restore all macOS proxy settings. Backup kept for retry.".into());
    }
    Ok(())
}

fn restore_mac_entry(root: &JsonValue, service: &str, mut run: impl FnMut(&[&str])) {
    for (state_cmd, set_cmd, en_k, host_k, port_k) in [
        ("-setwebproxystate", "-setwebproxy", "httpEnabled", "httpHost", "httpPort"),
        ("-setsecurewebproxystate", "-setsecurewebproxy", "httpsEnabled", "httpsHost", "httpsPort"),
        ("-setsocksfirewallproxystate", "-setsocksfirewallproxy", "socksEnabled", "socksHost", "socksPort"),
    ] {
        let was_enabled = matches!(root.get(en_k), Some(JsonValue::Bool(true)));
        let host = root.get(host_k).and_then(|v| v.as_str()).unwrap_or("");
        let port = root.get(port_k).and_then(|v| v.as_i64()).unwrap_or(0);
        if was_enabled && !host.is_empty() && port > 0 {
            let port_s = port.to_string();
            run(&[set_cmd, service, host, &port_s]);
            run(&[state_cmd, service, "on"]);
        } else {
            run(&[state_cmd, service, "off"]);
        }
    }
    if matches!(root.get("ipv6Disabled"), Some(JsonValue::Bool(true))) {
        let prev = root.get("ipv6Mode").and_then(|v| v.as_str()).unwrap_or("Automatic");
        if prev.eq_ignore_ascii_case("LinkLocal") {
            run(&["-setv6linklocal", service]);
        } else if prev.eq_ignore_ascii_case("Off") {
            run(&["-setv6off", service]);
        } else {
            run(&["-setv6automatic", service]);
        }
    }
    if let Some(JsonValue::Array(items)) = root.get("bypassDomains") {
        let domains: Vec<String> = items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let mut args: Vec<&str> = vec!["-setproxybypassdomains", service];
        if domains.is_empty() {
            args.push("Empty");
        } else {
            for d in &domains {
                args.push(d.as_str());
            }
        }
        run(&args);
    }
}

fn read_mac_bypass_domains(service: &str, exec: &dyn ShieldCommandExecutor) -> Option<Vec<String>> {
    let Ok((0, text)) = exec.exec("networksetup", &["-getproxybypassdomains", service]) else {
        return None;
    };
    let mut domains = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("There aren't any") {
            continue;
        }
        domains.push(trimmed.to_string());
    }
    Some(domains)
}

fn read_mac_ipv6_mode(service: &str, exec: &dyn ShieldCommandExecutor) -> Option<String> {
    let Ok((0, text)) = exec.exec("networksetup", &["-getinfo", service]) else {
        return None;
    };
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("IPv6:") {
            let mode = rest.trim();
            if !mode.is_empty() {
                return Some(mode.to_string());
            }
        }
    }
    None
}

fn restore_windows(root: &JsonValue, exec: &dyn ShieldCommandExecutor) -> Result<(), String> {
    if let Some(enable) = root.get("ProxyEnable").and_then(|v| v.as_str()) {
        let d = if enable.ends_with('1') { "1" } else { "0" };
        let _ = exec.exec("reg.exe", &["add", WIN_INET_KEY, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", d, "/f"]);
    } else {
        let _ = exec.exec("reg.exe", &["add", WIN_INET_KEY, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "0", "/f"]);
    }
    for name in ["ProxyServer", "ProxyOverride"] {
        if let Some(val) = root.get(name).and_then(|v| v.as_str()) {
            let _ = exec.exec("reg.exe", &["add", WIN_INET_KEY, "/v", name, "/t", "REG_SZ", "/d", val, "/f"]);
        } else {
            let _ = exec.exec("reg.exe", &["delete", WIN_INET_KEY, "/v", name, "/f"]);
        }
    }
    notify_wininet(exec);
    Ok(())
}

fn restore_linux(root: &JsonValue, exec: &dyn ShieldCommandExecutor) {
    let mode = root.get("mode").and_then(|v| v.as_str()).unwrap_or("none");
    let _ = exec.exec("gsettings", &["set", "org.gnome.system.proxy", "mode", mode]);
}

fn reg_query(key: &str, value_name: &str, exec: &dyn ShieldCommandExecutor) -> Option<String> {
    let Ok((0, text)) = exec.exec("reg.exe", &["query", key, "/v", value_name]) else {
        return None;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(value_name) {
            if let Some((_, val)) = rest.trim_start().split_once(char::is_whitespace) {
                let clean = val.trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}

fn notify_wininet(exec: &dyn ShieldCommandExecutor) {
    let cmd = "$s='[DllImport(\"wininet.dll\")] public static extern bool InternetSetOption(IntPtr h,int o,IntPtr b,int l);';Add-Type -MemberDefinition $s -Name W -Namespace PR -ErrorAction SilentlyContinue;[PR.W]::InternetSetOption([IntPtr]::Zero,39,[IntPtr]::Zero,0)|Out-Null;[PR.W]::InternetSetOption([IntPtr]::Zero,37,[IntPtr]::Zero,0)|Out-Null";
    let _ = exec.exec("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", cmd]);
}
