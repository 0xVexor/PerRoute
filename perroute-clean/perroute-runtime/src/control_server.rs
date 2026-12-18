use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use perroute_core::geo::{resolve_geo, GeoProfile};
use perroute_core::json_mini::{parse_json, JsonValue};
use perroute_core::leak_gate::LeakSeverity;
use perroute_core::model::{AppTarget, Protocol, RoutingMode, TunnelEngine};
use perroute_core::parser::parse_share_links;

use crate::apps::{discover_installed_apps, install_browser_native_hosts, AppCategory};
use crate::desktop_ui::resolve_ui_asset;
use crate::engine::{
    detect_macos_primary_dns_ip, helper_arm_killswitch, helper_disarm_killswitch,
    helper_stop_tun_preserving_killswitch, install_macos_tun_helper, is_core_available,
    is_killswitch_pf_active, is_tun_helper_ready, is_tun_helper_tunnel_running,
    resolve_core_binary, start_split_killswitch_tun,
};
use crate::launcher::{
    build_launch_spec_with_proxy_flags, build_relaunch_spec, patch_chromium_default_profile_geo,
    resolve_executable, spawn_shielded_verified, stop_pre_opened, AppKind,
};
use crate::os_shield::{AtomicDesktopShield, OsKind, SystemExecutor};
use crate::probe::{
    check_server_or_internet_reachable, detect_direct_country_fast, has_default_internet_route,
    ping_proxy_nodes_real_delay, ping_proxy_nodes_real_delay_cancellable,
    probe_socks_health_latency_ms, probe_socks_url_latency_ms, resolve_host_endpoints_timeout,
    resolve_host_via_doh_socks,
};
use crate::session::{infer_country_from_unspoofed_host_timezone, ShieldedSession};
use crate::traffic_policy::OfflinePolicy;
use crate::store::{encode_sub_meta, AppConfigStore, AppStateSnapshot, SubscriptionMeta};
use crate::subscription::{fetch_subscription, fetch_subscription_with_meta, FetchedSubscription};

pub struct DaemonState {
    pub state_dir: PathBuf,
    pub home_dir: PathBuf,
    pub explicit_core: Option<PathBuf>,
    pub snapshot: AppStateSnapshot,
    pub session: Option<ShieldedSession>,
    pub token: String,
    pub server_latencies: BTreeMap<String, Option<u32>>,
    pub cached_server_ips: BTreeMap<String, Vec<String>>,
    pub ping_in_progress: bool,
    pub ping_cancel: Arc<AtomicBool>,
    pub ping_epoch: u64,
    pub pending_select_fastest: bool,
    pub connect_in_progress: bool,
    disconnecting: bool,
    pub connect_cancel: Arc<AtomicBool>,
    pub connect_epoch: u64,
    pub connect_op_lock: Arc<Mutex<()>>,
    pub kill_switch_tripped: bool,
    pub split_killswitch_active: bool,
    policy_failed: bool,
    pub last_split_ks_cfg: Option<String>,
    pub state_seq: u64,
}

impl DaemonState {
    pub fn load(state_dir: PathBuf, home_dir: PathBuf, explicit_core: Option<PathBuf>) -> Result<Self, String> {
        fs::create_dir_all(&state_dir).map_err(|e| format!("State dir error: {e}"))?;
        let store = AppConfigStore::new(&state_dir);
        let mut snapshot = store.load()?;
        if !crate::browser_only() {
            crate::apps::resolve_saved_bundles(&mut snapshot.apps, &home_dir);
        }
        if crate::browser_only() {
            snapshot.kill_switch = true;
            snapshot.control_port = 17999;
            snapshot.socks_port = 17990;
            snapshot.http_port = 17991;
            snapshot.mode = RoutingMode::SplitPerApp;
            snapshot.apps.clear();
            snapshot.tun_enabled = false;
            snapshot.auto_shield_apps = false;
        }
        let token = generate_session_token(&state_dir)?;
        let cached_server_ips = load_dns_cache(&state_dir);
        let loaded = Self {
            state_dir,
            home_dir,
            explicit_core,
            snapshot,
            session: None,
            token,
            server_latencies: BTreeMap::new(),
            cached_server_ips,
            ping_in_progress: false,
            ping_cancel: Arc::new(AtomicBool::new(false)),
            ping_epoch: 0,
            pending_select_fastest: false,
            connect_in_progress: false,
            disconnecting: false,
            connect_cancel: Arc::new(AtomicBool::new(false)),
            connect_epoch: 0,
            connect_op_lock: Arc::new(Mutex::new(())),
            kill_switch_tripped: false,
            split_killswitch_active: false,
            policy_failed: false,
            last_split_ks_cfg: None,
            state_seq: 1,
        };
        Ok(loaded)
    }

    /// Fail-closed watchdog: trips Kill Switch (preserving OS proxy/PF lock or engaging Split Blackhole)
    /// if an active core exits unexpectedly.
    pub fn check_kill_switch_watchdog(&mut self) {
        if self.connect_in_progress {
            return;
        }
        let Some(sess) = self.session.as_mut() else {
            return;
        };
        if sess.is_core_alive() {
            return;
        }
        let dead = self.session.take().unwrap();
        self.state_seq = self.state_seq.wrapping_add(1);
        let stopped = if OfflinePolicy::for_state(&self.snapshot) == OfflinePolicy::Global {
            dead.stop_for_lock()
        } else {
            dead.stop()
        };
        if stopped.is_err() {
            eprintln!("Egress could not fully restore the previous session");
        }
        let _ = reconcile_failure(self);
    }

    pub fn status_json(&mut self) -> String {
        self.check_kill_switch_watchdog();
        let connected = self.session.is_some();
        let pending_routes = self.session.as_ref().is_some_and(|s| {
            s.mode != self.snapshot.mode || (s.mode == RoutingMode::SplitPerApp && s.apps != self.snapshot.apps)
        });

        let (protected, exit_ip, direct_ip, geo_val, findings) = if let Some(sess) = &self.session {
            if connected {
                let items: Vec<JsonValue> = sess
                    .leak_report
                    .findings
                    .iter()
                    .map(|f| {
                        JsonValue::obj(vec![
                            ("code", JsonValue::Str(f.code.into())),
                            (
                                "severity",
                                JsonValue::Str(match f.severity {
                                    LeakSeverity::Blocker => "blocker".into(),
                                    LeakSeverity::Warning => "warning".into(),
                                }),
                            ),
                            ("message", JsonValue::Str(f.message.clone())),
                        ])
                    })
                    .collect();
                (
                    sess.leak_report.protected,
                    sess.exit_ip.clone(),
                    sess.direct_ip.clone(),
                    Some(sess.geo.clone()),
                    items,
                )
            } else {
                (false, None, None, None, Vec::new())
            }
        } else {
            (false, None, None, None, Vec::new())
        };

        let geo_json = match geo_val {
            Some(g) => JsonValue::obj(vec![
                ("country", JsonValue::Str(g.country)),
                ("timezone", JsonValue::Str(g.timezone)),
                ("locale", JsonValue::Str(g.locale)),
                ("acceptLanguage", JsonValue::Str(g.accept_language)),
                ("latitude", JsonValue::Float(g.latitude)),
                ("longitude", JsonValue::Float(g.longitude)),
            ]),
            None => JsonValue::Null,
        };

        let server_items: Vec<JsonValue> = self
            .snapshot
            .servers
            .iter()
            .map(|s| {
                let latency_val = match self.server_latencies.get(&s.id) {
                    Some(Some(ms)) => JsonValue::Number(*ms as i64),
                    Some(None) => JsonValue::Number(-1),
                    None => JsonValue::Null,
                };
                JsonValue::obj(vec![
                    ("id", JsonValue::Str(s.id.clone())),
                    ("name", JsonValue::Str(s.name.clone())),
                    (
                        "protocol",
                        JsonValue::Str(match s.protocol {
                            Protocol::Vless => "vless".into(),
                            Protocol::Vmess => "vmess".into(),
                            Protocol::Trojan => "trojan".into(),
                            Protocol::Shadowsocks => "shadowsocks".into(),
                            Protocol::Socks5 => "socks5".into(),
                        }),
                    ),
                    ("server", JsonValue::Str(s.server.clone())),
                    ("port", JsonValue::Number(s.port as i64)),
                    ("latencyMs", latency_val),
                    (
                        "subUrl",
                        s.param("sub_url")
                            .map(|u| JsonValue::Str(u.to_string()))
                            .unwrap_or(JsonValue::Null),
                    ),
                ])
            })
            .collect();

        let app_items: Vec<JsonValue> = self
            .snapshot
            .apps
            .iter()
            .map(|a| {
                JsonValue::obj(vec![
                    ("displayName", JsonValue::Str(a.display_name.clone())),
                    ("identifier", JsonValue::Str(a.identifier.clone())),
                    (
                        "serverId",
                        a.server_id
                            .clone()
                            .map(JsonValue::Str)
                            .unwrap_or(JsonValue::Null),
                    ),
                ])
            })
            .collect();

        JsonValue::obj(vec![
            ("browserOnly", JsonValue::Bool(crate::browser_only())),
            ("connected", JsonValue::Bool(connected)),
            ("protected", JsonValue::Bool(protected && !pending_routes)),
            ("routesPending", JsonValue::Bool(pending_routes)),
            (
                "mode",
                JsonValue::Str(match self.snapshot.mode {
                    RoutingMode::SplitPerApp => "split".into(),
                    RoutingMode::GlobalStrict => "global".into(),
                }),
            ),
            (
                "engine",
                JsonValue::Str(match self.snapshot.engine {
                    TunnelEngine::Xray => "xray".into(),
                    TunnelEngine::SingBox => "sing-box".into(),
                }),
            ),
            ("tunEnabled", JsonValue::Bool(self.snapshot.tun_enabled)),
            ("tunActive", JsonValue::Bool(self.session.as_ref().is_some_and(|s| s.tun_enabled))),
            ("tunHelperInstalled", JsonValue::Bool(is_tun_helper_ready())),
            ("autoShieldApps", JsonValue::Bool(self.snapshot.auto_shield_apps)),
            ("pingInProgress", JsonValue::Bool(self.ping_in_progress)),
            ("connectingInProgress", JsonValue::Bool(self.connect_in_progress)),
            ("disconnecting", JsonValue::Bool(self.disconnecting)),
            ("stateSeq", JsonValue::Number(self.state_seq as i64)),
            (
                "hasXray",
                JsonValue::Bool(is_core_available(
                    TunnelEngine::Xray,
                    self.explicit_core.as_deref(),
                )),
            ),
            (
                "hasSingBox",
                JsonValue::Bool(is_core_available(
                    TunnelEngine::SingBox,
                    self.explicit_core.as_deref(),
                )),
            ),
            ("blackholeIpv6", JsonValue::Bool(self.snapshot.blackhole_ipv6)),
            ("blockQuic", JsonValue::Bool(self.snapshot.block_quic)),
            ("killSwitch", JsonValue::Bool(self.snapshot.kill_switch)),
            ("killSwitchError", JsonValue::Bool(self.policy_failed)),
            ("killSwitchTripped", JsonValue::Bool(self.kill_switch_tripped)),
            ("killSwitchPfActive", JsonValue::Bool(is_killswitch_pf_active())),
            ("killSwitchSplitActive", JsonValue::Bool(self.split_killswitch_active)),
            (
                "killSwitchSplitArmed",
                JsonValue::Bool(
                    self.snapshot.mode == RoutingMode::SplitPerApp
                        && self.snapshot.kill_switch
                        && !self.snapshot.apps.is_empty(),
                ),
            ),
            (
                "upstreamReachable",
                JsonValue::Bool(
                    self.session
                        .as_ref()
                        .is_some_and(|s| s.upstream_reachable)
                        && has_default_internet_route(),
                ),
            ),
            (
                "networkOnline",
                JsonValue::Bool(if connected {
                    has_default_internet_route()
                        && self.session.as_ref().is_some_and(|s| s.upstream_reachable)
                } else {
                    has_default_internet_route()
                }),
            ),
            ("isolateLan", JsonValue::Bool(self.snapshot.isolate_lan)),
            ("socksPort", JsonValue::Number(self.snapshot.socks_port as i64)),
            ("httpPort", JsonValue::Number(self.snapshot.http_port as i64)),
            (
                "exitIp",
                exit_ip.map(JsonValue::Str).unwrap_or(JsonValue::Null),
            ),
            (
                "directIp",
                direct_ip.map(JsonValue::Str).unwrap_or(JsonValue::Null),
            ),
            (
                "directCountry",
                self.session
                    .as_ref()
                    .and_then(|s| s.direct_country.clone())
                    .or_else(|| self.snapshot.origin_country.clone())
                    .map(JsonValue::Str)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "hostCountry",
                self.snapshot
                    .origin_country
                    .clone()
                    .or_else(|| infer_country_from_unspoofed_host_timezone(&self.state_dir))
                    .map(JsonValue::Str)
                    .unwrap_or(JsonValue::Null),
            ),
            ("geo", geo_json),
            ("findings", JsonValue::Array(findings)),
            ("serverCount", JsonValue::Number(self.snapshot.servers.len() as i64)),
            ("appCount", JsonValue::Number(self.snapshot.apps.len() as i64)),
            (
                "mainServerId",
                self.snapshot
                    .main_server_id
                    .clone()
                    .map(JsonValue::Str)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "chainExitId",
                self.snapshot
                    .chain_exit_id
                    .clone()
                    .map(JsonValue::Str)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "countryOverride",
                self.snapshot
                    .country_override
                    .clone()
                    .map(JsonValue::Str)
                    .unwrap_or(JsonValue::Null),
            ),
            ("servers", JsonValue::Array(server_items)),
            ("apps", JsonValue::Array(app_items)),
            (
                "subscriptions",
                JsonValue::Array(
                    self.snapshot
                        .subscriptions
                        .iter()
                        .cloned()
                        .map(JsonValue::Str)
                        .collect(),
                ),
            ),
            (
                "subscriptionMeta",
                JsonValue::Array(
                    self.snapshot
                        .subscriptions
                        .iter()
                        .map(|url| {
                            let mut meta = self
                                .snapshot
                                .subscription_meta
                                .iter()
                                .find(|m| &m.url == url)
                                .cloned()
                                .unwrap_or_else(|| SubscriptionMeta::from_url(url));
                            let live_count = self
                                .snapshot
                                .servers
                                .iter()
                                .filter(|s| s.param("sub_url") == Some(url.as_str()))
                                .count();
                            if live_count > 0 {
                                meta.node_count = live_count;
                            }
                            encode_sub_meta(&meta)
                        })
                        .collect(),
                ),
            ),
        ])
        .to_pretty_string()
    }
}

/// Runs a loopback-only authenticated local HTTP+JSON control API (`127.0.0.1:<port>`).
pub fn serve_daemon(shared: Arc<Mutex<DaemonState>>) -> Result<(), String> {
    let port = {
        let guard = shared.lock().map_err(|_| "State lock poisoned".to_string())?;
        guard.snapshot.control_port
    };
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let listener = TcpListener::bind(addr).map_err(|e| format!("Cannot bind control API on {addr}: {e}"))?;
    // Pairing and secondary launches also load state. Only the listener owns host recovery.
    {
        let mut guard = shared.lock().map_err(|_| "State lock poisoned".to_string())?;
        let state_dir = &guard.state_dir;
        if let Ok(entries) = fs::read_dir(&state_dir) {
            for ent in entries.flatten() {
                if ent.file_name().to_string_lossy().starts_with("ping-tmp-") {
                    let _ = fs::remove_dir_all(ent.path());
                }
            }
        }
        if is_tun_helper_tunnel_running() {
            if OfflinePolicy::for_state(&guard.snapshot) == OfflinePolicy::Global {
                helper_stop_tun_preserving_killswitch()?;
            } else {
                crate::engine::helper_stop_tun()?;
            }
        }
        ShieldedSession::recover_leftovers(state_dir, &guard.home_dir)?;
        let _ = fs::remove_file(guard.state_dir.join("clean-shutdown.ts"));
        let _ = sync_policy(&mut guard);
    }
    println!(
        "Egress Daemon listening on http://{addr} (token file: {}/control-token)",
        shared.lock().unwrap().state_dir.display()
    );

    // Automatically ping all saved servers once in the background when daemon boots (only when online),
    // yielding briefly so initial UI /status and /connect requests never wait on cold boot.
    {
        let bg_shared = Arc::clone(&shared);
        let should_boot_ping = {
            let mut guard = bg_shared.lock().map_err(|_| "State lock poisoned".to_string())?;
            if guard.snapshot.servers.is_empty() || is_killswitch_pf_active() || !has_default_internet_route() {
                false
            } else {
                guard.ping_cancel.store(false, Ordering::Relaxed);
                guard.ping_epoch = guard.ping_epoch.wrapping_add(1);
                guard.ping_in_progress = true;
                true
            }
        };
        if should_boot_ping {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(350));
                let (targets, state_dir, explicit_core, ping_cancel, req_epoch, need_origin) = {
                    let Ok(mut guard) = bg_shared.lock() else {
                        return;
                    };
                    let blocked = guard.session.is_some()
                        || is_killswitch_pf_active()
                        || !has_default_internet_route()
                        || guard.ping_cancel.load(Ordering::Relaxed);
                    if blocked || guard.snapshot.servers.is_empty() {
                        guard.ping_in_progress = false;
                        return;
                    }
                    (
                        guard.snapshot.servers.clone(),
                        guard.state_dir.clone(),
                        guard.explicit_core.clone(),
                        Arc::clone(&guard.ping_cancel),
                        guard.ping_epoch,
                        guard.snapshot.origin_country.is_none(),
                    )
                };
                if need_origin {
                    if let Some(dc) = detect_direct_country_fast() {
                        if let Ok(mut guard) = bg_shared.lock() {
                            if guard.snapshot.origin_country.is_none() {
                                guard.snapshot.origin_country = Some(dc);
                                let _ = AppConfigStore::new(&guard.state_dir).save(&guard.snapshot);
                                guard.state_seq = guard.state_seq.wrapping_add(1);
                            }
                        }
                    }
                }
                let results = ping_proxy_nodes_real_delay_cancellable(
                    &targets,
                    &state_dir,
                    explicit_core.as_deref(),
                    2800,
                    &ping_cancel,
                );
                if let Ok(mut guard) = bg_shared.lock() {
                    if guard.ping_epoch == req_epoch && !ping_cancel.load(Ordering::Relaxed) {
                        let pick_fastest = guard.pending_select_fastest;
                        apply_ping_results(&mut guard, results, pick_fastest, None);
                    }
                    if guard.ping_epoch == req_epoch {
                        guard.ping_in_progress = false;
                        guard.pending_select_fastest = false;
                        guard.state_seq = guard.state_seq.wrapping_add(1);
                    }
                }
            });
        }
    }

    // Lightweight self-healing + fail-closed watchdog:
    // - Auto-heals an active session if host route is up and core exited or tunnel stalled ~20s
    //   (prevents silent 1-2h drops after NAT expiry or macOS sleep/wake).
    // - Trips Kill Switch if host route is offline or auto-heal cannot recover.
    {
        let wd_shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let mut ticks = 0u64;
            let mut last_reheal_at: Option<std::time::Instant> = None;
            let mut consecutive_auto_heals: u8 = 0;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3));
                ticks = ticks.wrapping_add(1);
                let route_up = has_default_internet_route();
                let mut need_reheal = false;
                let probe_port = {
                    let Ok(mut guard) = wd_shared.try_lock() else {
                        continue;
                    };
                    if guard.session.is_none() {
                        consecutive_auto_heals = 0;
                        if !guard.connect_in_progress && !crate::browser_only() && cfg!(target_os = "macos") {
                            let lost = match OfflinePolicy::for_state(&guard.snapshot) {
                                OfflinePolicy::Direct => guard.split_killswitch_active || is_killswitch_pf_active(),
                                OfflinePolicy::Split => !guard.split_killswitch_active || !is_tun_helper_tunnel_running(),
                                OfflinePolicy::Global => !is_killswitch_pf_active(),
                            };
                            if lost || guard.policy_failed {
                                let _ = sync_policy(&mut guard);
                                guard.state_seq = guard.state_seq.wrapping_add(1);
                            }
                        }
                        continue;
                    }
                    let core_alive = guard.session.as_mut().is_some_and(|s| s.is_core_alive());
                    if !core_alive {
                        if guard.snapshot.kill_switch && guard.snapshot.mode == RoutingMode::SplitPerApp {
                            guard.check_kill_switch_watchdog();
                            continue;
                        }
                        if route_up
                            && !guard.connect_in_progress
                            && last_reheal_at.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(25))
                            && consecutive_auto_heals < 4
                        {
                            need_reheal = true;
                            None
                        } else {
                            guard.check_kill_switch_watchdog();
                            None
                        }
                    } else if !route_up {
                        let changed = if let Some(sess) = guard.session.as_mut() {
                            let prev = sess.upstream_reachable;
                            sess.consecutive_health_failures = 2;
                            sess.set_upstream_reachable(false);
                            prev
                        } else {
                            false
                        };
                        if changed {
                            guard.state_seq = guard.state_seq.wrapping_add(1);
                        }
                        None
                    } else {
                        let was_down = guard
                            .session
                            .as_ref()
                            .is_some_and(|s| !s.upstream_reachable);
                        if ticks % 3 == 0 || was_down {
                            guard.session.as_ref().map(|s| s.socks_port)
                        } else {
                            None
                        }
                    }
                };
                if let Some(socks_port) = probe_port {
                    let lat_ms = probe_socks_health_latency_ms(socks_port, 2500);
                    let ok = lat_ms.is_some();
                    if let Ok(mut guard) = wd_shared.lock() {
                        if ok {
                            consecutive_auto_heals = 0;
                        }
                        if let Some(ms) = lat_ms {
                            if let Some(main_id) = guard.snapshot.resolve_main().map(|s| s.id.clone()) {
                                guard.server_latencies.insert(main_id, Some(ms));
                            }
                        }
                        let prev_reachable = guard.session.as_ref().map(|s| s.upstream_reachable);
                        let recovered = if let Some(sess) = guard.session.as_mut() {
                            if ok {
                                sess.set_upstream_reachable(true)
                            } else {
                                sess.consecutive_health_failures =
                                    sess.consecutive_health_failures.saturating_add(1);
                                if sess.consecutive_health_failures >= 2 {
                                    sess.set_upstream_reachable(false);
                                }
                                if sess.consecutive_health_failures >= 4
                                    && route_up
                                    && !guard.connect_in_progress
                                    && last_reheal_at.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(25))
                                    && consecutive_auto_heals < 4
                                {
                                    need_reheal = true;
                                }
                                false
                            }
                        } else {
                            false
                        };
                        if recovered {
                            if let Some(sess) = guard.session.as_mut() {
                                if sess.exit_ip.is_none() {
                                    sess.re_audit();
                                }
                            }
                        }
                        if recovered || guard.session.as_ref().map(|s| s.upstream_reachable) != prev_reachable {
                            guard.state_seq = guard.state_seq.wrapping_add(1);
                        }
                    }
                }
                if need_reheal {
                    last_reheal_at = Some(std::time::Instant::now());
                    consecutive_auto_heals = consecutive_auto_heals.saturating_add(1);
                    if !auto_heal_active_session(&wd_shared) {
                        if let Ok(mut guard) = wd_shared.lock() {
                            guard.check_kill_switch_watchdog();
                        }
                    }
                }
            }
        });
    }

    #[cfg(unix)]
    {
        extern "C" {
            fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
        }
        extern "C" fn handle_exit_signal(_sig: i32) {
            DAEMON_SHUTDOWN_REQUESTED.store(true, Ordering::Relaxed);
        }
        unsafe {
            signal(2, handle_exit_signal);
            signal(15, handle_exit_signal);
        }
    }

    let _ = listener.set_nonblocking(true);
    loop {
        if DAEMON_SHUTDOWN_REQUESTED.load(Ordering::Relaxed) {
            shutdown_cleanup(&shared);
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let state = Arc::clone(&shared);
                std::thread::spawn(move || handle_client(stream, state));
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
        }
    }
    Ok(())
}

static DAEMON_SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
pub(crate) fn handle_client_for_test(stream: TcpStream, shared: Arc<Mutex<DaemonState>>) {
    handle_client(stream, shared);
}

fn handle_client(mut stream: TcpStream, shared: Arc<Mutex<DaemonState>>) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let Some(raw) = read_full_http_request(&mut stream) else {
        return;
    };
    let req_head = String::from_utf8_lossy(&raw);
    let req_line = req_head.lines().next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if !crate::browser_only() && method == "GET" && (target == "/ui" || target.starts_with("/ui/") || target.starts_with("/ui?")) {
        let Ok(guard) = shared.lock() else {
            write_http(&mut stream, 500, None, "{\"error\":\"Internal state lock\"}\n");
            return;
        };
        if let Some(res) = resolve_ui_asset(target, guard.snapshot.control_port, &guard.token) {
            match res {
                Ok(asset) => write_binary_http(&mut stream, 200, asset.content_type, &asset.body),
                Err((code, msg)) => write_http(&mut stream, code, None, &error_json(msg)),
            }
            return;
        }
    }
    if method == "GET" && target.starts_with("/apps/icon?") {
        let (tok, state_dir) = {
            let Ok(guard) = shared.lock() else {
                write_http(&mut stream, 500, None, "{\"error\":\"Internal state lock\"}\n");
                return;
            };
            (guard.token.clone(), guard.state_dir.clone())
        };
        match resolve_app_icon_png(target, &tok, &state_dir) {
            Ok(bytes) => write_binary_http(&mut stream, 200, "image/png", &bytes),
            Err((code, msg)) => write_http(&mut stream, code, None, &error_json(msg)),
        }
        return;
    }
    let (status, cors_origin, json_body) = process_http_request_with_origin(&raw, &shared);
    write_http(&mut stream, status, cors_origin.as_deref(), &json_body);
}

fn read_full_http_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    const MAX_REQ_BYTES: usize = 4 * 1024 * 1024;
    let mut raw = Vec::with_capacity(8192);
    let mut chunk = [0u8; 8192];
    let mut header_end: Option<(usize, usize)> = None;
    let mut expected_total: Option<usize> = None;

    loop {
        let n = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        if raw.len() + n > MAX_REQ_BYTES {
            return None;
        }
        raw.extend_from_slice(&chunk[..n]);

        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some((pos, pos + 4));
            } else if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
                header_end = Some((pos, pos + 2));
            }
            if let Some((head_len, body_start)) = header_end {
                let head_str = String::from_utf8_lossy(&raw[..head_len]);
                let content_len = head_str
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            v.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                if body_start + content_len > MAX_REQ_BYTES {
                    return None;
                }
                expected_total = Some(body_start + content_len);
            }
        }

        if let Some(total) = expected_total {
            if raw.len() >= total {
                break;
            }
        }
    }

    if raw.is_empty() {
        None
    } else {
        Some(raw)
    }
}

#[cfg(test)]
pub(crate) fn process_http_request(raw: &[u8], shared: &Arc<Mutex<DaemonState>>) -> (u16, String) {
    let (status, _, body) = process_http_request_with_origin(raw, shared);
    (status, body)
}

fn is_allowed_extension_origin(origin: &str) -> bool {
    origin.starts_with("chrome-extension://") || origin.starts_with("moz-extension://")
}

pub(crate) fn process_http_request_with_origin(
    raw: &[u8],
    shared: &Arc<Mutex<DaemonState>>,
) -> (u16, Option<String>, String) {
    let req_text = String::from_utf8_lossy(raw);
    let Some((head, body)) = req_text.split_once("\r\n\r\n").or_else(|| req_text.split_once("\n\n")) else {
        return (400, None, "{\"error\":\"Malformed request\"}\n".into());
    };

    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut token_header = String::new();
    let mut origin_header = String::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("x-perroute-token") {
                token_header = v.trim().to_string();
            } else if k.eq_ignore_ascii_case("origin") {
                origin_header = v.trim().to_string();
            }
        }
    }

    let Ok(mut guard) = shared.lock() else {
        return (500, None, "{\"error\":\"Internal state lock\"}\n".into());
    };

    let same_ui_origin = format!("http://127.0.0.1:{}", guard.snapshot.control_port);
    let origin_allowed = origin_header.is_empty()
        || is_allowed_extension_origin(&origin_header)
        || origin_header == same_ui_origin;

    if !origin_allowed {
        return (403, None, "{\"error\":\"Cross-origin web access blocked\"}\n".into());
    }
    let cors_origin = if is_allowed_extension_origin(&origin_header) || origin_header == same_ui_origin {
        Some(origin_header)
    } else {
        None
    };

    if method == "OPTIONS" {
        return (204, cors_origin, String::new());
    }

    if token_header != guard.token {
        return (401, cors_origin, "{\"error\":\"Missing or invalid X-PerRoute-Token\"}\n".into());
    }

    if !crate::browser_only() && method == "POST"
        && cors_origin.as_deref().is_some_and(is_allowed_extension_origin)
    {
        return (403, cors_origin, error_json("Use the dedicated browser helper"));
    }
    if crate::browser_only() && !matches!((method, path),
        ("GET", "/status") |
        ("POST", "/connect" | "/disconnect" | "/shutdown" | "/leak-audit" |
         "/servers/import" | "/servers/select" | "/servers/remove" | "/servers/ping" |
         "/subscriptions/update" | "/subscriptions/refresh" | "/subscriptions/remove" |
         "/launch" | "/apps/relaunch")
    ) {
        return (403, cors_origin, error_json("Unavailable in the browser helper"));
    }
    if crate::browser_only() && path == "/connect" && body.trim() != "{}" {
        return (400, cors_origin, error_json("Browser connections use saved proxy settings only"));
    }

    if method == "POST" && guard.disconnecting {
        return (409, cors_origin, error_json("Restoring network settings. Wait for disconnect to finish."));
    }

    // A session being built owns a frozen policy. Never acknowledge edits it would overwrite.
    if method == "POST" && guard.connect_in_progress
        && matches!(path, "/connect" | "/settings" | "/settings/reset" | "/mode" | "/servers/select" | "/killswitch/disarm" | "/killswitch/lock" | "/tun/install-helper" | "/apps" | "/apps/remove")
    {
        return (409, cors_origin, error_json("Connection changing — disconnect or wait before editing settings"));
    }

    // Drop the shared mutex during slow I/O routes (/servers/ping, /apps/discover) so UI status & tray never block.
    if (method, path) == ("POST", "/servers/ping") {
        let req = parse_json(body.trim()).ok();
        let filter_id = req
            .as_ref()
            .and_then(|j| j.get("id"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let select_fastest = req
            .as_ref()
            .and_then(|j| j.get("selectFastest"))
            .is_some_and(|v| matches!(v, JsonValue::Bool(true)));
        let global_tun_active = guard.session.is_some()
            && guard.snapshot.tun_enabled
            && guard.snapshot.mode == RoutingMode::GlobalStrict;
        let pf_locked = is_killswitch_pf_active();
        if global_tun_active || pf_locked {
            if let Some(socks_port) = guard.session.as_ref().map(|s| s.socks_port) {
                let main_id = guard.snapshot.resolve_main().map(|s| s.id.clone());
                drop(guard);
                let live_ms = probe_socks_url_latency_ms(socks_port, 3500);
                let Ok(mut guard) = shared.lock() else {
                    return (500, cors_origin, "{\"error\":\"Internal state lock\"}\n".into());
                };
                if let (Some(id), Some(ms)) = (main_id, live_ms) {
                    guard.server_latencies.insert(id, Some(ms));
                }
                return (200, cors_origin, guard.status_json());
            }
            return (
                400,
                cors_origin,
                error_json("Unlock PF Firewall before pinging servers"),
            );
        }
        if guard.session.is_none() && !has_default_internet_route() {
            return (
                400,
                cors_origin,
                error_json("No internet connection — reconnect Wi-Fi or Ethernet before pinging servers"),
            );
        }
        if guard.ping_in_progress {
            if select_fastest && filter_id.is_none() {
                guard.pending_select_fastest = true;
            }
            return (200, cors_origin, guard.status_json());
        }
        let targets: Vec<_> = guard
            .snapshot
            .servers
            .iter()
            .filter(|s| filter_id.as_ref().is_none_or(|id| &s.id == id))
            .cloned()
            .collect();
        let state_dir = guard.state_dir.clone();
        let explicit_core = guard.explicit_core.clone();
        guard.ping_cancel.store(false, Ordering::Relaxed);
        guard.ping_epoch = guard.ping_epoch.wrapping_add(1);
        let req_epoch = guard.ping_epoch;
        let ping_cancel = Arc::clone(&guard.ping_cancel);
        guard.ping_in_progress = true;
        guard.pending_select_fastest = false;
        drop(guard);

        let results = ping_proxy_nodes_real_delay_cancellable(
            &targets,
            &state_dir,
            explicit_core.as_deref(),
            2800,
            &ping_cancel,
        );
        let Ok(mut guard) = shared.lock() else {
            return (500, cors_origin, "{\"error\":\"Internal state lock\"}\n".into());
        };
        if guard.ping_epoch == req_epoch && !ping_cancel.load(Ordering::Relaxed) {
            let pick_fastest = select_fastest || guard.pending_select_fastest;
            apply_ping_results(&mut guard, results, pick_fastest, filter_id.as_deref());
        }
        if guard.ping_epoch == req_epoch {
            guard.ping_in_progress = false;
            guard.pending_select_fastest = false;
            guard.state_seq = guard.state_seq.wrapping_add(1);
        }
        return (200, cors_origin, guard.status_json());
    }

    if (method, path) == ("POST", "/health-check") {
        guard.check_kill_switch_watchdog();
        let Some(socks_port) = guard.session.as_ref().map(|s| s.socks_port) else {
            return (200, cors_origin, guard.status_json());
        };
        if !has_default_internet_route() {
            if let Some(sess) = guard.session.as_mut() {
                if sess.upstream_reachable {
                    sess.set_upstream_reachable(false);
                    guard.state_seq = guard.state_seq.wrapping_add(1);
                }
            }
            return (200, cors_origin, guard.status_json());
        }
        drop(guard);

        let ok = probe_socks_health_latency_ms(socks_port, 2500).is_some();
        let Ok(mut guard) = shared.lock() else {
            return (500, cors_origin, "{\"error\":\"Internal state lock\"}\n".into());
        };
        let prev = guard.session.as_ref().map(|s| s.upstream_reachable);
        let mut need_audit = false;
        if let Some(sess) = guard.session.as_mut() {
            let recovered = sess.set_upstream_reachable(ok);
            if recovered && sess.exit_ip.is_none() {
                need_audit = true;
            }
        }
        if need_audit {
            if let Some(sess) = guard.session.as_mut() {
                sess.re_audit();
            }
        }
        if need_audit || guard.session.as_ref().map(|s| s.upstream_reachable) != prev {
            guard.state_seq = guard.state_seq.wrapping_add(1);
        }
        return (200, cors_origin, guard.status_json());
    }

    if (method, path) == ("POST", "/connect") {
        let Ok(req_json) = parse_json(if body.trim().is_empty() { "{}" } else { body }) else {
            return (400, cors_origin, error_json("Invalid connection request"));
        };
        let mut candidate = guard.snapshot.clone();
        let mut snapshot_dirty = false;
        {
            let j = &req_json;
            if let Some(id) = j.get("mainServerId").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                if !candidate.servers.iter().any(|s| s.id == id) {
                    return (404, cors_origin, error_json("Unknown server id"));
                }
                candidate.main_server_id = Some(id.to_string());
                if candidate.chain_exit_id.as_deref() == Some(id) {
                    candidate.chain_exit_id = None;
                }
                snapshot_dirty = true;
            }
            if let Some(m) = j.get("mode").and_then(|v| v.as_str()) {
                candidate.mode = if m == "global" {
                    RoutingMode::GlobalStrict
                } else {
                    RoutingMode::SplitPerApp
                };
                snapshot_dirty = true;
            }
            if let Some(e) = j.get("engine").and_then(|v| v.as_str()) {
                candidate.engine = if e == "sing-box" {
                    TunnelEngine::SingBox
                } else {
                    TunnelEngine::Xray
                };
                snapshot_dirty = true;
            }
            if let Some(JsonValue::Bool(v)) = j.get("tunEnabled") {
                candidate.tun_enabled = *v;
                if *v {
                    candidate.engine = TunnelEngine::SingBox;
                }
                snapshot_dirty = true;
            }
            if let Some(chain) = j.get("chainExitId") {
                let next_chain = chain.as_str().filter(|s| !s.is_empty()).map(str::to_string);
                if let Some(ref cid) = next_chain {
                    if !candidate.servers.iter().any(|s| &s.id == cid) {
                        return (404, cors_origin, error_json("Unknown chainExitId server"));
                    }
                    if candidate.resolve_main().map(|s| s.id.as_str()) == Some(cid.as_str()) {
                        return (400, cors_origin, error_json("Chain exit server must differ from the main server"));
                    }
                }
                candidate.chain_exit_id = next_chain;
                snapshot_dirty = true;
            }
        }
        if !candidate.tun_enabled && candidate.engine == TunnelEngine::SingBox
            && !is_core_available(TunnelEngine::SingBox, guard.explicit_core.as_deref())
            && is_core_available(TunnelEngine::Xray, guard.explicit_core.as_deref())
        {
            candidate.engine = TunnelEngine::Xray;
            candidate.tun_enabled = false;
            snapshot_dirty = true;
        }
        let Some(main_node) = candidate.resolve_main().cloned() else {
            return (400, cors_origin, error_json("No server configured in state"));
        };
        if let Err(e) = candidate.validate_routing() {
            return (400, cors_origin, error_json(&e));
        }
        if cfg!(target_os = "macos") && !cfg!(test) && !crate::browser_only()
            && OfflinePolicy::for_state(&candidate) != OfflinePolicy::Direct && !is_tun_helper_ready()
        {
            return (409, cors_origin, error_json("Authorize the network helper before using Kill Switch"));
        }
        let was_pf_locked = is_killswitch_pf_active()
            && candidate.kill_switch && candidate.mode == RoutingMode::GlobalStrict;
        if was_pf_locked {
            let host = main_node.server.trim().to_string();
            if host.parse::<std::net::IpAddr>().is_err()
                && guard
                    .cached_server_ips
                    .get(&host)
                    .is_none_or(|ips| ips.is_empty())
            {
                if let Some(socks_port) = guard.session.as_ref().map(|s| s.socks_port) {
                    let doh_ips = resolve_host_via_doh_socks(&host, socks_port);
                    if !doh_ips.is_empty() {
                        guard.cached_server_ips.insert(host.clone(), doh_ips);
                        save_dns_cache(&guard.state_dir, &guard.cached_server_ips);
                    }
                }
                if guard
                    .cached_server_ips
                    .get(&host)
                    .is_none_or(|ips| ips.is_empty())
                {
                    return (
                        400,
                        cors_origin,
                        error_json("Server domain cannot be resolved while PF Firewall Lock is active — unlock PF briefly or choose a previously connected server"),
                    );
                }
            }
        }
        if !cfg!(test) && !was_pf_locked && !has_default_internet_route() {
            return (
                400,
                cors_origin,
                error_json("No internet connection — check Wi-Fi or Ethernet before connecting"),
            );
        }

        if snapshot_dirty {
            if let Err(e) = AppConfigStore::new(&guard.state_dir).save(&candidate) {
                return (500, cors_origin, error_json(&e));
            }
            guard.snapshot = candidate;
        }

        if !was_pf_locked && is_killswitch_pf_active() {
            if let Err(e) = helper_disarm_killswitch() {
                guard.policy_failed = true;
                return (500, cors_origin, error_json(&e));
            }
        }
        // Cancel any in-flight ping or earlier connect attempt BEFORE dropping shared lock.
        guard.ping_cancel.store(true, Ordering::Relaxed);
        guard.ping_epoch = guard.ping_epoch.wrapping_add(1);
        guard.ping_in_progress = false;
        guard.pending_select_fastest = false;

        guard.connect_cancel.store(true, Ordering::Relaxed);
        let my_cancel = Arc::new(AtomicBool::new(false));
        guard.connect_cancel = Arc::clone(&my_cancel);
        guard.connect_epoch = guard.connect_epoch.wrapping_add(1);
        let my_epoch = guard.connect_epoch;
        guard.connect_in_progress = true;
        guard.kill_switch_tripped = false;

        let auto_shield = match req_json.get("autoShieldApps") {
            Some(JsonValue::Bool(v)) => *v,
            _ => guard.snapshot.auto_shield_apps,
        };
        let mut prev_session = guard.session.take();
        let prev_split_ks = guard.split_killswitch_active;
        if prev_split_ks {
            guard.split_killswitch_active = false;
            guard.last_split_ks_cfg = None;
        }
        let op_lock = Arc::clone(&guard.connect_op_lock);
        let snapshot = guard.snapshot.clone();
        let state_dir = guard.state_dir.clone();
        let home_dir = guard.home_dir.clone();
        let explicit_core = guard.explicit_core.clone();
        let mut cached_ips = guard.cached_server_ips.clone();
        let had_latency = matches!(guard.server_latencies.get(&main_node.id), Some(Some(_)));
        guard.state_seq = guard.state_seq.wrapping_add(1);
        drop(guard);

        let Ok(_op_guard) = op_lock.lock() else {
            return (500, cors_origin, "{\"error\":\"Internal op lock\"}\n".into());
        };

        let keep_pf_on_switch = snapshot.mode == RoutingMode::GlobalStrict
            && snapshot.kill_switch
            && is_tun_helper_ready();
        // Keep the existing Split tunnel during DNS resolution and reachability
        // checks. A slow or dead replacement must not send selected apps direct.
        let hold_split = snapshot.kill_switch && snapshot.mode == RoutingMode::SplitPerApp
            && prev_session.as_ref().is_some_and(|session| session.mode == RoutingMode::SplitPerApp);
        let stopped = if hold_split {
            Ok(())
        } else if let Some(prev) = prev_session.take() {
            if keep_pf_on_switch { prev.stop_for_lock() } else { prev.stop() }
        } else {
            Ok(())
        };

        if my_cancel.load(Ordering::Relaxed) {
            return (409, cors_origin, error_json("Connection superseded"));
        }

        if !was_pf_locked || snapshot.mode == RoutingMode::SplitPerApp {
            let mut host_targets: Vec<(&str, u16)> = vec![(main_node.server.as_str(), main_node.port)];
            if let Some(chain) = snapshot
                .chain_exit_id
                .as_deref()
                .and_then(|id| snapshot.servers.iter().find(|n| n.id == id))
            {
                host_targets.push((chain.server.as_str(), chain.port));
            }
            for app in &snapshot.apps {
                if let Some(sid) = app.server_id.as_deref() {
                    if let Some(srv) = snapshot.servers.iter().find(|n| n.id == sid) {
                        if !host_targets.iter().any(|(h, _)| h == &srv.server.as_str()) {
                            host_targets.push((srv.server.as_str(), srv.port));
                        }
                    }
                }
            }
            for (host, port) in host_targets {
                let resolved = resolve_host_endpoints_timeout(host, port, 1500);
                if !resolved.is_empty() {
                    let ips: Vec<String> = resolved.into_iter().map(|(ip, _)| ip).collect();
                    cached_ips.insert(host.trim().to_string(), ips);
                }
            }
        }

        if my_cancel.load(Ordering::Relaxed) {
            return (409, cors_origin, error_json("Connection superseded"));
        }

        let endpoints = server_endpoints(&main_node.server, main_node.port, &cached_ips);
        // An offline lock or previous server may only allow the old endpoint.
        let preflight = stopped.and_then(|_| if was_pf_locked && keep_pf_on_switch {
            helper_arm_killswitch(&endpoints, !snapshot.isolate_lan)
        } else {
            Ok(())
        });
        if let Err(err) = preflight.and_then(|_| {
            if check_server_or_internet_reachable(&endpoints, was_pf_locked, 1800) {
                Ok(())
            } else {
                Err("No internet connection or proxy server unreachable".to_string())
            }
        }) {
            let err = match prev_session.take() {
                Some(session) => session.stop().err().unwrap_or(err),
                None => err,
            };
            if let Ok(mut guard) = shared.lock() {
                if guard.connect_epoch == my_epoch {
                    guard.connect_in_progress = false;
                    if let Err(e) = reconcile_failure(&mut guard) {
                        return (500, cors_origin, error_json(&e));
                    }
                    guard.state_seq = guard.state_seq.wrapping_add(1);
                }
            }
            return (400, cors_origin, error_json(&err));
        }

        if my_cancel.load(Ordering::Relaxed) {
            return (409, cors_origin, error_json("Connection superseded"));
        }

        let stop_guard = if let Some(session) = prev_session {
            session.stop()
        } else if prev_split_ks {
            helper_stop_tun_preserving_killswitch()
        } else {
            Ok(())
        };
        match stop_guard.and_then(|_| ShieldedSession::start_with_cached_ips_cancellable(
            &snapshot,
            &state_dir,
            &home_dir,
            explicit_core.as_deref(),
            &cached_ips,
            Some(&my_cancel),
        )) {
            Ok(mut sess) => {
                let measured_lat = if !my_cancel.load(Ordering::Relaxed)
                    && sess.upstream_reachable
                    && !had_latency
                {
                    probe_socks_url_latency_ms(sess.socks_port, 2500)
                } else {
                    None
                };
                if my_cancel.load(Ordering::Relaxed) {
                    if keep_pf_on_switch {
                        sess.preserve_killswitch_on_drop = true;
                        drop(sess);
                    } else {
                        let _ = sess.stop();
                    }
                    return (409, cors_origin, error_json("Connection superseded"));
                }
                let Ok(mut guard) = shared.lock() else {
                    return (500, cors_origin, "{\"error\":\"Internal state lock\"}\n".into());
                };
                if guard.connect_epoch != my_epoch || my_cancel.load(Ordering::Relaxed) {
                    drop(guard);
                    if keep_pf_on_switch {
                        sess.preserve_killswitch_on_drop = true;
                        drop(sess);
                    } else {
                        let _ = sess.stop();
                    }
                    return (409, cors_origin, error_json("Connection superseded"));
                }
                guard.connect_in_progress = false;
                let ips: Vec<String> = sess.upstream_endpoints.iter().map(|(ip, _)| ip.clone()).collect();
                if !ips.is_empty() && guard.cached_server_ips.get(main_node.server.trim()) != Some(&ips) {
                    guard.cached_server_ips.insert(main_node.server.trim().to_string(), ips);
                    save_dns_cache(&guard.state_dir, &guard.cached_server_ips);
                }
                if let Some(ms) = measured_lat {
                    guard.server_latencies.insert(main_node.id.clone(), Some(ms));
                }
                if let Some(ref dc) = sess.direct_country {
                    if guard.snapshot.origin_country.as_deref() != Some(dc.as_str()) {
                        guard.snapshot.origin_country = Some(dc.clone());
                        let _ = AppConfigStore::new(&guard.state_dir).save(&guard.snapshot);
                    }
                }
                guard.policy_failed = false;
                guard.session = Some(sess);
                if auto_shield && !guard.snapshot.apps.is_empty() {
                    let launched = relaunch_selected_apps(&mut guard, false);
                    if launched > 0 {
                        if let Some(sess_mut) = guard.session.as_mut() {
                            sess_mut.refresh_local_pre_opened();
                        }
                    }
                }
                guard.state_seq = guard.state_seq.wrapping_add(1);
                return (200, cors_origin, guard.status_json());
            }
            Err(err) => {
                if my_cancel.load(Ordering::Relaxed) {
                    return (409, cors_origin, error_json("Connection superseded"));
                }
                let Ok(mut guard) = shared.lock() else {
                    return (500, cors_origin, "{\"error\":\"Internal state lock\"}\n".into());
                };
                if guard.connect_epoch != my_epoch {
                    return (409, cors_origin, error_json("Connection superseded"));
                }
                guard.connect_in_progress = false;
                if let Err(e) = reconcile_failure(&mut guard) {
                    return (500, cors_origin, error_json(&e));
                }
                guard.state_seq = guard.state_seq.wrapping_add(1);
                return (400, cors_origin, error_json(&err));
            }
        }
    }

    if method == "POST" && matches!(path, "/disconnect" | "/shutdown") {
        guard.connect_cancel.store(true, Ordering::Relaxed);
        guard.connect_epoch = guard.connect_epoch.wrapping_add(1);
        guard.connect_in_progress = true;
        guard.kill_switch_tripped = false;
        let prev_session = guard.session.take();
        guard.disconnecting = true;
        let disconnect_epoch = guard.connect_epoch;
        let preserve_pf = OfflinePolicy::for_state(&guard.snapshot) == OfflinePolicy::Global;
        let keep_split = guard.split_killswitch_active;
        let op_lock = Arc::clone(&guard.connect_op_lock);
        let state_dir = guard.state_dir.clone();
        let home_dir = guard.home_dir.clone();
        guard.state_seq = guard.state_seq.wrapping_add(1);
        drop(guard);

        let _op_guard = op_lock.lock();
        let stop_res = if let Some(sess) = prev_session {
            if preserve_pf { sess.stop_for_lock() } else { sess.stop() }
        } else {
            let stop = if !keep_split && is_tun_helper_tunnel_running() {
                helper_stop_tun_preserving_killswitch()
            } else {
                Ok(())
            };
            stop.and(ShieldedSession::recover_leftovers(&state_dir, &home_dir))
        };
        let Ok(mut guard) = shared.lock() else {
            return (500, cors_origin, "{\"error\":\"Internal state lock\"}\n".into());
        };
        guard.disconnecting = false;
        if guard.connect_epoch == disconnect_epoch {
            guard.connect_in_progress = false;
        }
        let policy = sync_policy(&mut guard);
        if let Err(err) = stop_res.and(policy) {
            return (500, cors_origin, error_json(&err));
        }
        guard.state_seq = guard.state_seq.wrapping_add(1);
        return (200, cors_origin, guard.status_json());
    }

    if method == "POST" && matches!(path, "/killswitch/disarm" | "/killswitch/lock") {
        let enable = path == "/killswitch/lock";
        if enable && guard.snapshot.mode == RoutingMode::SplitPerApp && guard.snapshot.apps.is_empty() {
            return (400, cors_origin, error_json("Select at least one Split app first"));
        }
        let settings = if enable { r#"{"killSwitch":true}"# } else { r#"{"killSwitch":false}"# };
        let (status, response) = dispatch(&mut guard, "POST", "/settings", settings);
        return (status, cors_origin, response);
    }

    if matches!((method, path), ("POST", "/launch") | ("POST", "/apps/relaunch")) {
        let Ok(json) = parse_json(body) else {
            return (400, cors_origin, error_json("Invalid JSON"));
        };
        let raw_target = json.get("target").and_then(|v| v.as_str()).unwrap_or("browser").to_string();
        if crate::browser_only() && !matches!(raw_target.as_str(), "browser" | "chrome" | "firefox") {
            return (403, cors_origin, error_json("Only browser launches are supported"));
        }
        let clean_profile = matches!(
            json.get("cleanProfile"),
            Some(perroute_core::json_mini::JsonValue::Bool(true))
        );
        let force_relaunch = path == "/apps/relaunch"
            || matches!(json.get("relaunch"), Some(perroute_core::json_mini::JsonValue::Bool(true)));
        let Some(session_geo) = guard.session.as_ref().map(|s| s.geo.clone()) else {
            return (409, cors_origin, error_json("Connect before launching a shielded app"));
        };
        let snapshot = guard.snapshot.clone();
        let state_dir = guard.state_dir.clone();
        let home_dir = guard.home_dir.clone();
        let resolved_target = resolve_launch_target_with_apps(&raw_target, &snapshot.apps, &home_dir);
        let Some(target_path) = resolved_target else {
            return (
                404,
                cors_origin,
                error_json(&format!("No supported browser/app found for target '{raw_target}'")),
            );
        };
        let geo = infer_geo_for_app_target(&snapshot, &session_geo, &target_path, &raw_target);
        let is_browser_alias = matches!(
            raw_target.trim().to_ascii_lowercase().as_str(),
            "browser" | "chrome" | "firefox"
        );
        let spec = if clean_profile {
            let is_ff = matches!(
                crate::launcher::classify_app(&resolve_executable(&target_path)),
                AppKind::Firefox
            );
            let clean_dir = state_dir.join(if is_ff {
                "clean-firefox-profile"
            } else {
                "clean-browser-profile"
            });
            let _ = std::fs::create_dir_all(&clean_dir);
            build_launch_spec_with_proxy_flags(
                &target_path,
                &[],
                &geo,
                snapshot.socks_port,
                snapshot.http_port,
                Some(&clean_dir),
                true,
            )
        } else if snapshot.tun_enabled || is_browser_alias || is_browser_bundle_path(&target_path) {
            build_relaunch_spec(&target_path, &geo)
        } else {
            build_launch_spec_with_proxy_flags(
                &target_path,
                &[],
                &geo,
                snapshot.socks_port,
                snapshot.http_port,
                None,
                false,
            )
        };
        drop(guard);

        if force_relaunch && !clean_profile {
            stop_pre_opened(&spec.executable);
            patch_chromium_default_profile_geo(&spec.executable, &geo, &home_dir);
        }
        match spawn_shielded_verified(&spec) {
            Ok(pid) => {
                if let Ok(mut guard) = shared.lock() {
                    if let Some(sess) = guard.session.as_mut() {
                        if let Some(name) = spec.executable.file_name().and_then(|s| s.to_str()) {
                            if !sess.relaunched_apps.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                                sess.relaunched_apps.push(name.to_string());
                            }
                        }
                        if force_relaunch && !clean_profile {
                            sess.refresh_local_pre_opened();
                        }
                    }
                    guard.state_seq = guard.state_seq.wrapping_add(1);
                }
                return (
                    200,
                    cors_origin,
                    JsonValue::obj(vec![
                        ("ok", JsonValue::Bool(true)),
                        ("pid", JsonValue::Number(pid as i64)),
                        ("target", JsonValue::Str(spec.executable.display().to_string())),
                        ("relaunched", JsonValue::Bool(force_relaunch && !clean_profile)),
                    ])
                    .to_pretty_string(),
                );
            }
            Err(e) => return (400, cors_origin, error_json(&e)),
        }
    }

    if (method, path) == ("GET", "/apps/discover") {
        let apps = guard.snapshot.apps.clone();
        let home_dir = guard.home_dir.clone();
        drop(guard);

        let items: Vec<JsonValue> = discover_installed_apps(&apps, &home_dir)
            .into_iter()
            .map(|app| {
                JsonValue::obj(vec![
                    ("displayName", JsonValue::Str(app.display_name)),
                    ("identifier", JsonValue::Str(app.identifier)),
                    ("targetPath", JsonValue::Str(app.target_path)),
                    ("category", JsonValue::Str(app.category.as_str().into())),
                    ("selected", JsonValue::Bool(app.selected)),
                    ("running", JsonValue::Bool(app.running)),
                ])
            })
            .collect();
        let json_body = JsonValue::obj(vec![
            ("ok", JsonValue::Bool(true)),
            ("apps", JsonValue::Array(items)),
        ])
        .to_pretty_string();
        return (200, cors_origin, json_body);
    }

    if (method, path) == ("POST", "/subscriptions/refresh") {
        if guard.snapshot.subscriptions.is_empty() {
            return (400, cors_origin, error_json("No saved subscriptions to refresh"));
        }
        let target_url = parse_json(body.trim())
            .ok()
            .and_then(|j| j.get("url").and_then(|v| v.as_str()).map(str::to_string))
            .filter(|u| !u.is_empty());
        let via = guard.session.as_ref().map(|s| s.socks_port);
        let subs: Vec<String> = guard
            .snapshot
            .subscriptions
            .iter()
            .filter(|sub_url| {
                if let Some(ref only) = target_url {
                    *sub_url == only
                } else {
                    guard
                        .snapshot
                        .subscription_meta
                        .iter()
                        .find(|m| m.url == **sub_url)
                        .map(|m| m.enabled)
                        .unwrap_or(true)
                }
            })
            .cloned()
            .collect();
        drop(guard);

        let mut fetched_list = Vec::with_capacity(subs.len());
        for sub_url in subs {
            fetched_list.push((sub_url.clone(), fetch_subscription_with_meta(&sub_url, via)));
        }

        let Ok(mut guard) = shared.lock() else {
            return (500, cors_origin, "{\"error\":\"Internal state lock\"}\n".into());
        };
        let mut total_added = 0usize;
        let mut last_err: Option<String> = None;
        for (sub_url, res) in fetched_list {
            match res {
                Ok(fetched) => {
                    total_added += fetched.nodes.len();
                    upsert_subscription_meta(&mut guard.snapshot, &sub_url, &fetched);
                    merge_server_nodes(&mut guard.snapshot.servers, fetched.nodes);
                }
                Err(e) => {
                    mark_subscription_error(&mut guard.snapshot, &sub_url, &e);
                    last_err = Some(e);
                }
            }
        }
        if total_added == 0 {
            let _ = AppConfigStore::new(&guard.state_dir).save(&guard.snapshot);
            return (
                400,
                cors_origin,
                error_json(last_err.as_deref().unwrap_or("No active subscriptions matched")),
            );
        }
        if guard.snapshot.main_server_id.is_none() {
            guard.snapshot.main_server_id = guard.snapshot.servers.first().map(|s| s.id.clone());
        }
        if let Err(e) = AppConfigStore::new(&guard.state_dir).save(&guard.snapshot) {
            return (500, cors_origin, error_json(&e));
        }
        return (200, cors_origin, guard.status_json());
    }

    let (status, json_body) = dispatch(&mut guard, method, path, body.trim());
    (status, cors_origin, json_body)
}

/// Gracefully releases all firewall locks, stops running TUN/core processes, and restores host DNS/TZ.
pub fn shutdown_cleanup(shared: &Arc<Mutex<DaemonState>>) {
    let Ok(mut guard) = shared.lock() else {
        let _ = helper_disarm_killswitch();
        return;
    };
    guard.connect_cancel.store(true, Ordering::Relaxed);
    guard.connect_epoch = guard.connect_epoch.wrapping_add(1);
    guard.ping_cancel.store(true, Ordering::Relaxed);
    guard.connect_in_progress = false;
    guard.kill_switch_tripped = false;
    let prev_session = guard.session.take();
    guard.split_killswitch_active = false;
    guard.last_split_ks_cfg = None;
    let op_lock = Arc::clone(&guard.connect_op_lock);
    let state_dir = guard.state_dir.clone();
    let home_dir = guard.home_dir.clone();
    drop(guard);

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = fs::write(state_dir.join("clean-shutdown.ts"), now_secs.to_string());

    let _op_guard = op_lock.lock();
    let _ = helper_disarm_killswitch();
    if let Some(sess) = prev_session {
        let _ = sess.stop();
    } else {
        if is_tun_helper_ready() {
            let _ = crate::engine::helper_stop_tun();
        }
        let _ = ShieldedSession::recover_leftovers(&state_dir, &home_dir);
    }
}

/// Automatically recovers a stalled or unexpectedly exited VPN session when host internet is up,
/// eliminating silent 1–2 hour session lockups after NAT expiry or macOS sleep/wake.
fn auto_heal_active_session(shared: &Arc<Mutex<DaemonState>>) -> bool {
    let (op_lock, prev_session, snapshot, state_dir, home_dir, explicit_core, mut cached_ips, my_epoch) = {
        let Ok(mut guard) = shared.lock() else {
            return false;
        };
        if guard.connect_in_progress {
            return false;
        }
        let Some(prev) = guard.session.take() else {
            return false;
        };
        guard.connect_in_progress = true;
        guard.state_seq = guard.state_seq.wrapping_add(1);
        (
            Arc::clone(&guard.connect_op_lock),
            prev,
            guard.snapshot.clone(),
            guard.state_dir.clone(),
            guard.home_dir.clone(),
            guard.explicit_core.clone(),
            guard.cached_server_ips.clone(),
            guard.connect_epoch,
        )
    };
    let Ok(_op_guard) = op_lock.lock() else {
        if let Ok(mut guard) = shared.lock() {
            guard.connect_in_progress = false;
        }
        return false;
    };

    let prev_relaunched_apps = prev_session.relaunched_apps.clone();
    let keep_pf = snapshot.mode == RoutingMode::GlobalStrict
        && snapshot.kill_switch
        && is_tun_helper_ready();
    let mut mut_prev = prev_session;
    if keep_pf {
        mut_prev.preserve_killswitch_on_drop = true;
        drop(mut_prev);
    } else {
        let _ = mut_prev.stop();
    }

    if let Some(main) = snapshot.resolve_main() {
        let fresh = resolve_host_endpoints_timeout(&main.server, main.port, 1500);
        if !fresh.is_empty() {
            if keep_pf {
                let _ = helper_arm_killswitch(&fresh, !snapshot.isolate_lan);
            }
            cached_ips.insert(
                main.server.trim().to_string(),
                fresh.into_iter().map(|(ip, _)| ip).collect(),
            );
        }
    }

    let started = ShieldedSession::start_with_cached_ips(
        &snapshot,
        &state_dir,
        &home_dir,
        explicit_core.as_deref(),
        &cached_ips,
    );
    let Ok(mut guard) = shared.lock() else {
        return false;
    };
    if guard.connect_epoch != my_epoch {
        if let Ok(s) = started {
            let _ = s.stop();
        }
        return false;
    }
    guard.connect_in_progress = false;
    match started {
        Ok(mut sess) => {
            sess.relaunched_apps = prev_relaunched_apps;
            sess.refresh_local_pre_opened();
            guard.kill_switch_tripped = false;
            guard.policy_failed = false;
            guard.session = Some(sess);
            guard.state_seq = guard.state_seq.wrapping_add(1);
            true
        }
        Err(_) => {
            let _ = reconcile_failure(&mut guard);
            guard.state_seq = guard.state_seq.wrapping_add(1);
            false
        }
    }
}

fn load_dns_cache(state_dir: &Path) -> BTreeMap<String, Vec<String>> {
    let mut map = BTreeMap::new();
    let Ok(raw) = fs::read_to_string(state_dir.join("dns-cache.json")) else {
        return map;
    };
    let Ok(JsonValue::Object(entries)) = parse_json(&raw) else {
        return map;
    };
    for (host, val) in entries {
        if let JsonValue::Array(items) = val {
            let ips: Vec<String> = items
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .filter(|ip| ip.parse::<std::net::IpAddr>().is_ok())
                .collect();
            if !ips.is_empty() {
                map.insert(host, ips);
            }
        }
    }
    map
}

fn save_dns_cache(state_dir: &Path, cache: &BTreeMap<String, Vec<String>>) {
    let obj = JsonValue::obj(
        cache
            .iter()
            .map(|(k, ips)| {
                (
                    k.as_str(),
                    JsonValue::Array(ips.iter().cloned().map(JsonValue::Str).collect()),
                )
            })
            .collect(),
    );
    let _ = fs::write(state_dir.join("dns-cache.json"), obj.to_pretty_string());
}

fn server_endpoints(host: &str, port: u16, cache: &BTreeMap<String, Vec<String>>) -> Vec<(String, u16)> {
    let host = host.trim();
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return vec![(ip.to_string(), port)];
    }
    cache.get(host).into_iter().flatten().map(|ip| (ip.clone(), port)).collect()
}

fn cache_host_ips(state: &mut DaemonState, host: &str, port: u16, force_refresh: bool) -> Vec<(String, u16)> {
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
    if !force_refresh {
        if let Some(existing) = state.cached_server_ips.get(trimmed).filter(|v| !v.is_empty()) {
            return existing.iter().map(|ip| (ip.clone(), port)).collect();
        }
    }
    if !is_killswitch_pf_active() {
        let resolved = resolve_host_endpoints_timeout(trimmed, port, 1800);
        if !resolved.is_empty() {
            let ips: Vec<String> = resolved.iter().map(|(ip, _)| ip.clone()).collect();
            if state.cached_server_ips.get(trimmed) != Some(&ips) {
                state.cached_server_ips.insert(trimmed.to_string(), ips);
                save_dns_cache(&state.state_dir, &state.cached_server_ips);
            }
            return resolved;
        }
    }
    state
        .cached_server_ips
        .get(trimmed)
        .map(|ips| ips.iter().map(|ip| (ip.clone(), port)).collect())
        .unwrap_or_default()
}

fn reconcile_failure(state: &mut DaemonState) -> Result<(), String> {
    sync_policy(state)?;
    state.kill_switch_tripped = !crate::browser_only()
        && OfflinePolicy::for_state(&state.snapshot) != OfflinePolicy::Direct;
    Ok(())
}

// All callers hold the state mutex. Connect/disconnect own the helper while
// connect_in_progress is set and reconcile after their final epoch check.
fn sync_policy(state: &mut DaemonState) -> Result<(), String> {
    if crate::browser_only() || state.connect_in_progress || !cfg!(target_os = "macos") {
        return Ok(());
    }
    let result = apply_policy(state);
    if result.is_err() && OfflinePolicy::for_state(&state.snapshot) != OfflinePolicy::Global
        && state.session.is_none() && is_killswitch_pf_active()
    {
        // A failed transition to Split must never strand unrelated apps behind Global PF.
        if helper_disarm_killswitch().is_err() {
            eprintln!("Could not release the previous Global firewall");
        }
    }
    state.policy_failed = result.is_err();
    if state.policy_failed || OfflinePolicy::for_state(&state.snapshot) == OfflinePolicy::Direct {
        state.kill_switch_tripped = false;
    }
    if state.policy_failed {
        eprintln!("Could not apply Egress network policy");
    }
    result
}

fn apply_policy(state: &mut DaemonState) -> Result<(), String> {
    let snapshot = &state.snapshot;
    if let Some(sess) = state.session.as_mut() {
        sess.kill_switch = snapshot.kill_switch;
        sess.isolate_lan = snapshot.isolate_lan;
        return if sess.kill_switch && sess.mode == RoutingMode::GlobalStrict {
            if sess.upstream_endpoints.is_empty() {
                return Err("Cannot arm firewall without a resolved server endpoint".into());
            }
            helper_arm_killswitch(&sess.upstream_endpoints, !sess.isolate_lan)
        } else {
            helper_disarm_killswitch()
        };
    }

    let policy = OfflinePolicy::for_state(snapshot);
    if policy != OfflinePolicy::Direct && !cfg!(test) && !is_tun_helper_ready() {
        return Err("Authorize the macOS network helper to enable Kill Switch".into());
    }
    if policy == OfflinePolicy::Split {
        if !cfg!(test) && !is_core_available(TunnelEngine::SingBox, state.explicit_core.as_deref()) {
            return Err("Split Kill Switch requires sing-box".into());
        }
        let dns = if cfg!(test) { None } else { detect_macos_primary_dns_ip() };
        let config = perroute_core::config::generate_split_killswitch_sing_box_with_dns(
            &snapshot.apps, snapshot.socks_port, snapshot.http_port, snapshot.isolate_lan, dns.as_deref(),
        );
        let live = state.split_killswitch_active && (cfg!(test) || is_tun_helper_tunnel_running());
        if !live || state.last_split_ks_cfg.as_ref() != Some(&config) {
            state.split_killswitch_active = false;
            if !cfg!(test) {
                let path = state.state_dir.join("active-config.json");
                crate::engine::write_atomic(&path, &config)?;
                start_split_killswitch_tun(&path, &state.state_dir.join("core.log"), snapshot.socks_port)?;
            }
            state.last_split_ks_cfg = Some(config);
            state.split_killswitch_active = true;
        }
        return helper_disarm_killswitch();
    }

    if policy == OfflinePolicy::Global {
        if !cfg!(test) && !is_killswitch_pf_active() {
            if let Some(main) = snapshot.resolve_main().cloned() {
                cache_host_ips(state, &main.server, main.port, false);
            }
        }
        helper_arm_killswitch(&[], false)?;
    }
    if state.split_killswitch_active || (!cfg!(test) && is_tun_helper_tunnel_running()) {
        if !cfg!(test) {
            helper_stop_tun_preserving_killswitch()?;
        }
        state.split_killswitch_active = false;
        state.last_split_ks_cfg = None;
    }
    if policy == OfflinePolicy::Direct {
        helper_disarm_killswitch()?;
    }
    Ok(())
}

fn dispatch(state: &mut DaemonState, method: &str, path: &str, body: &str) -> (u16, String) {
    match (method, path) {
        ("GET", "/status") => (200, state.status_json()),
        ("POST", "/leak-audit") => {
            if let Some(sess) = state.session.as_mut() {
                sess.re_audit();
                (200, state.status_json())
            } else {
                (409, error_json("Not connected"))
            }
        }
        ("POST", "/servers/import") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let from_direct_links = json.get("links").is_some();
            let added = if let Some(links) = json.get("links").and_then(|v| v.as_str()) {
                let mut list = parse_share_links(links);
                let via = state.session.as_ref().map(|s| s.socks_port);
                for line in links.lines().map(str::trim) {
                    if line.starts_with("ssconf://") {
                        if let Ok(extra) = fetch_subscription(line, via) {
                            list.extend(extra);
                        }
                    }
                }
                if list.is_empty() {
                    return (
                        400,
                        error_json("No valid proxy links found (supported: vless://, vmess://, trojan://, ss://, ssconf://, socks5://)"),
                    );
                }
                list
            } else if let Some(sub_url) = json.get("subscriptionUrl").and_then(|v| v.as_str()) {
                let via = state.session.as_ref().map(|s| s.socks_port);
                match fetch_subscription_with_meta(sub_url, via) {
                    Ok(fetched) => {
                        if !state.snapshot.subscriptions.iter().any(|s| s == sub_url) {
                            state.snapshot.subscriptions.push(sub_url.to_string());
                        }
                        upsert_subscription_meta(&mut state.snapshot, sub_url, &fetched);
                        fetched.nodes
                    }
                    Err(e) => return (400, error_json(&e)),
                }
            } else {
                return (400, error_json("Provide 'links' or 'subscriptionUrl'"));
            };

            let first_imported_id = added.first().map(|n| n.id.clone());
            let count = added.len();
            merge_server_nodes(&mut state.snapshot.servers, added);
            if from_direct_links {
                if let Some(fid) = first_imported_id {
                    state.snapshot.main_server_id = Some(fid);
                }
            } else if state.snapshot.main_server_id.is_none() {
                state.snapshot.main_server_id = state.snapshot.servers.first().map(|s| s.id.clone());
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            (
                200,
                JsonValue::obj(vec![
                    ("ok", JsonValue::Bool(true)),
                    ("imported", JsonValue::Number(count as i64)),
                ])
                .to_pretty_string(),
            )
        }
        ("POST", "/apps") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let Some(id) = json.get("identifier").and_then(|v| v.as_str()) else {
                return (400, error_json("Missing 'identifier'"));
            };
            let name = json
                .get("displayName")
                .and_then(|v| v.as_str())
                .unwrap_or(id);
            let id = id.trim();
            if id.is_empty() || id.len() > 4096 || id.chars().any(char::is_control) {
                return (400, error_json("Invalid app identifier"));
            }
            let server_id = json.get("serverId").and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_string);
            if server_id.as_ref().is_some_and(|id| !state.snapshot.servers.iter().any(|s| &s.id == id)) {
                return (400, error_json("Unknown server for this app"));
            }
            if let Some(existing) = state.snapshot.apps.iter_mut().find(|a| a.identifier.eq_ignore_ascii_case(id)) {
                existing.display_name = name.to_string();
                existing.server_id = server_id;
            } else {
                state.snapshot.apps.push(AppTarget {
                    display_name: name.to_string(),
                    identifier: id.to_string(),
                    server_id,
                });
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            refresh_live_shell_shield(state, false);
            if let Err(e) = sync_policy(state) {
                return (500, error_json(&e));
            }
            (200, state.status_json())
        }
        ("POST", "/apps/relaunch-selected") => {
            if state.session.is_none() {
                return (409, error_json("Connect before launching shielded apps"));
            }
            let launched = relaunch_selected_apps(state, true);
            if let Some(sess) = state.session.as_mut() {
                if launched > 0 {
                    sess.re_audit();
                }
            }
            (
                200,
                JsonValue::obj(vec![
                    ("ok", JsonValue::Bool(true)),
                    ("launched", JsonValue::Number(launched as i64)),
                ])
                .to_pretty_string(),
            )
        }
        ("POST", "/apps/remove") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let Some(id) = json.get("identifier").and_then(|v| v.as_str()) else {
                return (400, error_json("Missing 'identifier'"));
            };
            state.snapshot.apps.retain(|a| !a.identifier.eq_ignore_ascii_case(id));
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            refresh_live_shell_shield(state, false);
            if let Err(e) = sync_policy(state) {
                return (500, error_json(&e));
            }
            (200, state.status_json())
        }
        ("POST", "/mode") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let Some(m) = json.get("mode").and_then(|v| v.as_str()) else {
                return (400, error_json("Missing 'mode' ('split' or 'global')"));
            };
            state.snapshot.mode = if m == "global" {
                RoutingMode::GlobalStrict
            } else {
                RoutingMode::SplitPerApp
            };
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            refresh_live_shell_shield(state, false);
            if let Err(e) = sync_policy(state) {
                return (500, error_json(&e));
            }
            (200, state.status_json())
        }
        ("POST", "/settings") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            if let Some(m) = json.get("mode").and_then(|v| v.as_str()) {
                state.snapshot.mode = if m == "global" {
                    RoutingMode::GlobalStrict
                } else {
                    RoutingMode::SplitPerApp
                };
            }
            if let Some(e) = json.get("engine").and_then(|v| v.as_str()) {
                state.snapshot.engine = if e == "sing-box" {
                    TunnelEngine::SingBox
                } else {
                    TunnelEngine::Xray
                };
            }
            if let Some(JsonValue::Bool(v)) = json.get("tunEnabled") {
                state.snapshot.tun_enabled = *v;
                if *v {
                    state.snapshot.engine = TunnelEngine::SingBox;
                }
            }
            if let Some(JsonValue::Bool(v)) = json.get("autoShieldApps") {
                state.snapshot.auto_shield_apps = *v;
            }
            if let Some(JsonValue::Bool(v)) = json.get("blackholeIpv6") {
                state.snapshot.blackhole_ipv6 = *v;
            }
            if let Some(JsonValue::Bool(v)) = json.get("blockQuic") {
                state.snapshot.block_quic = *v;
            }
            if let Some(JsonValue::Bool(v)) = json.get("killSwitch") {
                state.snapshot.kill_switch = *v;
                if !*v {
                    state.kill_switch_tripped = false;
                }
            }
            if let Some(JsonValue::Bool(v)) = json.get("isolateLan") {
                state.snapshot.isolate_lan = *v;
            }
            if let Some(p) = json.get("socksPort").and_then(|v| v.as_i64()).and_then(|n| u16::try_from(n).ok()) {
                state.snapshot.socks_port = p;
            }
            if let Some(p) = json.get("httpPort").and_then(|v| v.as_i64()).and_then(|n| u16::try_from(n).ok()) {
                state.snapshot.http_port = p;
            }
            if let Some(chain) = json.get("chainExitId") {
                let next_chain = chain.as_str().filter(|s| !s.is_empty()).map(str::to_string);
                if let Some(ref cid) = next_chain {
                    if !state.snapshot.servers.iter().any(|s| &s.id == cid) {
                        return (404, error_json("Unknown chainExitId server"));
                    }
                    if state.snapshot.resolve_main().map(|s| s.id.as_str()) == Some(cid.as_str()) {
                        return (400, error_json("Chain exit server must differ from the main server"));
                    }
                }
                state.snapshot.chain_exit_id = next_chain;
            }
            if let Some(cc) = json.get("countryOverride") {
                let raw = cc.as_str().unwrap_or("").trim().to_ascii_uppercase();
                state.snapshot.country_override = if raw.is_empty() {
                    None
                } else if raw == "US-WEST" {
                    Some("US".into())
                } else {
                    Some(raw)
                };
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            if let Err(e) = sync_policy(state) {
                return (500, error_json(&e));
            }
            (200, state.status_json())
        }
        ("POST", "/servers/select") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let Some(id) = json.get("id").and_then(|v| v.as_str()) else {
                return (400, error_json("Missing 'id'"));
            };
            if !state.snapshot.servers.iter().any(|s| s.id == id) {
                return (404, error_json("Unknown server id"));
            }
            state.snapshot.main_server_id = Some(id.to_string());
            if state.snapshot.chain_exit_id.as_deref() == Some(id) {
                state.snapshot.chain_exit_id = None;
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            if let Some(main) = state.snapshot.resolve_main().cloned() {
                let _ = cache_host_ips(state, &main.server, main.port, false);
            }
            (200, state.status_json())
        }
        ("POST", "/servers/ping") => {
            let req = parse_json(body).ok();
            let filter_id = req
                .as_ref()
                .and_then(|j| j.get("id"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let select_fastest = req
                .as_ref()
                .and_then(|j| j.get("selectFastest"))
                .is_some_and(|v| matches!(v, JsonValue::Bool(true)));

            let targets: Vec<_> = state
                .snapshot
                .servers
                .iter()
                .filter(|s| filter_id.as_ref().is_none_or(|id| &s.id == id))
                .cloned()
                .collect();

            let results = ping_proxy_nodes_real_delay(
                &targets,
                &state.state_dir,
                state.explicit_core.as_deref(),
                5000,
            );
            apply_ping_results(state, results, select_fastest, filter_id.as_deref());
            (200, state.status_json())
        }
        ("POST", "/subscriptions/refresh") => {
            if state.snapshot.subscriptions.is_empty() {
                return (400, error_json("No saved subscriptions to refresh"));
            }
            let target_url = parse_json(body)
                .ok()
                .and_then(|j| j.get("url").and_then(|v| v.as_str()).map(str::to_string))
                .filter(|u| !u.is_empty());
            let via = state.session.as_ref().map(|s| s.socks_port);
            let mut total_added = 0usize;
            let mut last_err: Option<String> = None;
            let subs = state.snapshot.subscriptions.clone();
            for sub_url in subs {
                if let Some(ref only) = target_url {
                    if &sub_url != only {
                        continue;
                    }
                } else {
                    let is_enabled = state
                        .snapshot
                        .subscription_meta
                        .iter()
                        .find(|m| m.url == sub_url)
                        .map(|m| m.enabled)
                        .unwrap_or(true);
                    if !is_enabled {
                        continue;
                    }
                }
                match fetch_subscription_with_meta(&sub_url, via) {
                    Ok(fetched) => {
                        total_added += fetched.nodes.len();
                        upsert_subscription_meta(&mut state.snapshot, &sub_url, &fetched);
                        merge_server_nodes(&mut state.snapshot.servers, fetched.nodes);
                    }
                    Err(e) => {
                        mark_subscription_error(&mut state.snapshot, &sub_url, &e);
                        last_err = Some(e);
                    }
                }
            }
            if total_added == 0 {
                let _ = AppConfigStore::new(&state.state_dir).save(&state.snapshot);
                return (
                    400,
                    error_json(last_err.as_deref().unwrap_or("No active subscriptions matched")),
                );
            }
            if state.snapshot.main_server_id.is_none() {
                state.snapshot.main_server_id = state.snapshot.servers.first().map(|s| s.id.clone());
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            if let Some(main) = state.snapshot.resolve_main().cloned() {
                let _ = cache_host_ips(state, &main.server, main.port, false);
            }
            (200, state.status_json())
        }
        ("POST", "/subscriptions/update") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let Some(old_url) = json.get("url").and_then(|v| v.as_str()).map(str::trim).filter(|u| !u.is_empty()) else {
                return (400, error_json("Missing 'url'"));
            };
            let target_url = json
                .get("newUrl")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .unwrap_or(old_url);

            if !state.snapshot.subscriptions.iter().any(|u| u == old_url) {
                return (404, error_json("Subscription not found"));
            }
            if target_url != old_url {
                for u in &mut state.snapshot.subscriptions {
                    if u == old_url {
                        *u = target_url.to_string();
                    }
                }
                for s in &mut state.snapshot.servers {
                    if s.param("sub_url") == Some(old_url) {
                        s.params.insert("sub_url".to_string(), target_url.to_string());
                    }
                }
            }
            let pos = ensure_sub_meta_entry(&mut state.snapshot, old_url);
            let meta = &mut state.snapshot.subscription_meta[pos];
            meta.url = target_url.to_string();
            if let Some(name_val) = json.get("name").and_then(|v| v.as_str()) {
                let clean = name_val.trim();
                meta.name = if clean.is_empty() { None } else { Some(clean.to_string()) };
            }
            if let Some(JsonValue::Bool(v)) = json.get("enabled") {
                meta.enabled = *v;
            }
            if let Some(JsonValue::Bool(v)) = json.get("autoUpdate") {
                meta.auto_update = *v;
            }
            if let Some(h) = json.get("updateIntervalHours").and_then(|v| v.as_i64()).and_then(|n| u32::try_from(n).ok()) {
                meta.update_interval_hours = if h > 0 { Some(h) } else { None };
            }

            let do_refresh = target_url != old_url
                || matches!(json.get("refresh"), Some(JsonValue::Bool(true)));
            if do_refresh {
                let via = state.session.as_ref().map(|s| s.socks_port);
                match fetch_subscription_with_meta(target_url, via) {
                    Ok(fetched) => {
                        upsert_subscription_meta(&mut state.snapshot, target_url, &fetched);
                        merge_server_nodes(&mut state.snapshot.servers, fetched.nodes);
                    }
                    Err(e) => {
                        mark_subscription_error(&mut state.snapshot, target_url, &e);
                        let _ = AppConfigStore::new(&state.state_dir).save(&state.snapshot);
                        return (400, error_json(&e));
                    }
                }
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            if let Some(main) = state.snapshot.resolve_main().cloned() {
                let _ = cache_host_ips(state, &main.server, main.port, false);
            }
            (200, state.status_json())
        }
        ("POST", "/subscriptions/remove") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let Some(url) = json.get("url").and_then(|v| v.as_str()).map(str::trim).filter(|u| !u.is_empty()) else {
                return (400, error_json("Missing 'url'"));
            };
            let remove_servers = !matches!(json.get("removeServers"), Some(JsonValue::Bool(false)));
            state.snapshot.subscriptions.retain(|u| u != url);
            state.snapshot.subscription_meta.retain(|m| m.url != url);
            if remove_servers {
                state.snapshot.servers.retain(|s| s.param("sub_url") != Some(url));
                if state
                    .snapshot
                    .main_server_id
                    .as_deref()
                    .is_some_and(|mid| !state.snapshot.servers.iter().any(|s| s.id == mid))
                {
                    state.snapshot.main_server_id = state.snapshot.servers.first().map(|s| s.id.clone());
                }
                if state
                    .snapshot
                    .chain_exit_id
                    .as_deref()
                    .is_some_and(|cid| !state.snapshot.servers.iter().any(|s| s.id == cid))
                {
                    state.snapshot.chain_exit_id = None;
                }
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            if let Some(main) = state.snapshot.resolve_main().cloned() {
                let _ = cache_host_ips(state, &main.server, main.port, false);
            }
            (200, state.status_json())
        }
        ("POST", "/servers/remove") => {
            let Ok(json) = parse_json(body) else {
                return (400, error_json("Invalid JSON"));
            };
            let Some(id) = json.get("id").and_then(|v| v.as_str()) else {
                return (400, error_json("Missing 'id'"));
            };
            state.snapshot.servers.retain(|s| s.id != id);
            if state.snapshot.main_server_id.as_deref() == Some(id) {
                state.snapshot.main_server_id = state.snapshot.servers.first().map(|s| s.id.clone());
            }
            if state.snapshot.chain_exit_id.as_deref() == Some(id) {
                state.snapshot.chain_exit_id = None;
            }
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            if let Some(main) = state.snapshot.resolve_main().cloned() {
                let _ = cache_host_ips(state, &main.server, main.port, false);
            }
            (200, state.status_json())
        }
        ("POST", "/tun/install-helper") => {
            let Ok(cli_exe) = std::env::current_exe() else {
                return (500, error_json("Cannot locate perroute-cli executable"));
            };
            let sb_exe = match resolve_core_binary(TunnelEngine::SingBox, state.explicit_core.as_deref()) {
                Ok(p) => p,
                Err(e) => return (400, error_json(&e)),
            };
            match install_macos_tun_helper(&cli_exe, &sb_exe) {
                Ok(()) => {
                    if let Err(e) = sync_policy(state) {
                        return (500, error_json(&e));
                    }
                    (200, state.status_json())
                }
                Err(e) => (400, error_json(&e)),
            }
        }
        ("POST", "/settings/reset") => {
            let def = AppStateSnapshot::default();
            state.snapshot.mode = def.mode;
            state.snapshot.engine = if is_core_available(TunnelEngine::SingBox, state.explicit_core.as_deref()) {
                TunnelEngine::SingBox
            } else {
                def.engine
            };
            state.snapshot.tun_enabled = false;
            state.snapshot.blackhole_ipv6 = def.blackhole_ipv6;
            state.snapshot.block_quic = def.block_quic;
            state.snapshot.kill_switch = def.kill_switch;
            state.snapshot.isolate_lan = def.isolate_lan;
            state.snapshot.auto_shield_apps = def.auto_shield_apps;
            state.snapshot.socks_port = def.socks_port;
            state.snapshot.http_port = def.http_port;
            state.snapshot.chain_exit_id = None;
            state.snapshot.country_override = None;
            if let Err(e) = AppConfigStore::new(&state.state_dir).save(&state.snapshot) {
                return (500, error_json(&e));
            }
            if let Err(e) = sync_policy(state) {
                return (500, error_json(&e));
            }
            (200, state.status_json())
        }
        ("POST", "/browser/install-host") => {
            let chrome_id = parse_json(body)
                .ok()
                .and_then(|j| j.get("chromeExtensionId").and_then(|v| v.as_str()).map(str::to_string));
            let Ok(exe) = std::env::current_exe() else {
                return (500, error_json("Cannot locate perroute-cli executable"));
            };
            match install_browser_native_hosts(
                &state.state_dir,
                &state.home_dir,
                &exe,
                chrome_id.as_deref(),
            ) {
                Ok(paths) => (
                    200,
                    JsonValue::obj(vec![
                        ("ok", JsonValue::Bool(true)),
                        (
                            "paths",
                            JsonValue::Array(
                                paths
                                    .into_iter()
                                    .map(|p| JsonValue::Str(p.to_string_lossy().into_owned()))
                                    .collect(),
                            ),
                        ),
                    ])
                    .to_pretty_string(),
                ),
                Err(e) => (500, error_json(&e)),
            }
        }
        _ => (404, error_json("Unknown route")),
    }
}

fn generate_session_token(state_dir: &PathBuf) -> Result<String, String> {
    let path = state_dir.join("control-token");
    if let Ok(existing) = fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if trimmed.starts_with("pr_") && trimmed.len() >= 16 {
            return Ok(trimmed.to_string());
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let raw = nanos ^ (pid << 64) ^ 0x9e3779b97f4a7c15_u128;
    let token = format!("pr_{raw:032x}");
    fs::write(&path, &token).map_err(|e| format!("Failed writing control token: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(token)
}

fn is_browser_bundle_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("chrome")
        || lower.contains("brave")
        || lower.contains("edge")
        || lower.contains("firefox")
        || lower.contains("chromium")
        || lower.contains("vivaldi")
        || lower.contains("opera")
        || lower.contains("/arc.app")
        || lower.contains("/zen.app")
}

fn infer_country_code_from_server_name(name: &str) -> Option<&'static str> {
    let bytes = name.as_bytes();
    // Flag emoji regional indicators (U+1F1E6..U+1F1FF)
    let mut chars = name.chars();
    while let Some(c1) = chars.next() {
        let u1 = c1 as u32;
        if (0x1F1E6..=0x1F1FF).contains(&u1) {
            if let Some(c2) = chars.next() {
                let u2 = c2 as u32;
                if (0x1F1E6..=0x1F1FF).contains(&u2) {
                    let a = ((u1 - 0x1F1E6) as u8 + b'A') as char;
                    let b = ((u2 - 0x1F1E6) as u8 + b'A') as char;
                    let code: &'static str = match [a, b] {
                        ['G', 'B'] | ['U', 'K'] => "GB",
                        ['T', 'R'] => "TR",
                        ['D', 'E'] => "DE",
                        ['N', 'L'] => "NL",
                        ['F', 'R'] => "FR",
                        ['U', 'S'] => "US",
                        ['P', 'L'] => "PL",
                        ['A', 'T'] => "AT",
                        ['C', 'H'] => "CH",
                        ['S', 'E'] => "SE",
                        ['F', 'I'] => "FI",
                        ['A', 'E'] => "AE",
                        ['I', 'T'] => "IT",
                        ['E', 'S'] => "ES",
                        ['C', 'A'] => "CA",
                        ['J', 'P'] => "JP",
                        ['S', 'G'] => "SG",
                        _ => "",
                    };
                    if !code.is_empty() {
                        return Some(code);
                    }
                }
            }
        }
    }
    let _ = bytes;
    let lower = name.to_ascii_lowercase();
    for (cc, kws) in [
        ("GB", &["united kingdom", "england", "london", "lhr", "britain"][..]),
        ("TR", &["turkey", "turkiye", "istanbul", "ist", "ankara"][..]),
        ("DE", &["germany", "frankfurt", "berlin", "hetzner", "falkenstein"][..]),
        ("NL", &["netherlands", "amsterdam", "holland"][..]),
        ("FR", &["france", "paris", "marseille"][..]),
        ("US", &["united states", "usa", "new york", "los angeles", "dallas"][..]),
        ("PL", &["poland", "warsaw", "waw"][..]),
        ("AT", &["austria", "vienna"][..]),
        ("CH", &["switzerland", "zurich", "geneva"][..]),
        ("AE", &["uae", "dubai", "emirates"][..]),
        ("FI", &["finland", "helsinki"][..]),
        ("SE", &["sweden", "stockholm"][..]),
        ("IT", &["italy", "milan", "rome"][..]),
    ] {
        if kws.iter().any(|kw| lower.contains(kw)) {
            return Some(cc);
        }
    }
    None
}

fn infer_geo_for_app_target(
    snapshot: &AppStateSnapshot,
    fallback_geo: &GeoProfile,
    target_path: &str,
    raw_target: &str,
) -> GeoProfile {
    let target_stem = Path::new(target_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let raw_lower = raw_target.trim().to_ascii_lowercase();
    let matched = snapshot.apps.iter().find(|a| {
        let id_l = a.identifier.trim().to_ascii_lowercase();
        let name_l = a.display_name.trim().to_ascii_lowercase();
        id_l == raw_lower || name_l == raw_lower || id_l == target_stem || name_l == target_stem
    });
    if let Some(sid) = matched.and_then(|a| a.server_id.as_deref()) {
        if snapshot.main_server_id.as_deref() != Some(sid) {
            if let Some(srv) = snapshot.servers.iter().find(|s| s.id == sid) {
                if let Some(cc) = infer_country_code_from_server_name(&srv.name)
                    .or_else(|| infer_country_code_from_server_name(&srv.server))
                {
                    return resolve_geo(Some(cc), None);
                }
            }
        }
    }
    fallback_geo.clone()
}

fn resolve_launch_target_with_apps(raw: &str, apps: &[AppTarget], home_dir: &Path) -> Option<String> {
    if let Some(found) = resolve_launch_target(raw) {
        if Path::new(&found).exists() {
            return Some(found);
        }
        let q = raw.trim().to_ascii_lowercase();
        let installed = discover_installed_apps(apps, home_dir);
        if let Some(app) = installed.into_iter().find(|a| {
            a.target_path.eq_ignore_ascii_case(raw.trim())
                || a.identifier.eq_ignore_ascii_case(raw.trim())
                || a.display_name.trim().to_ascii_lowercase() == q
        }) {
            if !app.target_path.is_empty() {
                return Some(app.target_path);
            }
        }
        return Some(found);
    }
    None
}

fn resolve_launch_target(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    let candidates: &[&str] = match lower.as_str() {
        "browser" | "chrome" => {
            #[cfg(target_os = "macos")]
            {
                &[
                    "/Applications/Google Chrome.app",
                    "/Applications/Brave Browser.app",
                    "/Applications/Microsoft Edge.app",
                    "/Applications/Chromium.app",
                ]
            }
            #[cfg(target_os = "windows")]
            {
                &[
                    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                    r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
                    r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
                    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                ]
            }
            #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
            {
                return Some("google-chrome".to_string());
            }
        }
        "firefox" => {
            #[cfg(target_os = "macos")]
            {
                &["/Applications/Firefox.app"]
            }
            #[cfg(target_os = "windows")]
            {
                &[
                    r"C:\Program Files\Mozilla Firefox\firefox.exe",
                    r"C:\Program Files (x86)\Mozilla Firefox\firefox.exe",
                ]
            }
            #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
            {
                return Some("firefox".to_string());
            }
        }
        _ => return Some(raw.to_string()),
    };
    for p in candidates {
        if std::path::Path::new(p).exists() {
            return Some((*p).to_string());
        }
    }
    None
}

fn ensure_sub_meta_entry(snapshot: &mut AppStateSnapshot, sub_url: &str) -> usize {
    if let Some(pos) = snapshot.subscription_meta.iter().position(|m| m.url == sub_url) {
        pos
    } else {
        snapshot.subscription_meta.push(SubscriptionMeta::from_url(sub_url));
        snapshot.subscription_meta.len() - 1
    }
}

fn upsert_subscription_meta(snapshot: &mut AppStateSnapshot, sub_url: &str, fetched: &FetchedSubscription) {
    let pos = ensure_sub_meta_entry(snapshot, sub_url);
    let meta = &mut snapshot.subscription_meta[pos];
    if meta.name.is_none() {
        meta.name = fetched.headers.title.clone();
    }
    if fetched.headers.upload_bytes.is_some() {
        meta.upload_bytes = fetched.headers.upload_bytes;
    }
    if fetched.headers.download_bytes.is_some() {
        meta.download_bytes = fetched.headers.download_bytes;
    }
    if fetched.headers.total_bytes.is_some() {
        meta.total_bytes = fetched.headers.total_bytes;
    }
    if fetched.headers.expire_at.is_some() {
        meta.expire_at = fetched.headers.expire_at;
    }
    if fetched.headers.update_interval_hours.is_some() {
        meta.update_interval_hours = fetched.headers.update_interval_hours;
    }
    if fetched.headers.support_url.is_some() {
        meta.support_url = fetched.headers.support_url.clone();
    }
    if fetched.headers.web_page_url.is_some() {
        meta.web_page_url = fetched.headers.web_page_url.clone();
    }
    meta.node_count = fetched.nodes.len();
    meta.updated_at = Some(fetched.fetched_at);
    meta.last_error = None;
}

fn mark_subscription_error(snapshot: &mut AppStateSnapshot, sub_url: &str, err: &str) {
    let pos = ensure_sub_meta_entry(snapshot, sub_url);
    snapshot.subscription_meta[pos].last_error = Some(err.to_string());
}

fn merge_server_nodes(target: &mut Vec<perroute_core::model::ProxyNode>, nodes: Vec<perroute_core::model::ProxyNode>) {
    for node in nodes {
        if let Some(existing) = target.iter_mut().find(|s| s.id == node.id) {
            *existing = node;
        } else {
            target.push(node);
        }
    }
}

fn apply_ping_results(
    state: &mut DaemonState,
    results: Vec<(String, Option<u32>)>,
    select_fastest: bool,
    filter_id: Option<&str>,
) {
    let interference_active = (state.session.is_some()
        && state.snapshot.tun_enabled
        && state.snapshot.mode == RoutingMode::GlobalStrict)
        || is_killswitch_pf_active();
    for (id, latency) in results {
        if interference_active && latency.is_none() {
            continue;
        }
        state.server_latencies.insert(id, latency);
    }

    state.snapshot.servers.sort_by_key(|s| match state.server_latencies.get(&s.id) {
        Some(Some(ms)) => (0u8, *ms),
        None => (1u8, u32::MAX),
        Some(None) => (2u8, u32::MAX),
    });

    if select_fastest && filter_id.is_none() {
        if let Some(best_id) = state
            .snapshot
            .servers
            .iter()
            .find(|s| matches!(state.server_latencies.get(&s.id), Some(Some(_))))
            .map(|s| s.id.clone())
        {
            state.snapshot.main_server_id = Some(best_id);
        }
    }
    let _ = AppConfigStore::new(&state.state_dir).save(&state.snapshot);
}

fn error_json(msg: &str) -> String {
    JsonValue::obj(vec![
        ("ok", JsonValue::Bool(false)),
        ("error", JsonValue::Str(msg.into())),
    ])
    .to_pretty_string()
}

fn write_http(stream: &mut TcpStream, code: u16, cors_origin: Option<&str>, json_body: &str) {
    let reason = match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Internal Server Error",
    };
    let cors_headers = match cors_origin {
        Some(orig) => format!(
            "Access-Control-Allow-Origin: {orig}\r\n\
             Access-Control-Allow-Headers: Content-Type, X-PerRoute-Token\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Private-Network: true\r\n\
             Vary: Origin\r\n"
        ),
        None => String::new(),
    };
    let response = format!(
        "HTTP/1.1 {code} {reason}\r\n{cors_headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

fn write_binary_http(stream: &mut TcpStream, code: u16, content_type: &str, body: &[u8]) {
    let reason = if code == 200 { "OK" } else { "Error" };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

pub(crate) fn should_relaunch_discovered_app(
    app: &crate::apps::DiscoveredApp,
    is_global: bool,
    include_global_running: bool,
) -> bool {
    if !app.running || app.category == AppCategory::AiCli
        || (app.category == AppCategory::Browser && !include_global_running) {
        return false;
    }
    if app.selected {
        return true;
    }
    if include_global_running && is_global {
        let lower = app.display_name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "antigravity" | "agy" | "cursor" | "windsurf" | "code" | "visual studio code" | "codex"
        ) {
            return false;
        }
        return matches!(
            app.category,
            AppCategory::AiDesktop | AppCategory::Browser | AppCategory::Messenger
        );
    }
    false
}

/// Restarts ONLY already-running tunnelled apps so they pick up the shield TZ/proxy cleanly.
/// Closed apps are intentionally never launched automatically.
fn relaunch_selected_apps(state: &mut DaemonState, include_global_running: bool) -> usize {
    let Some(geo) = state.session.as_ref().map(|s| s.geo.clone()) else {
        return 0;
    };
    let discovered = discover_installed_apps(&state.snapshot.apps, &state.home_dir);
    let is_global = state.snapshot.mode == RoutingMode::GlobalStrict;
    let mut launched = 0usize;
    for app in discovered
        .into_iter()
        .filter(|a| should_relaunch_discovered_app(a, is_global, include_global_running))
    {
        let target = if !app.target_path.is_empty() {
            app.target_path.clone()
        } else {
            app.identifier.clone()
        };
        let app_geo = infer_geo_for_app_target(&state.snapshot, &geo, &target, &app.identifier);
        let spec = if state.session.as_ref().is_some_and(|s| s.tun_enabled) || app.category == AppCategory::Browser {
            build_relaunch_spec(&target, &app_geo)
        } else {
            build_launch_spec_with_proxy_flags(
                &target,
                &[],
                &app_geo,
                state.snapshot.socks_port,
                state.snapshot.http_port,
                None,
                false,
            )
        };
        // Double-check the main GUI binary itself is genuinely open (never launch closed apps).
        if !crate::launcher::is_executable_running(&spec.executable) {
            continue;
        }
        stop_pre_opened(&spec.executable);
        patch_chromium_default_profile_geo(&spec.executable, &app_geo, &state.home_dir);
        if spawn_shielded_verified(&spec).is_ok() {
            launched += 1;
            if let Some(sess) = state.session.as_mut() {
                if let Some(name) = spec.executable.file_name().and_then(|s| s.to_str()) {
                    if !sess.relaunched_apps.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                        sess.relaunched_apps.push(name.to_string());
                    }
                }
            }
        }
    }
    launched
}

fn url_decode_query(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn resolve_app_icon_png(
    target: &str,
    expected_token: &str,
    state_dir: &std::path::Path,
) -> Result<Vec<u8>, (u16, &'static str)> {
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut tok = String::new();
    let mut app_path = String::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "token" {
                tok = url_decode_query(v);
            } else if k == "path" {
                app_path = url_decode_query(v);
            }
        }
    }
    if tok != expected_token {
        return Err((401, "Invalid token"));
    }
    #[cfg(target_os = "macos")]
    {
        let bundle = std::path::Path::new(&app_path);
        if !app_path.ends_with(".app") || !bundle.is_dir() {
            return Err((404, "App bundle not found"));
        }
        let allowed_roots = ["/Applications/", "/System/Applications/", "/Users/"];
        if !allowed_roots.iter().any(|r| app_path.starts_with(r)) {
            return Err((403, "Disallowed bundle path"));
        }
        let cache_dir = state_dir.join("app-icons");
        let _ = fs::create_dir_all(&cache_dir);
        let mut h: u64 = 0xcbf29ce484222325;
        for b in app_path.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        let cached = cache_dir.join(format!("{h:016x}.png"));
        if let Ok(bytes) = fs::read(&cached) {
            if !bytes.is_empty() {
                return Ok(bytes);
            }
        }
        let plist = bundle.join("Contents/Info.plist");
        let res_dir = bundle.join("Contents/Resources");
        let mut icns_path: Option<PathBuf> = None;
        if plist.is_file() {
            if let Ok(out) = std::process::Command::new("/usr/bin/plutil")
                .args(["-convert", "json", "-o", "-", &plist.to_string_lossy()])
                .output()
            {
                if out.status.success() {
                    if let Ok(json) = parse_json(&String::from_utf8_lossy(&out.stdout)) {
                        if let Some(icon_name) = json
                            .get("CFBundleIconFile")
                            .and_then(|v| v.as_str())
                            .or_else(|| json.get("CFBundleIconName").and_then(|v| v.as_str()))
                        {
                            let trimmed = icon_name.trim();
                            let cand = if trimmed.ends_with(".icns") {
                                res_dir.join(trimmed)
                            } else {
                                res_dir.join(format!("{trimmed}.icns"))
                            };
                            if cand.is_file() {
                                icns_path = Some(cand);
                            }
                        }
                    }
                }
            }
        }
        if icns_path.is_none() && res_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&res_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("icns")) {
                        icns_path = Some(p);
                        break;
                    }
                }
            }
        }
        let Some(src_icns) = icns_path else {
            return Err((404, "No icon file"));
        };
        let status = std::process::Command::new("/usr/bin/sips")
            .args([
                "-s",
                "format",
                "png",
                "-z",
                "64",
                "64",
                &src_icns.to_string_lossy(),
                "--out",
                &cached.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if status.is_ok_and(|s| s.success()) {
            if let Ok(bytes) = fs::read(&cached) {
                return Ok(bytes);
            }
        }
        Err((404, "Icon conversion failed"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (state_dir, app_path);
        Err((404, "Icons only supported on macOS"))
    }
}

fn refresh_live_shell_shield(state: &mut DaemonState, with_audit: bool) {
    let apps_clone = state.snapshot.apps.clone();
    if let Some(sess) = state.session.as_mut() {
        if sess.mode != state.snapshot.mode || sess.tun_enabled || state.snapshot.tun_enabled {
            // The running core still owns its original routes until reconnect.
            return;
        }
        sess.apps = apps_clone;
        let shield = AtomicDesktopShield::new(
            state.state_dir.clone(),
            state.home_dir.clone(),
            OsKind::current(),
        );
        let _ = shield.with_tun(sess.tun_enabled).apply_with_apps(
            &sess.geo,
            state.snapshot.mode,
            state.snapshot.socks_port,
            state.snapshot.http_port,
            &state.snapshot.apps,
            &SystemExecutor,
        );
        if with_audit {
            sess.re_audit();
        }
    }
}

#[cfg(test)]
mod connection_tests {
    use super::*;

    #[test]
    fn locked_preflight_accepts_literal_servers_without_dns_cache() {
        let cache = BTreeMap::from([("vpn.example".to_string(), vec!["192.0.2.1".to_string()])]);
        for host in ["192.0.2.1", "vpn.example"] {
            assert_eq!(server_endpoints(host, 443, &cache), vec![("192.0.2.1".to_string(), 443)]);
        }
        assert!(server_endpoints("unknown.example", 443, &cache).is_empty());
    }
}
