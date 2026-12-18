use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use perroute_core::config::generate_config;
use perroute_core::geo::GeoProfile;
use perroute_core::leak_gate::{LeakFinding, LeakGateReport, LeakSeverity};
use perroute_core::model::{AppTarget, Protocol, ProxyNode, RoutingMode};

use crate::apps::{discover_installed_apps, AppCategory};
use crate::engine::{
    helper_arm_killswitch, helper_disarm_killswitch, is_killswitch_pf_active, is_tun_helper_ready,
    TunnelRunner,
};
use crate::launcher::{classify_app, resolve_executable, AppKind};
use crate::os_shield::{AtomicDesktopShield, OsKind, SystemExecutor};
use crate::probe::{
    probe_socks_fast_alive_cancellable, resolve_host_endpoints_timeout, run_live_audit_with_options,
    CurlProbeTransport,
};
use crate::store::AppStateSnapshot;
use crate::subscription::fetch_subscription_with_timeout;
use crate::system_proxy::AtomicSystemProxy;

/// Coordinates an atomic, zero-leak connection lifecycle (`Core` + `SystemProxy` + `DesktopShield` + `LeakGate`).
pub struct ShieldedSession {
    state_dir: PathBuf,
    home_dir: PathBuf,
    runner: TunnelRunner,
    pub shielded_since: std::time::Instant,
    pub relaunched_apps: Vec<String>,
    pub country_override: Option<String>,
    pub mode: RoutingMode,
    pub tun_enabled: bool,
    pub kill_switch: bool,
    blackhole_ipv6: bool,
    pub isolate_lan: bool,
    pub preserve_killswitch_on_drop: bool,
    pub upstream_reachable: bool,
    pub consecutive_health_failures: u8,
    pub upstream_endpoints: Vec<(String, u16)>,
    pub apps: Vec<AppTarget>,
    pub socks_port: u16,
    pub http_port: u16,
    pub geo: GeoProfile,
    pub exit_ip: Option<String>,
    pub direct_ip: Option<String>,
    pub direct_country: Option<String>,
    pub leak_report: LeakGateReport,
}

pub(crate) fn country_from_iana_timezone(tz: &str) -> Option<&'static str> {
    match tz.trim() {
        "Asia/Tehran" => Some("IR"),
        "Europe/Istanbul" | "Asia/Istanbul" => Some("TR"),
        "Asia/Dubai" => Some("AE"),
        "Asia/Baghdad" => Some("IQ"),
        "Asia/Kabul" => Some("AF"),
        "Asia/Baku" => Some("AZ"),
        "Asia/Yerevan" => Some("AM"),
        "Asia/Tbilisi" => Some("GE"),
        "Asia/Riyadh" => Some("SA"),
        "Asia/Qatar" => Some("QA"),
        "Asia/Kuwait" => Some("KW"),
        "Asia/Bahrain" => Some("BH"),
        "Asia/Muscat" => Some("OM"),
        "Asia/Karachi" => Some("PK"),
        "Asia/Kolkata" | "Asia/Calcutta" => Some("IN"),
        "Europe/London" => Some("GB"),
        "Europe/Berlin" => Some("DE"),
        "Europe/Amsterdam" => Some("NL"),
        "Europe/Paris" => Some("FR"),
        "Europe/Warsaw" => Some("PL"),
        "Europe/Rome" | "Europe/Vatican" => Some("IT"),
        "Europe/Madrid" => Some("ES"),
        "Europe/Vienna" => Some("AT"),
        "Europe/Zurich" => Some("CH"),
        "Europe/Stockholm" => Some("SE"),
        "Europe/Helsinki" => Some("FI"),
        "Europe/Tallinn" => Some("EE"),
        "Europe/Prague" => Some("CZ"),
        "Europe/Bucharest" => Some("RO"),
        "Europe/Sofia" => Some("BG"),
        "Europe/Athens" => Some("GR"),
        "Europe/Brussels" => Some("BE"),
        "Europe/Copenhagen" => Some("DK"),
        "Europe/Oslo" => Some("NO"),
        "Europe/Dublin" => Some("IE"),
        "Europe/Lisbon" => Some("PT"),
        "Europe/Kyiv" | "Europe/Kiev" => Some("UA"),
        "Europe/Moscow" => Some("RU"),
        "America/New_York" | "America/Los_Angeles" | "America/Chicago" | "America/Denver" => Some("US"),
        "America/Toronto" | "America/Vancouver" => Some("CA"),
        "America/Sao_Paulo" => Some("BR"),
        "Asia/Tokyo" => Some("JP"),
        "Asia/Seoul" => Some("KR"),
        "Asia/Singapore" => Some("SG"),
        "Asia/Shanghai" => Some("CN"),
        "Australia/Sydney" | "Australia/Melbourne" => Some("AU"),
        _ => None,
    }
}

pub(crate) fn infer_country_from_unspoofed_host_timezone(state_dir: &Path) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let target = std::fs::read_link("/etc/localtime").ok()?;
        let s = target.to_string_lossy();
        let tz = s.split("zoneinfo/").nth(1)?.trim();
        if let Ok(desired) = std::fs::read_to_string(state_dir.join("desired-timezone")) {
            if desired.trim() == tz {
                return None;
            }
        }
        return country_from_iana_timezone(tz).map(str::to_string);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state_dir;
        None
    }
}

impl ShieldedSession {
    pub fn recover_leftovers(state_dir: &Path, home_dir: &Path) -> Result<(), String> {
        if crate::browser_only() { return Ok(()); }
        let os = OsKind::current();
        let sys_proxy = AtomicSystemProxy::new(state_dir.to_path_buf(), os);
        let desk_shield = AtomicDesktopShield::new(state_dir.to_path_buf(), home_dir.to_path_buf(), os);
        let proxy_result = sys_proxy.restore(&SystemExecutor);
        let desktop_result = if desk_shield.has_pending_restore() {
            desk_shield.restore(&SystemExecutor)
        } else {
            Ok(())
        };
        proxy_result.and(desktop_result)
    }

    pub fn start(
        state: &AppStateSnapshot,
        state_dir: &Path,
        home_dir: &Path,
        explicit_core: Option<&Path>,
    ) -> Result<Self, String> {
        let empty_cache = std::collections::BTreeMap::new();
        Self::start_with_cached_ips(state, state_dir, home_dir, explicit_core, &empty_cache)
    }

    pub fn start_with_cached_ips(
        state: &AppStateSnapshot,
        state_dir: &Path,
        home_dir: &Path,
        explicit_core: Option<&Path>,
        cached_ips: &std::collections::BTreeMap<String, Vec<String>>,
    ) -> Result<Self, String> {
        Self::start_with_cached_ips_cancellable(
            state,
            state_dir,
            home_dir,
            explicit_core,
            cached_ips,
            None,
        )
    }

    pub fn start_with_cached_ips_cancellable(
        state: &AppStateSnapshot,
        state_dir: &Path,
        home_dir: &Path,
        explicit_core: Option<&Path>,
        cached_ips: &std::collections::BTreeMap<String, Vec<String>>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Self, String> {
        let is_cancelled = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
        if is_cancelled() {
            return Err("Connection superseded".to_string());
        }
        if crate::browser_only() && (state.tun_enabled || state.mode != RoutingMode::SplitPerApp || !state.apps.is_empty()) {
            return Err("Browser helper only supports loopback proxies".into());
        }
        state.validate_routing()?;
        let raw_node = state
            .resolve_main()
            .ok_or_else(|| "No server configured in state".to_string())?;
        Self::recover_leftovers(state_dir, home_dir)?;

        let pre_tun_origin = state
            .origin_country
            .clone()
            .or_else(|| infer_country_from_unspoofed_host_timezone(state_dir));

        let was_pf_locked = is_killswitch_pf_active();
        let pf_should_arm = state.mode == RoutingMode::GlobalStrict
            && state.kill_switch;
        let resolve_node_endpoints = |host: &str, port: u16| -> Vec<(String, u16)> {
            if let Ok(ip) = host.trim().parse::<std::net::IpAddr>() {
                return if ip.is_loopback() {
                    Vec::new()
                } else {
                    vec![(ip.to_string(), port)]
                };
            }
            if let Some(ips) = cached_ips.get(host.trim()).filter(|v| !v.is_empty()) {
                return ips.iter().map(|ip| (ip.clone(), port)).collect();
            }
            if was_pf_locked {
                // PF lock blocks direct UDP/53 DNS — never stall connect on blocking getaddrinfo.
                Vec::new()
            } else {
                resolve_host_endpoints_timeout(host, port, 1800)
            }
        };

        let mut pf_endpoints = Vec::new();
        if pf_should_arm && is_tun_helper_ready() {
            pf_endpoints = resolve_node_endpoints(&raw_node.server, raw_node.port);
            if pf_endpoints.is_empty() {
                return Err("Cannot arm Kill Switch without a resolved server endpoint".into());
            }
            helper_arm_killswitch(&pf_endpoints, !state.isolate_lan)?;
        } else {
            helper_disarm_killswitch()?;
        }

        let mut connected_host = raw_node.server.clone();
        let mut connected_port = raw_node.port;
        let mut runner = match Self::launch_candidate(
            state,
            state_dir,
            explicit_core,
            &raw_node,
            &raw_node.server,
            cached_ips,
            was_pf_locked,
            pf_should_arm,
        ) {
            Ok(runner) => runner,
            Err(err) => {
                if !was_pf_locked {
                    let _ = helper_disarm_killswitch();
                }
                return Err(err);
            }
        };

        // The helper can identify the newly created interface only after TUN starts.
        if state.tun_enabled && !pf_endpoints.is_empty() {
            if let Err(e) = helper_arm_killswitch(&pf_endpoints, !state.isolate_lan) {
                if was_pf_locked {
                    runner.stop_preserving_killswitch();
                } else {
                    runner.stop();
                    helper_disarm_killswitch()?;
                }
                return Err(e);
            }
        }

        if raw_node.protocol == Protocol::Shadowsocks
            && !was_pf_locked
            && !is_cancelled()
            && !probe_socks_fast_alive_cancellable(state.socks_port, 2200, cancel)
        {
            let mut alternatives = Vec::new();
            if !is_cancelled() && raw_node.server.parse::<std::net::IpAddr>().is_err() {
                for (ip, _) in resolve_node_endpoints(&raw_node.server, raw_node.port).into_iter().skip(1) {
                    let mut node = raw_node.clone();
                    node.server = ip;
                    alternatives.push(node);
                }
            }
            if !is_cancelled() && !pf_should_arm {
                if let Some(url) = raw_node.param("ssconf_url") {
                    if let Ok(fresh) = fetch_subscription_with_timeout(url, None, 4) {
                        alternatives.extend(fresh.into_iter().filter(|node| {
                            node.protocol == Protocol::Shadowsocks
                                && (node.server != raw_node.server || node.port != raw_node.port
                                    || node.secret != raw_node.secret || node.param("method") != raw_node.param("method"))
                        }));
                    }
                }
            }
            for node in alternatives.into_iter().take(4) {
                if is_cancelled() {
                    break;
                }
                runner.stop_preserving_killswitch();
                runner = match Self::launch_candidate(
                    state, state_dir, explicit_core, &node, &node.server,
                    cached_ips, was_pf_locked, pf_should_arm,
                ) {
                    Ok(next) => next,
                    Err(err) => {
                        helper_disarm_killswitch()?;
                        return Err(err);
                    }
                };
                if state.tun_enabled && !pf_endpoints.is_empty() {
                    helper_arm_killswitch(&pf_endpoints, !state.isolate_lan)?;
                }
                connected_host = node.server;
                connected_port = node.port;
                if probe_socks_fast_alive_cancellable(state.socks_port, 2200, cancel) {
                    break;
                }
            }
        }

        if is_cancelled() {
            runner.stop_preserving_killswitch();
            return Err("Connection superseded".to_string());
        }

        let os = OsKind::current();
        let skip_direct_probe =
            was_pf_locked || pf_should_arm || (state.mode == RoutingMode::GlobalStrict && state.tun_enabled);
        let mut audit = run_live_audit_with_options(
            &CurlProbeTransport,
            state.socks_port,
            "",
            None,
            &[],
            state.country_override.as_deref(),
            skip_direct_probe,
        );
        if audit.exit_ip.is_none() && runner.is_alive() && !is_cancelled() {
            std::thread::sleep(std::time::Duration::from_millis(450));
            audit = run_live_audit_with_options(
                &CurlProbeTransport,
                state.socks_port,
                "",
                None,
                &[],
                state.country_override.as_deref(),
                skip_direct_probe,
            );
        }
        // Never point macOS at a listener that only accepted the local TCP handshake.
        if is_cancelled() || audit.exit_ip.is_none() || !runner.is_alive() {
            if was_pf_locked {
                runner.stop_preserving_killswitch();
            } else {
                runner.stop();
                helper_disarm_killswitch()?;
            }
            return Err(if is_cancelled() {
                "Connection superseded".into()
            } else {
                "Could not verify a working tunnel exit. Try another server.".into()
            });
        }
        // Transparent TUN already owns routing. A second system proxy leaves
        // cached loopback endpoints in apps when switching to split or stopping.
        if state.mode == RoutingMode::GlobalStrict && !(os == OsKind::MacOs && state.tun_enabled) {
            let sys_proxy = AtomicSystemProxy::new(state_dir.to_path_buf(), os);
            if let Err(err) = sys_proxy.apply_with_ipv6_block(
                state.socks_port,
                state.http_port,
                state.blackhole_ipv6,
                &SystemExecutor,
            ) {
                runner.stop_preserving_killswitch();
                if !was_pf_locked {
                    let _ = helper_disarm_killswitch();
                }
                return Err(format!("System proxy failed: {err}"));
            }
        }

        if !crate::browser_only() {
            let desktop_shield = AtomicDesktopShield::new(state_dir.to_path_buf(), home_dir.to_path_buf(), os);
            if let Err(err) = desktop_shield.with_tun(state.tun_enabled).apply_with_apps(
                &audit.geo,
                state.mode,
                state.socks_port,
                state.http_port,
                &state.apps,
                &SystemExecutor,
            ) {
                if state.mode == RoutingMode::GlobalStrict {
                    let _ = AtomicSystemProxy::new(state_dir.to_path_buf(), os).restore(&SystemExecutor);
                }
                if was_pf_locked {
                    runner.stop_preserving_killswitch();
                } else {
                    runner.stop();
                }
                return Err(format!("Desktop shield failed: {err}"));
            }

        }
        let mut report = audit.report;
        if state.mode == RoutingMode::SplitPerApp && state.tun_enabled && state.blackhole_ipv6 {
            scope_split_ipv6_probe(&mut report, &state.apps);
        }
        append_split_mode_findings(
            &mut report,
            state.mode,
            state.tun_enabled,
            &state.apps,
            &[],
            home_dir,
        );
        append_macos_kernel_warning(&mut report, state.tun_enabled);
        let mut upstream_endpoints = resolve_node_endpoints(&connected_host, connected_port);
        if upstream_endpoints.is_empty() {
            upstream_endpoints = resolve_upstream_endpoints(&connected_host, connected_port);
        }

        if state.tun_enabled && state.mode == RoutingMode::GlobalStrict {
            let _ = std::fs::write(state_dir.join("desired-timezone"), audit.geo.timezone.as_bytes());
            crate::engine::helper_set_timezone(&audit.geo.timezone);
        }

        let direct_country = audit
            .direct_country
            .or_else(|| pre_tun_origin.filter(|c| c != &audit.geo.country));

        Ok(Self {
            state_dir: state_dir.to_path_buf(),
            home_dir: home_dir.to_path_buf(),
            runner,
            shielded_since: std::time::Instant::now(),
            relaunched_apps: Vec::new(),
            country_override: state.country_override.clone(),
            mode: state.mode,
            tun_enabled: state.shield_policy().tun_enabled,
            kill_switch: state.kill_switch,
            blackhole_ipv6: state.blackhole_ipv6,
            isolate_lan: state.isolate_lan,
            preserve_killswitch_on_drop: false,
            upstream_reachable: audit.exit_ip.is_some(),
            consecutive_health_failures: 0,
            upstream_endpoints,
            apps: state.apps.clone(),
            socks_port: state.socks_port,
            http_port: state.http_port,
            geo: audit.geo,
            exit_ip: audit.exit_ip,
            direct_ip: audit.direct_ip,
            direct_country,
            leak_report: report,
        })
    }

    pub fn re_audit(&mut self) {
        let prev_tz = self.geo.timezone.clone();
        let skip_direct_probe =
            is_killswitch_pf_active() || (self.mode == RoutingMode::GlobalStrict && self.tun_enabled);
        let mut audit = run_live_audit_with_options(
            &CurlProbeTransport,
            self.socks_port,
            &self.geo.timezone,
            Some(self.shielded_since.elapsed().as_secs()),
            &self.relaunched_apps,
            self.country_override.as_deref(),
            skip_direct_probe,
        );
        if !crate::browser_only() && prev_tz != audit.geo.timezone {
            let shield = AtomicDesktopShield::new(
                self.state_dir.clone(),
                self.home_dir.clone(),
                OsKind::current(),
            );
            let _ = shield.with_tun(self.tun_enabled).apply_with_apps(
                &audit.geo,
                self.mode,
                self.socks_port,
                self.http_port,
                &self.apps,
                &SystemExecutor,
            );
            if self.tun_enabled && self.mode == RoutingMode::GlobalStrict {
                let _ = std::fs::write(self.state_dir.join("desired-timezone"), audit.geo.timezone.as_bytes());
                crate::engine::helper_set_timezone(&audit.geo.timezone);
            }
            audit = run_live_audit_with_options(
                &CurlProbeTransport,
                self.socks_port,
                &audit.geo.timezone,
                Some(self.shielded_since.elapsed().as_secs()),
                &self.relaunched_apps,
                self.country_override.as_deref(),
                skip_direct_probe,
            );
        } else if self.tun_enabled && self.mode == RoutingMode::GlobalStrict {
            let _ = std::fs::write(self.state_dir.join("desired-timezone"), audit.geo.timezone.as_bytes());
            crate::engine::helper_set_timezone(&audit.geo.timezone);
        }
        self.geo = audit.geo;
        self.exit_ip = audit.exit_ip;
        self.direct_ip = audit.direct_ip;
        if let Some(dc) = audit.direct_country {
            self.direct_country = Some(dc);
        }
        let mut report = audit.report;
        if self.mode == RoutingMode::SplitPerApp && self.tun_enabled && self.blackhole_ipv6 {
            scope_split_ipv6_probe(&mut report, &self.apps);
        }
        append_split_mode_findings(
            &mut report,
            self.mode,
            self.tun_enabled,
            &self.apps,
            &self.relaunched_apps,
            &self.home_dir,
        );
        append_macos_kernel_warning(&mut report, self.tun_enabled);
        self.upstream_reachable = self.exit_ip.is_some();
        self.consecutive_health_failures = 0;
        self.leak_report = report;
    }

    /// Updates `PRE_OPENED_APPS_NEED_RELAUNCH` and Split findings locally after relaunching apps
    /// without re-running slow network probes.
    pub fn refresh_local_pre_opened(&mut self) {
        use crate::probe::ProbeTransport;
        let pre_opened: Vec<String> = CurlProbeTransport
            .running_sensitive_apps_older_than(Some(self.shielded_since.elapsed().as_secs()))
            .into_iter()
            .filter(|app| {
                let lower = app.to_ascii_lowercase();
                !self.relaunched_apps.iter().any(|r| {
                    let r_lower = r.to_ascii_lowercase();
                    r_lower == lower || r_lower.contains(&lower) || lower.contains(&r_lower)
                })
            })
            .collect();
        self.leak_report
            .findings
            .retain(|f| f.code != "PRE_OPENED_APPS_NEED_RELAUNCH" && f.code != "NATIVE_APP_NEEDS_TUN");
        if !pre_opened.is_empty() {
            self.leak_report.findings.push(LeakFinding {
                code: "PRE_OPENED_APPS_NEED_RELAUNCH",
                severity: LeakSeverity::Warning,
                message: format!(
                    "Already-open apps cached startup TZ/DNS and should be relaunched: {}",
                    pre_opened.join(", ")
                ),
            });
        }
        append_split_mode_findings(
            &mut self.leak_report,
            self.mode,
            self.tun_enabled,
            &self.apps,
            &self.relaunched_apps,
            &self.home_dir,
        );
        self.leak_report.protected = !self
            .leak_report
            .findings
            .iter()
            .any(|f| f.severity == LeakSeverity::Blocker);
    }

    /// Updates live upstream tunnel reachability without dropping the fail-closed tunnel lock.
    /// Returns `true` if the tunnel recovered from offline back to reachable.
    pub fn set_upstream_reachable(&mut self, reachable: bool) -> bool {
        let recovered = !self.upstream_reachable && reachable;
        self.upstream_reachable = reachable;
        if reachable {
            self.consecutive_health_failures = 0;
        }
        apply_upstream_health_to_report(&mut self.leak_report, reachable);
        recovered
    }

    pub fn is_core_alive(&mut self) -> bool {
        self.runner.is_alive()
    }

    fn launch_candidate(
        state: &AppStateSnapshot,
        state_dir: &Path,
        explicit_core: Option<&Path>,
        raw_node: &ProxyNode,
        target_host: &str,
        cached_ips: &std::collections::BTreeMap<String, Vec<String>>,
        was_pf_locked: bool,
        pf_should_arm: bool,
    ) -> Result<TunnelRunner, String> {
        let mut effective_node = raw_node.clone();
        let should_pre_resolve = (state.engine == perroute_core::model::TunnelEngine::SingBox && state.tun_enabled)
            || was_pf_locked
            || pf_should_arm;
        if should_pre_resolve && target_host.parse::<std::net::IpAddr>().is_err() {
            if effective_node.param("sni").is_none() {
                effective_node.params.insert("sni".into(), target_host.to_string());
            }
            if effective_node.param("host").is_none() && effective_node.param("type") != Some("ws") {
                effective_node.params.insert("host".into(), target_host.to_string());
            }
            if let Some(cached) = cached_ips.get(target_host.trim()).and_then(|v| v.first()) {
                effective_node.server = cached.clone();
            } else if !was_pf_locked {
                if let Some((ip, _)) = resolve_host_endpoints_timeout(target_host, effective_node.port, 1800).into_iter().next() {
                    effective_node.server = ip;
                } else {
                    effective_node.server = target_host.to_string();
                }
            } else {
                effective_node.server = target_host.to_string();
            }
        } else {
            effective_node.server = target_host.to_string();
        }
        // Keep SS on the native outbound. Prepending bytes to a completed
        // encrypted stream corrupts framing and a TCP-only relay loses UDP.
        let mut effective_servers: Vec<_> = state.servers.iter().filter(|srv| {
            state.mode == RoutingMode::SplitPerApp
                && state.apps.iter().any(|app| app.server_id.as_deref() == Some(&srv.id))
        }).cloned().collect();
        for srv in &mut effective_servers {
            if should_pre_resolve && srv.server.parse::<std::net::IpAddr>().is_err() {
                let orig_host = srv.server.clone();
                if srv.param("sni").is_none() {
                    srv.params.insert("sni".into(), orig_host.clone());
                }
                if srv.param("host").is_none() && srv.param("type") != Some("ws") {
                    srv.params.insert("host".into(), orig_host.clone());
                }
                if let Some(cached) = cached_ips.get(orig_host.trim()).and_then(|v| v.first()) {
                    srv.server = cached.clone();
                } else if !was_pf_locked {
                    if let Some((ip, _)) = resolve_host_endpoints_timeout(&orig_host, srv.port, 1200).into_iter().next() {
                        srv.server = ip;
                    }
                }
            }
        }

        let policy = state.shield_policy();
        let cfg = generate_config(&effective_node, &state.apps, &effective_servers, &policy);
        let apply_net_shield = state.mode == RoutingMode::GlobalStrict;
        let runner = TunnelRunner::start_with_net_shield(
            state.engine,
            state_dir,
            &cfg,
            explicit_core,
            state.socks_port,
            apply_net_shield,
        )?;
        Ok(runner)
    }

    pub(crate) fn stop_for_lock(mut self) -> Result<(), String> {
        self.preserve_killswitch_on_drop = true;
        self.cleanup_inner()
    }

    pub fn stop(mut self) -> Result<(), String> {
        self.preserve_killswitch_on_drop = false;
        let rest = self.cleanup_inner();
        let stop = self.runner.stop_checked();
        let unlock = helper_disarm_killswitch();
        rest.and(stop).and(unlock)
    }

    fn cleanup_inner(&self) -> Result<(), String> {
        let _ = std::fs::remove_file(self.state_dir.join("desired-timezone"));
        Self::recover_leftovers(&self.state_dir, &self.home_dir)
    }
}

impl Drop for ShieldedSession {
    fn drop(&mut self) {
        if self.preserve_killswitch_on_drop {
            let _ = std::fs::remove_file(self.state_dir.join("desired-timezone"));
            self.runner.stop_preserving_killswitch();
            return;
        }
        let _ = helper_disarm_killswitch();
        let _ = self.cleanup_inner();
        self.runner.stop();
    }
}

pub fn resolve_upstream_endpoints(host: &str, port: u16) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    if let Ok(ip) = host.trim().parse::<std::net::IpAddr>() {
        if !ip.is_loopback() {
            out.push((ip.to_string(), port));
        }
        return out;
    }
    if let Ok(addrs) = (host, port).to_socket_addrs() {
        for addr in addrs.take(6) {
            let ip = addr.ip();
            if !ip.is_loopback() {
                let s = ip.to_string();
                if !out.iter().any(|(existing, _)| existing == &s) {
                    out.push((s, port));
                }
            }
        }
    }
    out
}

// The direct IPv6 probe runs as curl. In Split it tests the unselected
// network unless curl itself is one of the protected processes.
fn scope_split_ipv6_probe(report: &mut LeakGateReport, apps: &[AppTarget]) {
    if apps.is_empty() || apps.iter().any(|app| {
        let name = app.identifier.rsplit(['/', '\\']).next().unwrap_or_default();
        name.eq_ignore_ascii_case("curl") || name.eq_ignore_ascii_case("curl.exe")
    }) {
        return;
    }
    for finding in &mut report.findings {
        if finding.code == "IPV6_EXPOSED" {
            finding.code = "SPLIT_DIRECT_IPV6";
            finding.severity = LeakSeverity::Warning;
            finding.message = "Direct IPv6 is available to unselected apps. Selected app IPv6 blocking has not been independently verified.".into();
        }
    }
    report.protected = !report.findings.iter().any(|f| f.severity == LeakSeverity::Blocker);
}

fn append_split_mode_findings(
    report: &mut LeakGateReport,
    mode: RoutingMode,
    tun_enabled: bool,
    apps: &[AppTarget],
    relaunched_apps: &[String],
    home_dir: &Path,
) {
    if mode != RoutingMode::SplitPerApp {
        return;
    }
    if apps.is_empty() {
        report.findings.push(LeakFinding {
            code: "SPLIT_PROXY_ONLY",
            severity: LeakSeverity::Warning,
            message: "No desktop apps selected. Only explicit proxy clients use this tunnel.".into(),
        });
        return;
    }
    if tun_enabled {
        return;
    }
    let discovered = discover_installed_apps(apps, home_dir);
    let mut native_apps: Vec<String> = Vec::new();
    let mut unshielded_selected_running: Vec<String> = Vec::new();

    for d in discovered.into_iter().filter(|d| d.selected && d.category != AppCategory::AiCli) {
        let raw_target = if !d.target_path.is_empty() {
            d.target_path.as_str()
        } else {
            d.identifier.as_str()
        };
        let exe = resolve_executable(raw_target);
        if classify_app(&exe) == AppKind::MacNative {
            native_apps.push(d.display_name.clone());
        } else if d.running {
            let name_lower = d.display_name.to_ascii_lowercase();
            let id_lower = d.identifier.to_ascii_lowercase();
            let already_restarted = relaunched_apps.iter().any(|r| {
                let rl = r.to_ascii_lowercase();
                rl == name_lower || rl == id_lower || rl.contains(&id_lower)
            });
            if !already_restarted {
                unshielded_selected_running.push(d.display_name.clone());
            }
        }
    }

    if !native_apps.is_empty() {
        report.findings.push(LeakFinding {
            code: "NATIVE_APP_NEEDS_TUN",
            severity: LeakSeverity::Blocker,
            message: format!(
                "Native macOS apps ({}) ignore env proxies in Split mode — enable Kernel TUN or switch to All Apps.",
                native_apps.join(", ")
            ),
        });
    }
    if !unshielded_selected_running.is_empty()
        && !report
            .findings
            .iter()
            .any(|f| f.code == "PRE_OPENED_APPS_NEED_RELAUNCH")
    {
        report.findings.push(LeakFinding {
            code: "PRE_OPENED_APPS_NEED_RELAUNCH",
            severity: LeakSeverity::Warning,
            message: format!(
                "Selected apps already running need clean relaunch: {}",
                unshielded_selected_running.join(", ")
            ),
        });
    }
    report.protected = !report
        .findings
        .iter()
        .any(|f| f.severity == LeakSeverity::Blocker);
}

fn append_macos_kernel_warning(report: &mut LeakGateReport, tun_enabled: bool) {
    if cfg!(target_os = "macos")
        && !tun_enabled
        && !report
            .findings
            .iter()
            .any(|f| f.code == "KERNEL_TUN_RECOMMENDED" || f.code == "NATIVE_APP_NEEDS_TUN")
    {
        report.findings.push(LeakFinding {
            code: "KERNEL_TUN_RECOMMENDED",
            severity: LeakSeverity::Warning,
            message: "OS TUN is off — enable Kernel TUN to lock /etc/localtime, router DNS, and raw UDP sockets system-wide.".into(),
        });
    }
}

pub(crate) fn apply_upstream_health_to_report(report: &mut LeakGateReport, reachable: bool) {
    report
        .findings
        .retain(|f| f.code != "NO_UPSTREAM_INTERNET");
    if !reachable {
        report.findings.push(LeakFinding {
            code: "NO_UPSTREAM_INTERNET",
            severity: LeakSeverity::Blocker,
            message: "Internet or upstream VPS is unreachable — tunnel remains fail-closed until network recovers.".into(),
        });
    }
    report.protected = !report
        .findings
        .iter()
        .any(|f| f.severity == LeakSeverity::Blocker);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn split_direct_ipv6_probe_respects_selection_and_other_blockers() {
        let app = |id: &str| AppTarget { identifier: id.into(), display_name: id.into(), server_id: None };
        let mut report = LeakGateReport {
            protected: false,
            findings: vec![LeakFinding {
                code: "IPV6_EXPOSED", severity: LeakSeverity::Blocker, message: String::new(),
            }],
        };
        scope_split_ipv6_probe(&mut report, &[app("/usr/bin/curl")]);
        assert!(!report.protected);
        let mut blocked = report.clone();
        blocked.findings.push(LeakFinding {
            code: "NO_TUNNEL_EXIT", severity: LeakSeverity::Blocker, message: String::new(),
        });
        scope_split_ipv6_probe(&mut blocked, &[app("ChatGPT")]);
        assert!(!blocked.protected);
        scope_split_ipv6_probe(&mut report, &[app("ChatGPT")]);
        assert!(report.protected);
        assert_eq!(report.findings[0].code, "SPLIT_DIRECT_IPV6");
    }

    #[test]
    fn split_mode_without_tun_blocks_native_macos_apps_and_clears_with_tun() {
        let root = std::env::temp_dir().join("perroute-split-native-test");
        let _ = fs::remove_dir_all(&root);
        let macos_bin = root.join("Applications/NativeProbe.app/Contents/MacOS");
        fs::create_dir_all(&macos_bin).unwrap();
        fs::write(macos_bin.join("NativeProbe"), b"stub").unwrap();
        fs::write(
            root.join("Applications/NativeProbe.app/Contents/Info.plist"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\"><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>dev.perroute.nativeprobe</string><key>CFBundleExecutable</key><string>NativeProbe</string></dict></plist>",
        )
        .unwrap();

        let apps = vec![AppTarget {
            display_name: "NativeProbe".into(),
            identifier: root
                .join("Applications/NativeProbe.app")
                .to_string_lossy()
                .into_owned(),
            server_id: None,
        }];

        let mut no_tun_report = LeakGateReport {
            protected: true,
            findings: Vec::new(),
        };
        append_split_mode_findings(
            &mut no_tun_report,
            RoutingMode::SplitPerApp,
            false,
            &apps,
            &[],
            &root,
        );
        assert!(!no_tun_report.protected);
        assert!(no_tun_report
            .findings
            .iter()
            .any(|f| f.code == "NATIVE_APP_NEEDS_TUN"));

        let mut with_tun_report = LeakGateReport {
            protected: true,
            findings: Vec::new(),
        };
        append_split_mode_findings(
            &mut with_tun_report,
            RoutingMode::SplitPerApp,
            true,
            &apps,
            &[],
            &root,
        );
        assert!(with_tun_report.protected);
        assert!(with_tun_report.findings.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn upstream_health_report_blocks_on_disconnect_and_recovers() {
        let mut report = LeakGateReport {
            protected: true,
            findings: Vec::new(),
        };
        apply_upstream_health_to_report(&mut report, false);
        assert!(!report.protected);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "NO_UPSTREAM_INTERNET" && f.severity == LeakSeverity::Blocker));

        apply_upstream_health_to_report(&mut report, true);
        assert!(report.protected);
        assert!(!report
            .findings
            .iter()
            .any(|f| f.code == "NO_UPSTREAM_INTERNET"));
    }

}
