use std::fs;
use std::io::Read;
use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use perroute_core::config::generate_xray_ping_batch_config;
use perroute_core::geo::{parse_cloudflare_trace, resolve_geo, safe_timezone, GeoProfile};
use perroute_core::json_mini::parse_json;
use perroute_core::leak_gate::{evaluate_leak_gate, LeakFinding, LeakGateReport, LeakProbeInput, LeakSeverity};
use perroute_core::model::{Protocol, ProxyNode, TunnelEngine};
use perroute_core::shield::requires_clean_relaunch;

use crate::engine::{hide_console_window, resolve_core_binary, TunnelRunner};

#[derive(Debug, Clone)]
pub struct IpGeoMetadata {
    pub ip: Option<String>,
    pub country: Option<String>,
    pub timezone: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

pub trait ProbeTransport: Sync {
    fn fetch_trace(&self, socks_port: Option<u16>) -> Option<String>;
    fn fetch_exit_ip_geo(&self, _socks_port: u16) -> Option<IpGeoMetadata> {
        None
    }
    fn ipv6_reachable_direct(&self) -> bool;
    fn running_sensitive_apps(&self) -> Vec<String>;
    fn running_sensitive_apps_older_than(&self, _min_age_secs: Option<u64>) -> Vec<String> {
        self.running_sensitive_apps()
    }
}

pub struct CurlProbeTransport;

impl CurlProbeTransport {
    pub fn fetch_trace_fast(socks_port: u16, timeout_secs: u64) -> Option<String> {
        let secs = timeout_secs.max(1).to_string();
        for url in [
            "https://1.1.1.1/cdn-cgi/trace",
            "https://www.cloudflare.com/cdn-cgi/trace",
        ] {
            let mut cmd = Command::new("curl");
            cmd.arg("-q");
            cmd.args([
                "-fsSL",
                "--connect-timeout",
                &secs,
                "--max-time",
                &secs,
                "--noproxy", "",
                "--proxy",
                &format!("socks5h://127.0.0.1:{socks_port}"),
                url,
            ]);
            hide_console_window(&mut cmd);
            if let Ok(output) = cmd.output() {
                if output.status.success() {
                    let text = String::from_utf8_lossy(&output.stdout).into_owned();
                    if parse_cloudflare_trace(&text).is_some() {
                        return Some(text);
                    }
                }
            }
        }
        None
    }
}

impl ProbeTransport for CurlProbeTransport {
    fn fetch_trace(&self, socks_port: Option<u16>) -> Option<String> {
        let urls = if socks_port.is_some() {
            [
                "https://1.1.1.1/cdn-cgi/trace",
                "https://www.cloudflare.com/cdn-cgi/trace",
            ]
        } else {
            [
                "https://www.cloudflare.com/cdn-cgi/trace",
                "https://1.1.1.1/cdn-cgi/trace",
            ]
        };
        let (conn_to, max_to) = if socks_port.is_some() { ("3", "5") } else { ("2", "3") };
        for url in urls {
            let mut cmd = Command::new("curl");
            cmd.arg("-q");
            cmd.args(["-fsSL", "--connect-timeout", conn_to, "--max-time", max_to]);
            if let Some(port) = socks_port {
                cmd.args(["--noproxy", "", "--proxy", &format!("socks5h://127.0.0.1:{port}")]);
            } else {
                cmd.args(["--noproxy", "*"]);
            }
            cmd.arg(url);
            hide_console_window(&mut cmd);
            let Ok(output) = cmd.output() else {
                continue;
            };
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).into_owned();
                if parse_cloudflare_trace(&text).is_some() {
                    return Some(text);
                }
            }
        }
        None
    }

    fn fetch_exit_ip_geo(&self, socks_port: u16) -> Option<IpGeoMetadata> {
        // Prefer ipinfo.io (consistently fast over VPN exits & includes exact IANA timezone), fall back to ipwho.is.
        for url in ["https://ipinfo.io/json", "https://ipwho.is/"] {
            let mut cmd = Command::new("curl");
            cmd.arg("-q");
            cmd.args([
                "-fsSL",
                "--connect-timeout",
                "3",
                "--max-time",
                "4",
                "--noproxy", "",
                "--proxy",
                &format!("socks5h://127.0.0.1:{socks_port}"),
                url,
            ]);
            hide_console_window(&mut cmd);
            let Ok(output) = cmd.output() else {
                continue;
            };
            if !output.status.success() {
                continue;
            }
            let body = String::from_utf8_lossy(&output.stdout);
            let Ok(json) = parse_json(&body) else {
                continue;
            };
            let tz_opt = json
                .get("timezone")
                .and_then(|tz| tz.as_str().or_else(|| tz.get("id").and_then(|v| v.as_str())))
                .map(str::trim);
            let Some(tz_raw) = tz_opt else {
                continue;
            };
            if !tz_raw.contains('/') || safe_timezone(tz_raw) != tz_raw {
                continue;
            }
            let (mut latitude, mut longitude) = (
                json.get("latitude").and_then(|v| v.as_f64()),
                json.get("longitude").and_then(|v| v.as_f64()),
            );
            if latitude.is_none() || longitude.is_none() {
                if let Some((la, lo)) = json
                    .get("loc")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.split_once(','))
                    .and_then(|(la, lo)| {
                        Some((la.trim().parse::<f64>().ok()?, lo.trim().parse::<f64>().ok()?))
                    })
                {
                    latitude = Some(la);
                    longitude = Some(lo);
                }
            }
            let ip = json
                .get("ip")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| s.parse::<std::net::IpAddr>().is_ok());
            let country = json
                .get("country_code")
                .or_else(|| json.get("country"))
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_ascii_uppercase())
                .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()));
            return Some(IpGeoMetadata {
                ip,
                country,
                timezone: tz_raw.to_string(),
                latitude,
                longitude,
            });
        }
        None
    }

    fn ipv6_reachable_direct(&self) -> bool {
        let mut cmd = Command::new("curl");
        cmd.arg("-q");
        cmd.args(["-6", "-fsSL", "--max-time", "2", "--noproxy", "*", "https://api6.ipify.org"]);
        hide_console_window(&mut cmd);
        let output = cmd.output();
        matches!(output, Ok(o) if o.status.success())
    }

    fn running_sensitive_apps(&self) -> Vec<String> {
        self.running_sensitive_apps_older_than(None)
    }

    fn running_sensitive_apps_older_than(&self, min_age_secs: Option<u64>) -> Vec<String> {
        #[cfg(not(target_os = "windows"))]
        {
            let Ok(out) = Command::new("ps").args(["-axo", "etime=,comm="]).output() else {
                return Vec::new();
            };
            let text = String::from_utf8_lossy(&out.stdout);
            let mut found = Vec::new();
            for line in text.lines() {
                let trimmed = line.trim_start();
                let mut parts = trimmed.splitn(2, char::is_whitespace);
                let Some(etime_raw) = parts.next() else { continue };
                let Some(comm_raw) = parts.next() else { continue };
                if let Some(limit) = min_age_secs {
                    if let Some(age) = parse_ps_etime_secs(etime_raw) {
                        if age <= limit.saturating_add(2) {
                            continue;
                        }
                    }
                }
                let name = comm_raw.trim().rsplit('/').next().unwrap_or(comm_raw).trim();
                let lower = name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "agy" | "geminiapplauncher" | "codex (aperitif)" | "codex"
                ) {
                    continue;
                }
                if !name.is_empty() && requires_clean_relaunch(name) && !found.iter().any(|x: &String| x.eq_ignore_ascii_case(name)) {
                    found.push(name.to_string());
                }
            }
            found
        }
        #[cfg(target_os = "windows")]
        {
            let ps_script = if let Some(limit) = min_age_secs {
                let min_s = limit.saturating_add(2);
                format!(
                    "$cut=(Get-Date).AddSeconds(-{min_s}); Get-Process | Where-Object {{ $_.StartTime -and $_.StartTime -lt $cut }} | Select-Object -ExpandProperty ProcessName -Unique"
                )
            } else {
                "Get-Process | Select-Object -ExpandProperty ProcessName -Unique".to_string()
            };
            let mut ps_cmd = Command::new("powershell.exe");
            ps_cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps_script]);
            hide_console_window(&mut ps_cmd);
            if let Ok(out) = ps_cmd.output() {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout);
                    let mut found = Vec::new();
                    for line in text.lines() {
                        let name = line.trim();
                        if !name.is_empty()
                            && requires_clean_relaunch(name)
                            && !found.iter().any(|x: &String| x.eq_ignore_ascii_case(name))
                        {
                            found.push(name.to_string());
                        }
                    }
                    return found;
                }
            }
            let mut tl = Command::new("tasklist");
            tl.args(["/FO", "CSV", "/NH"]);
            hide_console_window(&mut tl);
            let Ok(out) = tl.output() else {
                return Vec::new();
            };
            let text = String::from_utf8_lossy(&out.stdout);
            let mut found = Vec::new();
            for line in text.lines() {
                let name = line.split(',').next().unwrap_or("").trim_matches('"').trim();
                if !name.is_empty() && requires_clean_relaunch(name) && !found.iter().any(|x: &String| x.eq_ignore_ascii_case(name)) {
                    found.push(name.to_string());
                }
            }
            found
        }
    }
}

/// Parses POSIX `ps` `etime` strings (`MM:SS`, `HH:MM:SS`, or `D-HH:MM:SS`) into seconds.
pub fn parse_ps_etime_secs(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (days, rest) = match s.split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, s),
    };
    let nums: Vec<u64> = rest.split(':').map(|p| p.parse::<u64>().ok()).collect::<Option<_>>()?;
    let hms = match nums.as_slice() {
        [m, sec] => m * 60 + sec,
        [h, m, sec] => h * 3600 + m * 60 + sec,
        _ => return None,
    };
    Some(days * 86_400 + hms)
}

pub struct LiveAuditResult {
    pub geo: GeoProfile,
    pub exit_ip: Option<String>,
    pub direct_ip: Option<String>,
    pub direct_country: Option<String>,
    pub report: LeakGateReport,
}

/// Executes end-to-end tunnel, direct IP, IPv6, DNS, and pre-opened app probes, then runs `LeakGate`.
pub fn run_live_audit(
    transport: &dyn ProbeTransport,
    socks_port: u16,
    active_timezone: &str,
) -> LiveAuditResult {
    run_live_audit_for_session(transport, socks_port, active_timezone, None, &[])
}

pub fn run_live_audit_for_session(
    transport: &dyn ProbeTransport,
    socks_port: u16,
    active_timezone: &str,
    min_pre_opened_age_secs: Option<u64>,
    relaunched_apps: &[String],
) -> LiveAuditResult {
    run_live_audit_with_override(
        transport,
        socks_port,
        active_timezone,
        min_pre_opened_age_secs,
        relaunched_apps,
        None,
    )
}

pub fn run_live_audit_with_override(
    transport: &dyn ProbeTransport,
    socks_port: u16,
    active_timezone: &str,
    min_pre_opened_age_secs: Option<u64>,
    relaunched_apps: &[String],
    country_override: Option<&str>,
) -> LiveAuditResult {
    run_live_audit_with_options(
        transport,
        socks_port,
        active_timezone,
        min_pre_opened_age_secs,
        relaunched_apps,
        country_override,
        false,
    )
}

pub fn run_live_audit_with_options(
    transport: &dyn ProbeTransport,
    socks_port: u16,
    active_timezone: &str,
    min_pre_opened_age_secs: Option<u64>,
    relaunched_apps: &[String],
    country_override: Option<&str>,
    skip_direct_probe: bool,
) -> LiveAuditResult {
    let (direct_trace, tunnel_trace, ip_geo_opt, ipv6_exposed, pre_opened) = std::thread::scope(|s| {
        let h_direct = s.spawn(|| {
            if skip_direct_probe {
                None
            } else {
                transport
                    .fetch_trace(None)
                    .and_then(|body| parse_cloudflare_trace(&body))
            }
        });
        let h_tunnel = s.spawn(|| {
            transport
                .fetch_trace(Some(socks_port))
                .and_then(|body| parse_cloudflare_trace(&body))
        });
        let h_geo = s.spawn(|| transport.fetch_exit_ip_geo(socks_port));
        let h_ipv6 = s.spawn(|| {
            if skip_direct_probe {
                false
            } else {
                transport.ipv6_reachable_direct()
            }
        });
        let h_apps = s.spawn(|| {
            transport
                .running_sensitive_apps_older_than(min_pre_opened_age_secs)
                .into_iter()
                .filter(|app| {
                    let lower = app.to_ascii_lowercase();
                    !relaunched_apps.iter().any(|r| {
                        let r_lower = r.to_ascii_lowercase();
                        r_lower == lower || r_lower.contains(&lower) || lower.contains(&r_lower)
                    })
                })
                .collect::<Vec<_>>()
        });
        (
            h_direct.join().ok().flatten(),
            h_tunnel.join().ok().flatten(),
            h_geo.join().ok().flatten(),
            h_ipv6.join().ok().unwrap_or(false),
            h_apps.join().ok().unwrap_or_default(),
        )
    });

    let (mut tunnel_ip, mut tunnel_country, tunnel_colo) = match tunnel_trace {
        Some(t) => (Some(t.ip), Some(t.country), Some(t.colo)),
        None => (None, None, None),
    };
    if tunnel_ip.is_none() {
        if let Some(ref ip_geo) = ip_geo_opt {
            if let Some(ref fallback_ip) = ip_geo.ip {
                tunnel_ip = Some(fallback_ip.clone());
                if tunnel_country.is_none() {
                    tunnel_country = ip_geo.country.clone();
                }
            }
        }
    }

    let fallback_cc = country_override
        .map(str::trim)
        .filter(|s| s.len() == 2)
        .or(tunnel_country.as_deref());
    let mut geo = resolve_geo(fallback_cc, tunnel_colo.as_deref());
    let mut effective_country = tunnel_country
        .clone()
        .or_else(|| fallback_cc.map(|c| c.to_ascii_uppercase()));
    let mut geo_mismatch_warning: Option<String> = None;

    if tunnel_ip.is_some() {
        if let Some(ip_geo) = ip_geo_opt {
            if let Some(ref ip_cc) = ip_geo.country {
                if tunnel_country.as_deref() != Some(ip_cc.as_str()) {
                    let cf_label = tunnel_country.as_deref().unwrap_or("unknown");
                    geo_mismatch_warning = Some(format!(
                        "Cloudflare reports {cf_label} while IP GeoIP resolves to {ip_cc} ({}); shield unified to {ip_cc}.",
                        ip_geo.timezone
                    ));
                    geo = resolve_geo(Some(ip_cc), None);
                    effective_country = Some(ip_cc.clone());
                }
            }
            geo.timezone = ip_geo.timezone;
            if let (Some(lat), Some(lon)) = (ip_geo.latitude, ip_geo.longitude) {
                geo.latitude = lat;
                geo.longitude = lon;
            }
        }
    }
    let (direct_ip, direct_country) = match direct_trace {
        Some(t) if tunnel_ip.as_deref() != Some(t.ip.as_str()) => (Some(t.ip), Some(t.country)),
        Some(t) => (Some(t.ip), None),
        None => (None, None),
    };

    let mut report = evaluate_leak_gate(
        &LeakProbeInput {
            direct_ip: direct_ip.clone(),
            tunnel_ip: tunnel_ip.clone(),
            tunnel_country: effective_country.clone(),
            // The exit country is not a measurement of the DNS resolver.
            dns_resolver_country: None,
            ipv6_exposed,
            webrtc_leaks_local_or_isp: false,
            active_timezone: if active_timezone.is_empty() {
                geo.timezone.clone()
            } else {
                active_timezone.to_string()
            },
            pre_opened_unshielded_apps: pre_opened,
        },
        &geo,
    );
    report.findings.push(LeakFinding {
        code: "UNVERIFIED_NETWORK_CHECKS",
        severity: LeakSeverity::Warning,
        message: if skip_direct_probe {
            "Only the proxy exit was checked. Direct IP, IPv6, DNS resolver and browser WebRTC remain unverified.".into()
        } else {
            "DNS resolver and browser WebRTC require separate verification.".into()
        },
    });
    if let Some(msg) = geo_mismatch_warning {
        report.findings.push(LeakFinding {
            code: "GEO_DB_MISMATCH",
            severity: LeakSeverity::Warning,
            message: msg,
        });
    }

    LiveAuditResult {
        geo,
        exit_ip: tunnel_ip,
        direct_ip,
        direct_country,
        report,
    }
}

/// Measures TCP connect latency (in ms) to a proxy server host:port.
pub fn measure_tcp_latency_ms(host: &str, port: u16, timeout_ms: u64) -> Option<u32> {
    let addrs: Vec<_> = (host, port).to_socket_addrs().ok()?.take(4).collect();
    if addrs.is_empty() {
        return None;
    }
    let timeout = Duration::from_millis(timeout_ms.clamp(200, 10_000));
    let mut best: Option<u32> = None;
    for addr in addrs {
        let start = Instant::now();
        if TcpStream::connect_timeout(&addr, timeout).is_ok() {
            let ms = start.elapsed().as_millis().max(1) as u32;
            best = Some(best.map_or(ms, |prev| prev.min(ms)));
            break;
        }
    }
    best
}

/// Measures TCP connect latency concurrently across a batch of `(id, host, port)` server entries.
pub fn ping_server_endpoints(targets: Vec<(String, String, u16)>, timeout_ms: u64) -> Vec<(String, Option<u32>)> {
    if targets.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::with_capacity(targets.len());
    for chunk in targets.chunks(16) {
        let chunk_res: Vec<(String, Option<u32>)> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(id, host, port)| {
                    let id = id.clone();
                    let host = host.clone();
                    let port = *port;
                    s.spawn(move || {
                        let ms = measure_tcp_latency_ms(&host, port, timeout_ms);
                        (id, ms)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        results.extend(chunk_res);
    }
    results
}

/// Resolves A/AAAA records of `host` through the currently active SOCKS5h tunnel via Cloudflare DoH JSON,
/// preventing any direct ISP DNS leak even while PF Firewall Lock is active.
pub fn resolve_host_via_doh_socks(host: &str, socks_port: u16) -> Vec<String> {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.parse::<std::net::IpAddr>().is_ok() {
        return Vec::new();
    }
    let proxy = format!("socks5h://127.0.0.1:{socks_port}");
    let mut ips = Vec::new();
    for rr_type in ["A", "AAAA"] {
        let url = format!("https://cloudflare-dns.com/dns-query?name={trimmed}&type={rr_type}");
        let mut cmd = Command::new("curl");
        cmd.arg("-q");
        cmd.env_remove("HTTP_PROXY")
            .env_remove("HTTPS_PROXY")
            .env_remove("ALL_PROXY")
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("all_proxy")
            .args([
                "-fsSL",
                "-H",
                "accept: application/dns-json",
                "--noproxy",
                "127.0.0.1",
                "--proxy",
                &proxy,
                "--connect-timeout",
                "3",
                "--max-time",
                "4",
                &url,
            ]);
        hide_console_window(&mut cmd);
        let Ok(out) = cmd.output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let body = String::from_utf8_lossy(&out.stdout);
        let Ok(json) = parse_json(&body) else {
            continue;
        };
        if let Some(perroute_core::json_mini::JsonValue::Array(answers)) = json.get("Answer") {
            for ans in answers {
                if let Some(data) = ans.get("data").and_then(|v| v.as_str()) {
                    let clean = data.trim();
                    if let Ok(addr) = clean.parse::<std::net::IpAddr>() {
                        if !addr.is_loopback() {
                            let s = addr.to_string();
                            if !ips.contains(&s) {
                                ips.push(s);
                            }
                        }
                    }
                }
            }
        }
    }
    ips
}

fn probe_socks_204_cancellable(
    socks_port: u16,
    url: &str,
    timeout_ms: u64,
    cancel: Option<&AtomicBool>,
) -> Option<u32> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return None;
    }
    let max_secs = ((timeout_ms.max(1200) + 999) / 1000).to_string();
    let conn_secs = max_secs.clone();
    let proxy = format!("socks5h://127.0.0.1:{socks_port}");
    let mut cmd = Command::new("curl");
    cmd.arg("-q");
    cmd.env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .args([
            "-sS",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code} %{time_total}",
            "--noproxy",
            "127.0.0.1",
            "--proxy",
            &proxy,
            "--connect-timeout",
            &conn_secs,
            "--max-time",
            &max_secs,
            url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_console_window(&mut cmd);
    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1200) + 1200);
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let mut buf = String::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_string(&mut buf);
                }
                let mut parts = buf.split_whitespace();
                let code = parts.next().and_then(|p| p.parse::<u16>().ok())?;
                if !matches!(code, 200 | 204 | 301 | 302) {
                    return None;
                }
                let secs = parts.next().and_then(|s| s.replace(',', ".").parse::<f64>().ok())?;
                return Some((secs * 1000.0).round().max(1.0) as u32);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(35));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn probe_socks_204_single(socks_port: u16, url: &str, timeout_ms: u64) -> Option<u32> {
    probe_socks_204_cancellable(socks_port, url, timeout_ms, None)
}

pub fn probe_socks_url_latency_ms(socks_port: u16, timeout_ms: u64) -> Option<u32> {
    probe_socks_204_single(socks_port, "http://cp.cloudflare.com/generate_204", timeout_ms)
}

pub fn probe_socks_fast_alive_cancellable(
    socks_port: u16,
    timeout_ms: u64,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> bool {
    if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
        return false;
    }
    if probe_socks_204_cancellable(
        socks_port,
        "http://cp.cloudflare.com/generate_204",
        timeout_ms,
        cancel,
    )
    .is_some()
    {
        return true;
    }
    if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
        return false;
    }
    probe_socks_204_cancellable(
        socks_port,
        "https://1.1.1.1/cdn-cgi/trace",
        timeout_ms,
        cancel,
    )
    .is_some()
}

/// Connectivity watchdog probe with multi-endpoint 204 fallback so single CDN hiccups
/// do not falsely report `NO_UPSTREAM_INTERNET`.
pub fn probe_socks_health_latency_ms(socks_port: u16, timeout_ms: u64) -> Option<u32> {
    probe_socks_204_single(socks_port, "http://cp.cloudflare.com/generate_204", timeout_ms)
        .or_else(|| probe_socks_204_single(socks_port, "https://www.gstatic.com/generate_204", timeout_ms))
}

/// Fast zero-packet OS routing check: asks the kernel whether a default IPv4/IPv6 internet
/// route exists right now (`ENETUNREACH` / `EHOSTUNREACH` fails in microseconds when offline).
pub fn has_default_internet_route() -> bool {
    if cfg!(test) {
        return true;
    }
    for (bind_addr, target) in [
        ("0.0.0.0:0", "1.1.1.1:80"),
        ("0.0.0.0:0", "8.8.8.8:53"),
        ("[::]:0", "[2606:4700:4700::1111]:80"),
    ] {
        if let Ok(sock) = UdpSocket::bind(bind_addr) {
            if sock.connect(target).is_ok() {
                return true;
            }
        }
    }
    false
}

/// Bounded DNS resolution so offline `mDNSResponder` / `getaddrinfo` never stalls for 30s.
pub fn resolve_host_endpoints_timeout(host: &str, port: u16, timeout_ms: u64) -> Vec<(String, u16)> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        return if ip.is_loopback() {
            Vec::new()
        } else {
            vec![(ip.to_string(), port)]
        };
    }
    if !has_default_internet_route() {
        return Vec::new();
    }
    let host_owned = trimmed.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Ok(addrs) = (host_owned.as_str(), port).to_socket_addrs() {
            for addr in addrs {
                let ip = addr.ip();
                if !ip.is_loopback() {
                    let s = ip.to_string();
                    if !out.iter().any(|(existing, _)| existing == &s) {
                        out.push((s, port));
                    }
                }
            }
        }
        let _ = tx.send(out);
    });
    rx.recv_timeout(Duration::from_millis(timeout_ms.clamp(300, 5000)))
        .unwrap_or_default()
}

/// Fast parallel reachability preflight before tearing down active sessions or waiting 75s on connect.
/// Returns `true` if any target proxy endpoint responds to TCP within `timeout_ms` (or if `pf_locked`
/// is false and general internet probes answer when `endpoints` is empty).
pub fn check_server_or_internet_reachable(
    endpoints: &[(String, u16)],
    pf_locked: bool,
    timeout_ms: u64,
) -> bool {
    if cfg!(test) {
        return true;
    }
    if !pf_locked && !has_default_internet_route() {
        return false;
    }
    let timeout = Duration::from_millis(timeout_ms.clamp(500, 4000));
    if !endpoints.is_empty() {
        let reachable = std::thread::scope(|s| {
            let handles: Vec<_> = endpoints
                .iter()
                .take(4)
                .map(|(ip, port)| {
                    let ip = ip.clone();
                    let port = *port;
                    s.spawn(move || {
                        let Ok(parsed) = ip.parse::<std::net::IpAddr>() else {
                            return false;
                        };
                        let addr = std::net::SocketAddr::new(parsed, port);
                        TcpStream::connect_timeout(&addr, timeout).is_ok()
                    })
                })
                .collect();
            handles.into_iter().any(|h| h.join().unwrap_or(false))
        });
        if reachable {
            return true;
        }
        return false;
    }
    if pf_locked {
        return false;
    }
    let probe_timeout = Duration::from_millis(timeout_ms.clamp(500, 2000));
    std::thread::scope(|s| {
        let handles: Vec<_> = ["1.1.1.1:443", "8.8.8.8:53", "9.9.9.9:443"]
            .iter()
            .map(|target| {
                s.spawn(move || {
                    let Ok(addr) = target.parse::<std::net::SocketAddr>() else {
                        return false;
                    };
                    TcpStream::connect_timeout(&addr, probe_timeout).is_ok()
                })
            })
            .collect();
        handles.into_iter().any(|h| h.join().unwrap_or(false))
    })
}

/// Quick direct country detection for Standby boot when online (prefers GeoIP over CF edge).
pub fn detect_direct_country_fast() -> Option<String> {
    if cfg!(test) || !has_default_internet_route() {
        return None;
    }
    let mut cmd = Command::new("curl");
    cmd.arg("-q");
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "2",
        "--max-time",
        "3",
        "--noproxy",
        "*",
        "https://ipinfo.io/json",
    ]);
    hide_console_window(&mut cmd);
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let body = String::from_utf8_lossy(&out.stdout);
            if let Ok(json) = parse_json(&body) {
                if let Some(cc) = json
                    .get("country")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_ascii_uppercase())
                    .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
                {
                    return Some(cc);
                }
            }
        }
    }
    CurlProbeTransport
        .fetch_trace(None)
        .and_then(|body| parse_cloudflare_trace(&body))
        .map(|t| t.country)
}

/// Measures real end-to-end URLTest latency (ms) through each proxy node using a temporary
/// multi-inbound Xray instance (`generate_204` over `socks5h`). Falls back to TCP connect RTT
/// only when no `xray` core binary is present.
pub fn ping_proxy_nodes_real_delay(
    nodes: &[ProxyNode],
    state_dir: &Path,
    explicit_core: Option<&Path>,
    timeout_ms: u64,
) -> Vec<(String, Option<u32>)> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    ping_proxy_nodes_real_delay_cancellable(nodes, state_dir, explicit_core, timeout_ms, &cancel)
}

pub fn ping_proxy_nodes_real_delay_cancellable(
    nodes: &[ProxyNode],
    state_dir: &Path,
    explicit_core: Option<&Path>,
    timeout_ms: u64,
    cancel: &std::sync::atomic::AtomicBool,
) -> Vec<(String, Option<u32>)> {
    if nodes.is_empty() || cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Vec::new();
    }
    if resolve_core_binary(TunnelEngine::Xray, explicit_core).is_err() {
        let tcp_targets: Vec<(String, String, u16)> = nodes
            .iter()
            .map(|n| (n.id.clone(), n.server.clone(), n.port))
            .collect();
        return ping_server_endpoints(tcp_targets, timeout_ms.min(2500));
    }

    let mut prepared_nodes: Vec<ProxyNode> = Vec::with_capacity(nodes.len());
    let mut listeners: Vec<TcpListener> = Vec::with_capacity(nodes.len());
    let mut ports: Vec<u16> = Vec::with_capacity(nodes.len());

    for raw in nodes {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Vec::new();
        }
        let Ok(l) = TcpListener::bind("127.0.0.1:0") else {
            continue;
        };
        let Ok(addr) = l.local_addr() else {
            continue;
        };
        ports.push(addr.port());
        listeners.push(l);

        prepared_nodes.push(raw.clone());
    }

    if prepared_nodes.is_empty() || cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Vec::new();
    }

    let pairs: Vec<(&ProxyNode, u16)> = prepared_nodes
        .iter()
        .zip(ports.iter().copied())
        .collect();
    let config_json = generate_xray_ping_batch_config(&pairs);
    let first_port = ports[0];
    drop(listeners);

    static PING_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = PING_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let ping_dir = state_dir.join(format!("ping-tmp-{}-{seq}", std::process::id()));
    let mut runner = match TunnelRunner::start(
        TunnelEngine::Xray,
        &ping_dir,
        &config_json,
        explicit_core,
        first_port,
    ) {
        Ok(r) => r,
        Err(_) => {
            let _ = fs::remove_dir_all(&ping_dir);
            return nodes.iter().map(|n| (n.id.clone(), None)).collect();
        }
    };

    let effective_timeout = timeout_ms.clamp(1200, 3500);
    let mut out = Vec::with_capacity(prepared_nodes.len());
    let indexed: Vec<(String, u16)> = prepared_nodes
        .iter()
        .zip(ports.iter().copied())
        .map(|(n, p)| (n.id.clone(), p))
        .collect();

    for chunk in indexed.chunks(24) {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let chunk_res: Vec<(String, Option<u32>)> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(id, port)| {
                    let id = id.clone();
                    let port = *port;
                    s.spawn(move || {
                        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            return None;
                        }
                        Some((
                            id,
                            probe_socks_204_cancellable(
                                port,
                                "http://cp.cloudflare.com/generate_204",
                                effective_timeout,
                                Some(cancel),
                            ),
                        ))
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
        });
        out.extend(chunk_res);
    }

    runner.stop();
    let _ = fs::remove_dir_all(&ping_dir);

    // Rescue pass for Shadowsocks / Outline multi-IP domain or dynamic ssconf:// nodes that timed out on IP #1.
    if !cancel.load(std::sync::atomic::Ordering::Relaxed) {
        let failed_ids: Vec<String> = out
            .iter()
            .filter_map(|(id, ms)| if ms.is_none() { Some(id.clone()) } else { None })
            .collect();
        let mut rescue_candidates: Vec<(String, ProxyNode)> = Vec::new();
        for fid in &failed_ids {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Some(orig) = nodes.iter().find(|n| &n.id == fid) else {
                continue;
            };
            if orig.protocol != Protocol::Shadowsocks {
                continue;
            }
            let mut alt_nodes: Vec<ProxyNode> = Vec::new();
            if orig.server.parse::<std::net::IpAddr>().is_err() {
                for (ip, _) in resolve_host_endpoints_timeout(&orig.server, orig.port, 1200)
                    .into_iter()
                    .skip(1)
                    .take(2)
                {
                    let mut n2 = orig.clone();
                    n2.server = ip;
                    alt_nodes.push(n2);
                }
            } else if let Some(ssconf_url) = orig.param("ssconf_url") {
                if let Ok(fresh) = crate::subscription::fetch_subscription_with_timeout(ssconf_url, None, 4) {
                    for mut fn_node in fresh.into_iter().take(2) {
                        if fn_node.server != orig.server {
                            fn_node.id = orig.id.clone();
                            alt_nodes.push(fn_node);
                        }
                    }
                }
            }
            for (alt_idx, alt) in alt_nodes.into_iter().enumerate() {
                let mut tagged = alt;
                tagged.id = format!("{fid}::alt{alt_idx}");
                rescue_candidates.push((fid.clone(), tagged));
            }
        }

        if !rescue_candidates.is_empty() && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let mut r_nodes = Vec::with_capacity(rescue_candidates.len());
            let mut r_listeners = Vec::with_capacity(rescue_candidates.len());
            let mut r_ports = Vec::with_capacity(rescue_candidates.len());
            for (_, raw) in &rescue_candidates {
                let Ok(l) = TcpListener::bind("127.0.0.1:0") else { continue };
                let Ok(addr) = l.local_addr() else { continue };
                r_ports.push(addr.port());
                r_listeners.push(l);
                r_nodes.push(raw.clone());
            }
            if !r_nodes.is_empty() {
                let r_pairs: Vec<(&ProxyNode, u16)> = r_nodes.iter().zip(r_ports.iter().copied()).collect();
                let r_cfg = generate_xray_ping_batch_config(&r_pairs);
                let r_first_port = r_ports[0];
                drop(r_listeners);
                let seq2 = PING_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let ping_dir2 = state_dir.join(format!("ping-tmp-{}-{seq2}", std::process::id()));
                if let Ok(mut runner2) = TunnelRunner::start(
                    TunnelEngine::Xray,
                    &ping_dir2,
                    &r_cfg,
                    explicit_core,
                    r_first_port,
                ) {
                    let r_res: Vec<(String, Option<u32>)> = std::thread::scope(|s| {
                        let hs: Vec<_> = rescue_candidates
                            .iter()
                            .zip(r_ports.iter().copied())
                            .map(|((orig_id, _), port)| {
                                let oid = orig_id.clone();
                                s.spawn(move || {
                                    (
                                        oid,
                                        probe_socks_204_cancellable(
                                            port,
                                            "http://cp.cloudflare.com/generate_204",
                                            2500,
                                            Some(cancel),
                                        ),
                                    )
                                })
                            })
                            .collect();
                        hs.into_iter().filter_map(|h| h.join().ok()).collect()
                    });
                    for (orig_id, alt_ms) in r_res {
                        if let Some(ms) = alt_ms {
                            if let Some((_, slot)) = out.iter_mut().find(|(id, _)| id == &orig_id) {
                                *slot = Some(slot.map_or(ms, |cur| cur.min(ms)));
                            }
                        }
                    }
                    runner2.stop();
                }
                let _ = fs::remove_dir_all(&ping_dir2);
            }
        }
    }

    out
}
