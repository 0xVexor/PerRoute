// The browser helper runs in a separate process. Its role is fixed before
// any worker starts, including the watchdog and shutdown handlers.
static BROWSER_ONLY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub fn enter_browser_process() {
    BROWSER_ONLY.set(true).expect("process role already set");
}

pub fn browser_only() -> bool {
    *BROWSER_ONLY.get_or_init(|| false)
}

mod traffic_policy;
pub mod apps;
pub mod control_server;
pub mod desktop_ui;
pub mod engine;
pub mod launcher;
pub mod os_shield;
pub mod outline_prefix;
pub mod probe;
pub mod session;
pub mod store;
pub mod subscription;
pub mod system_proxy;

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::PathBuf;

    use perroute_core::geo::resolve_geo;
    use perroute_core::model::RoutingMode;

    use crate::launcher::{build_launch_spec, classify_app, AppKind};
    use crate::os_shield::{AtomicDesktopShield, OsKind, ShieldCommandExecutor};
    use crate::probe::{run_live_audit, ProbeTransport};

    struct FakeExec {
        calls: RefCell<Vec<String>>,
    }

    impl ShieldCommandExecutor for FakeExec {
        fn exec(&self, program: &str, args: &[&str]) -> Result<(i32, String), String> {
            self.calls
                .borrow_mut()
                .push(format!("{program} {}", args.join(" ")));
            if program == "launchctl" && args == ["getenv", "TZ"] {
                return Ok((0, "Asia/Tehran\n".into()));
            }
            if program == "launchctl" && args[0] == "getenv" {
                return Ok((1, String::new()));
            }
            Ok((0, String::new()))
        }
    }

    struct FakeTransport {
        direct: Option<&'static str>,
        tunnel: Option<&'static str>,
        ip_geo: Option<crate::probe::IpGeoMetadata>,
        ipv6: bool,
        pre_opened: Vec<&'static str>,
    }

    impl ProbeTransport for FakeTransport {
        fn fetch_trace(&self, socks_port: Option<u16>) -> Option<String> {
            match socks_port {
                None => self.direct.map(str::to_string),
                Some(_) => self.tunnel.map(str::to_string),
            }
        }
        fn fetch_exit_ip_geo(&self, _socks_port: u16) -> Option<crate::probe::IpGeoMetadata> {
            self.ip_geo.clone()
        }
        fn ipv6_reachable_direct(&self) -> bool {
            self.ipv6
        }
        fn running_sensitive_apps(&self) -> Vec<String> {
            self.pre_opened.iter().map(|s| (*s).to_string()).collect()
        }
    }

    #[test]
    fn mac_tun_does_not_leave_loopback_proxies_in_shells_or_launchctl() {
        let root = std::env::temp_dir().join(format!("perroute-tun-env-{}", std::process::id()));
        let shield = AtomicDesktopShield::new(root.join("state"), root.join("home"), OsKind::MacOs).with_tun(true);
        fs::create_dir_all(root.join("home")).unwrap();
        let exec = FakeExec { calls: RefCell::new(Vec::new()) };
        shield.apply(&resolve_geo(Some("DE"), None), RoutingMode::GlobalStrict, 17890, 17891, &exec).unwrap();
        let script = fs::read_to_string(shield.posix_script_path()).unwrap();
        assert!(!script.contains("127.0.0.1"));
        assert!(!exec.calls.borrow().iter().any(|c| c.to_lowercase().contains("proxy")));
        shield.restore(&exec).unwrap();
        assert!(!shield.has_pending_restore());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn split_rejects_missing_exits_and_unsupported_transports_before_switching() {
        let mut state = crate::store::AppStateSnapshot::default();
        state.engine = perroute_core::model::TunnelEngine::SingBox;
        state.tun_enabled = true;
        assert!(!state.shield_policy().tun_enabled);
        state.apps.push(perroute_core::model::AppTarget {
            identifier: "ChatGPT".into(), display_name: "ChatGPT".into(), server_id: Some("missing".into()),
        });
        assert!(state.shield_policy().tun_enabled);
        assert!(state.validate_routing().is_err());
        state.apps[0].server_id = None;
        state.servers = perroute_core::parser::parse_share_links(
            "vless://11111111-1111-1111-1111-111111111111@edge.example:443?type=xhttp"
        );
        assert!(state.validate_routing().unwrap_err().contains("XHTTP"));
        state.engine = perroute_core::model::TunnelEngine::Xray;
        assert!(state.validate_routing().is_err());
        state.tun_enabled = false;
        assert!(state.validate_routing().is_ok());
    }

    #[test]
    fn split_mode_never_mutates_global_launchctl_and_restores_cleanly() {
        let root = std::env::temp_dir().join("perroute-clean-shield-test");
        let _ = fs::remove_dir_all(&root);
        let state = root.join("state");
        let home = root.join("home");
        fs::create_dir_all(&home).unwrap();

        let exec = FakeExec {
            calls: RefCell::new(Vec::new()),
        };
        let shield = AtomicDesktopShield::new(state.clone(), home.clone(), OsKind::MacOs);
        let geo = resolve_geo(Some("DE"), None);

        shield
            .apply(&geo, RoutingMode::SplitPerApp, 17890, 17891, &exec)
            .unwrap();
        assert!(exec.calls.borrow().is_empty(), "Split mode must not touch global launchctl");
        let sh = fs::read_to_string(shield.posix_script_path()).unwrap();
        assert!(sh.contains("perroute_shielded()"));
        assert!(!home.join(".zshenv").exists(), "Split mode must not alter ~/.zshenv globally");

        shield
            .apply(&geo, RoutingMode::GlobalStrict, 17890, 17891, &exec)
            .unwrap();
        assert!(exec.calls.borrow().iter().any(|c| c.contains("launchctl setenv TZ Europe/Berlin")));
        assert!(fs::read_to_string(home.join(".zshenv")).unwrap().contains("_perroute_shield_sync"));

        exec.calls.borrow_mut().clear();
        shield.restore(&exec).unwrap();
        assert!(!shield.has_pending_restore());
        assert!(exec.calls.borrow().iter().any(|c| c.contains("launchctl setenv TZ Asia/Tehran")));
        assert!(exec.calls.borrow().iter().any(|c| c.contains("launchctl unsetenv HTTP_PROXY")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn launcher_hardens_chromium_and_electron_against_dns_and_webrtc_leaks() {
        let geo = resolve_geo(Some("US"), Some("SJC"));
        assert_eq!(classify_app(&PathBuf::from("/Applications/Claude.app/Contents/MacOS/Claude")), AppKind::ChromiumOrElectron);
        let spec = build_launch_spec(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            &[],
            &geo,
            17890,
            17891,
            Some(PathBuf::from("/tmp/ws").as_path()),
        );
        assert!(spec.args.iter().any(|a| a.contains("MAP * ~NOTFOUND")));
        assert!(spec.args.iter().any(|a| a == "--disable-features=AsyncDns"));
        assert!(spec.args.iter().any(|a| a == "--disable-quic"));
        assert!(spec
            .args
            .iter()
            .any(|a| a == "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert_eq!(
            spec.env.get("TZ").map(String::as_str),
            Some("America/Los_Angeles")
        );

        let claude_spec = crate::launcher::build_launch_spec_with_proxy_flags(
            "/Applications/Claude.app/Contents/MacOS/Claude",
            &[],
            &geo,
            17890,
            17891,
            None,
            true,
        );
        assert!(
            !claude_spec
                .args
                .iter()
                .any(|a| a.starts_with("--proxy-server=") || a.starts_with("--host-resolver-rules=")),
            "Claude Electron fuse refuses --proxy-server and --host-resolver-rules"
        );
        assert_eq!(
            claude_spec.env.get("TZ").map(String::as_str),
            Some("America/Los_Angeles")
        );
    }

    #[test]
    fn live_audit_blocks_leak_and_warns_on_pre_opened_claude() {
        let transport = FakeTransport {
            direct: Some("ip=203.0.113.10\nloc=IR\ncolo=MRS\n"),
            tunnel: Some("ip=198.51.100.44\nloc=US\ncolo=SJC\n"),
            ip_geo: None,
            ipv6: false,
            pre_opened: vec!["Claude"],
        };
        let clean = run_live_audit(&transport, 17890, "America/Los_Angeles");
        assert!(clean.report.protected);
        assert!(clean.report.findings.iter().any(|f| f.code == "UNVERIFIED_NETWORK_CHECKS"));
        assert_eq!(clean.report.findings[0].code, "PRE_OPENED_APPS_NEED_RELAUNCH");

        let mismatched_tz = run_live_audit(&transport, 17890, "Asia/Tehran");
        assert!(!mismatched_tz.report.protected);

        // When Cloudflare edge (FI) disagrees with IP GeoIP (GB / Europe/London), country/locale/TZ unify cleanly to GB.
        let split_geo = FakeTransport {
            direct: Some("ip=203.0.113.10\nloc=IR\ncolo=MRS\n"),
            tunnel: Some("ip=2a0b:4140:ad54::2\nloc=FI\ncolo=HEL\n"),
            ip_geo: Some(crate::probe::IpGeoMetadata {
                ip: Some("2a0b:4140:ad54::2".into()),
                country: Some("GB".into()),
                timezone: "Europe/London".into(),
                latitude: Some(51.5128),
                longitude: Some(-0.0918),
            }),
            ipv6: false,
            pre_opened: vec![],
        };
        let unified = run_live_audit(&split_geo, 17890, "");
        assert!(unified.report.protected);
        assert_eq!(unified.geo.country, "GB");
        assert_eq!(unified.geo.locale, "en-GB");
        assert_eq!(unified.geo.timezone, "Europe/London");
        assert!(unified.report.findings.iter().any(|f| f.code == "GEO_DB_MISMATCH"));

        // When Cloudflare trace times out but ip_geo (e.g. ipinfo.io) succeeds, exit IP & geo still populate without false NO_TUNNEL_EXIT.
        let geo_fallback = FakeTransport {
            direct: Some("ip=203.0.113.10\nloc=IR\ncolo=MRS\n"),
            tunnel: None,
            ip_geo: Some(crate::probe::IpGeoMetadata {
                ip: Some("185.247.184.129".into()),
                country: Some("IT".into()),
                timezone: "Europe/Rome".into(),
                latitude: Some(45.4643),
                longitude: Some(9.1895),
            }),
            ipv6: false,
            pre_opened: vec![],
        };
        let fallback_res = run_live_audit(&geo_fallback, 17890, "Europe/Rome");
        assert!(fallback_res.report.protected);
        assert_eq!(fallback_res.exit_ip.as_deref(), Some("185.247.184.129"));
        assert_eq!(fallback_res.geo.country, "IT");
    }

    #[test]
    fn browser_relaunch_spec_and_session_audit_filter_work() {
        let geo = perroute_core::geo::resolve_geo(Some("GB"), None);
        let spec = crate::launcher::build_relaunch_spec("Google Chrome", &geo);
        assert_eq!(spec.env.get("TZ").map(String::as_str), Some("Europe/London"));
        assert!(!spec.env.contains_key("HTTPS_PROXY"));
        assert!(!spec.args.iter().any(|arg| ["--user-data-dir", "--profile-directory", "--restore-last-session"]
            .iter().any(|flag| arg.starts_with(flag))));
        assert!(!spec.args.iter().any(|a| a.starts_with("--proxy-server=")));
        assert!(spec
            .args
            .iter()
            .any(|a| a == "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"));

        assert_eq!(crate::probe::parse_ps_etime_secs("02:15"), Some(135));
        assert_eq!(crate::probe::parse_ps_etime_secs("01:02:03"), Some(3723));
        assert_eq!(crate::probe::parse_ps_etime_secs("2-00:01:00"), Some(172860));

        let transport = FakeTransport {
            direct: Some("ip=203.0.113.10\nloc=IR\ncolo=MRS\n"),
            tunnel: Some("ip=198.51.100.44\nloc=GB\ncolo=LHR\n"),
            ip_geo: None,
            ipv6: false,
            pre_opened: vec!["Google Chrome"],
        };
        let relaunched = crate::probe::run_live_audit_for_session(
            &transport,
            17890,
            "Europe/London",
            None,
            &["Google Chrome".to_string()],
        );
        assert!(relaunched
            .report
            .findings
            .iter()
            .all(|f| f.code != "PRE_OPENED_APPS_NEED_RELAUNCH"));
    }

    #[test]
    fn store_round_trips_servers_apps_and_split_policy() {
        let root = std::env::temp_dir().join("perroute-clean-store-test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let store = crate::store::AppConfigStore::new(&root);
        let mut snap = crate::store::AppStateSnapshot::default();
        snap.mode = RoutingMode::SplitPerApp;
        snap.servers = perroute_core::parser::parse_share_links(
            "vless://11111111-1111-1111-1111-111111111111@de.example.com:443?security=tls#Germany",
        );
        snap.main_server_id = Some(snap.servers[0].id.clone());
        snap.apps.push(perroute_core::model::AppTarget {
            display_name: "Claude".into(),
            identifier: "Claude".into(),
            server_id: None,
        });
        snap.subscriptions.push("https://sub.example.com/list".into());
        store.save(&snap).unwrap();

        let loaded = store.load().unwrap();
        assert_eq!(loaded.servers.len(), 1);
        assert_eq!(loaded.apps.len(), 1);
        assert_eq!(loaded.subscriptions, vec!["https://sub.example.com/list"]);
        assert!(loaded.blackhole_ipv6);
        assert!(loaded.block_quic);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mac_system_proxy_captures_active_service_and_restores_cleanly() {
        let root = std::env::temp_dir().join("perroute-clean-sysproxy-test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        struct ProxyMock(RefCell<Vec<String>>);
        impl ShieldCommandExecutor for ProxyMock {
            fn exec(&self, program: &str, args: &[&str]) -> Result<(i32, String), String> {
                self.0.borrow_mut().push(format!("{program} {}", args.join(" ")));
                match (program, args.first().copied()) {
                    ("route", _) => Ok((0, "   interface: en0\n".into())),
                    ("networksetup", Some("-listnetworkserviceorder")) => Ok((0, "(1) Wi-Fi\n(Hardware Port: Wi-Fi, Device: en0)\n".into())),
                    ("networksetup", Some("-getwebproxy")) => Ok((0, "Enabled: Yes\nServer: corp.local\nPort: 8080\n".into())),
                    ("networksetup", Some("-getsecurewebproxy")) => Ok((0, "Enabled: No\nServer: \nPort: 0\n".into())),
                    ("networksetup", Some("-getsocksfirewallproxy")) => Ok((0, "Enabled: No\nServer: \nPort: 0\n".into())),
                    _ => Ok((0, String::new())),
                }
            }
        }

        let exec = ProxyMock(RefCell::new(Vec::new()));
        let proxy = crate::system_proxy::AtomicSystemProxy::new(root.clone(), OsKind::MacOs);
        proxy.apply(17890, 17891, &exec).unwrap();
        assert!(proxy.has_pending_restore());
        assert!(exec.0.borrow().iter().any(|c| c.contains("networksetup -setwebproxy Wi-Fi 127.0.0.1 17891")));

        struct FailedRestore;
        impl ShieldCommandExecutor for FailedRestore {
            fn exec(&self, _: &str, _: &[&str]) -> Result<(i32, String), String> {
                Ok((1, "networksetup failed".into()))
            }
        }
        assert!(proxy.restore(&FailedRestore).is_err());
        assert!(proxy.has_pending_restore());
        exec.0.borrow_mut().clear();
        proxy.restore(&exec).unwrap();
        assert!(!proxy.has_pending_restore());
        assert!(exec.0.borrow().iter().any(|c| c.contains("networksetup -setwebproxy Wi-Fi corp.local 8080")));
        assert!(exec.0.borrow().iter().any(|c| c.contains("networksetup -setwebproxystate Wi-Fi on")));
        assert!(exec.0.borrow().iter().any(|c| c.contains("networksetup -setsocksfirewallproxystate Wi-Fi off")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn control_server_enforces_token_origin_and_persists_imports_and_apps() {
        let root = std::env::temp_dir().join("perroute-clean-control-test");
        let _ = fs::remove_dir_all(&root);
        let state_dir = root.join("state");
        let home_dir = root.join("home");
        fs::create_dir_all(&home_dir).unwrap();

        let daemon = crate::control_server::DaemonState::load(
            state_dir.clone(),
            home_dir.clone(),
            None,
        )
        .unwrap();
        let token = daemon.token.clone();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(daemon));

        // 1. Web Origin must be rejected (403 CSRF guard)
        let web_req = format!(
            "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nX-PerRoute-Token: {token}\r\n\r\n"
        );
        let (code, _) = crate::control_server::process_http_request(web_req.as_bytes(), &shared);
        assert_eq!(code, 403);

        // 2. Missing/invalid token must return 401
        let unauth_req = "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: wrong\r\n\r\n";
        let (code, _) = crate::control_server::process_http_request(unauth_req.as_bytes(), &shared);
        assert_eq!(code, 401);

        // 3. Extension Origin + valid token -> 200 GET /status
        let ok_status = format!(
            "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abcdef\r\nX-PerRoute-Token: {token}\r\n\r\n"
        );
        let (code, body) = crate::control_server::process_http_request(ok_status.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"connected\": false"));

        let stop = ok_status.replace("GET /status", "POST /disconnect");
        assert_eq!(crate::control_server::process_http_request(stop.as_bytes(), &shared).0, 403);

        // 4. POST /servers/import imports links and persists
        let import_body = "{\"links\":\"vless://11111111-1111-1111-1111-111111111111@us.example.com:443?security=tls#USNode\"}";
        let import_req = format!(
            "POST /servers/import HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\n\r\n{import_body}"
        );
        let (code, body) = crate::control_server::process_http_request(import_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"imported\": 1"));

        // 5. POST /apps registers split-tunnel app and persists to store
        let app_body = "{\"identifier\":\"Claude\",\"displayName\":\"Claude Desktop\"}";
        let app_req = format!(
            "POST /apps HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\n\r\n{app_body}"
        );
        let (code, body) = crate::control_server::process_http_request(app_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"appCount\": 1"));
        assert!(body.contains("\"serverCount\": 1"));

        // 6. OPTIONS CORS preflight succeeds for moz-extension:// & chrome-extension://
        let preflight = "OPTIONS /connect HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: moz-extension://1234-5678\r\n\r\n";
        let (code, cors, _) = crate::control_server::process_http_request_with_origin(preflight.as_bytes(), &shared);
        assert_eq!(code, 204);
        assert_eq!(cors.as_deref(), Some("moz-extension://1234-5678"));

        // 7. POST /mode updates routing mode cleanly
        let mode_req = format!(
            "POST /mode HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\n\r\n{{\"mode\":\"global\"}}"
        );
        let (code, body) = crate::control_server::process_http_request(mode_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"mode\": \"global\""));

        // 8. POST /disconnect restores cleanly even when idle
        let disc_req = format!(
            "POST /disconnect HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\n\r\n"
        );
        let (code, body) = crate::control_server::process_http_request(disc_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"connected\": false"));

        // 9. Persistent token survives DaemonState reload
        let daemon2 = crate::control_server::DaemonState::load(state_dir.clone(), home_dir.clone(), None).unwrap();
        assert_eq!(daemon2.token, token);

        // 10. POST /settings enables TUN + sing-box and GET /apps/discover lists cleanly
        let settings_req = format!(
            "POST /settings HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\n\r\n{{\"tunEnabled\":true}}"
        );
        let (code, body) = crate::control_server::process_http_request(settings_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"tunEnabled\": true"));
        assert!(body.contains("\"engine\": \"sing-box\""));

        let discover_req = format!(
            "GET /apps/discover HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\n\r\n"
        );
        let (code, body) = crate::control_server::process_http_request(discover_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"ok\": true"));

        // 11. POST /apps/remove removes Claude cleanly
        let rem_req = format!(
            "POST /apps/remove HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\n\r\n{{\"identifier\":\"Claude\"}}"
        );
        let (code, body) = crate::control_server::process_http_request(rem_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        assert!(body.contains("\"appCount\": 0"));

        let reloaded = crate::store::AppConfigStore::new(&state_dir).load().unwrap();
        assert_eq!(reloaded.servers.len(), 1);
        assert_eq!(reloaded.apps.len(), 0);
        assert_eq!(reloaded.mode, RoutingMode::GlobalStrict);
        assert!(reloaded.tun_enabled);

        // 12. Native host installer writes Firefox + Chrome JSON manifests into custom temp home
        let fake_cli = root.join("perroute-cli");
        fs::write(&fake_cli, "stub").unwrap();
        let host_files = crate::apps::install_browser_native_hosts(
            &state_dir,
            &home_dir,
            &fake_cli,
            Some("abcdefghijklmnopabcdefghijklmnop"),
        )
        .unwrap();
        assert!(host_files.len() >= 2);
        assert!(host_files.iter().all(|p| p.is_file()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn control_server_handles_split_tcp_frames_over_real_loopback_socket() {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let root = std::env::temp_dir().join("perroute-clean-split-tcp-test");
        let _ = fs::remove_dir_all(&root);
        let state_dir = root.join("state");
        let home_dir = root.join("home");
        fs::create_dir_all(&home_dir).unwrap();

        let daemon = crate::control_server::DaemonState::load(state_dir, home_dir, None).unwrap();
        let token = daemon.token.clone();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(daemon));
        let shared_srv = std::sync::Arc::clone(&shared);

        let srv = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            crate::control_server::handle_client_for_test(stream, shared_srv);
        });

        let body = "{\"links\":\"ss://YWVzLTI1Ni1nY206cGFzcw==@ss.example.com:8388#SSNode\"}";
        let head = format!(
            "POST /servers/import HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(head.as_bytes()).unwrap();
        client.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        client.write_all(body.as_bytes()).unwrap();
        client.flush().unwrap();

        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        srv.join().unwrap();

        assert!(resp.contains("200 OK"), "Unexpected response: {resp}");
        assert!(resp.contains("\"imported\": 1"), "Split TCP body missing: {resp}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_core_binary_never_mismatches_engine_with_explicit_xray() {
        let root = std::env::temp_dir().join("perroute-clean-core-match-test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let xray_bin = root.join("xray");
        fs::write(&xray_bin, "stub").unwrap();
        assert_eq!(
            crate::engine::resolve_core_binary(perroute_core::model::TunnelEngine::Xray, Some(&xray_bin)).unwrap(),
            xray_bin
        );
        assert!(
            crate::engine::resolve_core_binary(perroute_core::model::TunnelEngine::SingBox, Some(&xray_bin)).is_err(),
            "Must never pass xray binary when SingBox engine is requested without sing-box present"
        );

        let sb_bin = root.join("sing-box");
        fs::write(&sb_bin, "stub").unwrap();
        assert_eq!(
            crate::engine::resolve_core_binary(perroute_core::model::TunnelEngine::SingBox, Some(&xray_bin)).unwrap(),
            sb_bin
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn outline_prefix_bridge_prepends_raw_bytes_before_payload() {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let up_port = listener.local_addr().unwrap().port();
        let prefix = crate::outline_prefix::decode_prefix_bytes(Some("16030100a80101"), None).unwrap();
        assert_eq!(prefix, vec![0x16, 0x03, 0x01, 0x00, 0xA8, 0x01, 0x01]);

        let bridge = crate::outline_prefix::OutlinePrefixBridge::start("127.0.0.1", up_port, prefix.clone()).unwrap();
        let srv = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut buf = vec![0u8; prefix.len() + 4];
            conn.read_exact(&mut buf).unwrap();
            buf
        });

        let mut client = TcpStream::connect(("127.0.0.1", bridge.local_port())).unwrap();
        client.write_all(b"DATA").unwrap();
        client.flush().unwrap();

        let received = srv.join().unwrap();
        assert_eq!(&received[..7], &[0x16, 0x03, 0x01, 0x00, 0xA8, 0x01, 0x01]);
        assert_eq!(&received[7..], b"DATA");
    }

    #[test]
    fn ping_endpoint_measures_tcp_rtt_and_select_fastest_picks_reachable_server() {
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let root = std::env::temp_dir().join(format!("perroute-ping-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let state_dir = root.join("state");
        let home_dir = root.join("home");
        fs::create_dir_all(&home_dir).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let live_port = listener.local_addr().unwrap().port();
        // Find a guaranteed unused port by binding and immediately dropping
        let dead_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let dead_port = dead_listener.local_addr().unwrap().port();
        drop(dead_listener);

        let shared = Arc::new(Mutex::new(
            crate::control_server::DaemonState::load(state_dir, home_dir, None).unwrap(),
        ));
        let token = shared.lock().unwrap().token.clone();

        let links_body = format!(
            "{{\"links\":\"vless://11111111-1111-1111-1111-111111111111@127.0.0.1:{dead_port}#DeadNode\\nvless://22222222-2222-2222-2222-222222222222@127.0.0.1:{live_port}#LiveNode\"}}"
        );
        let import_req = format!(
            "POST /servers/import HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{}",
            links_body.len(),
            links_body
        );
        let (code, _) = crate::control_server::process_http_request(import_req.as_bytes(), &shared);
        assert_eq!(code, 200);

        let accept_handle = std::thread::spawn(move || {
            let _ = listener.accept();
        });

        let ping_body = r#"{"selectFastest":true}"#;
        let ping_req = format!(
            "POST /servers/ping HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{}",
            ping_body.len(),
            ping_body
        );
        let (pcode, pbody) = crate::control_server::process_http_request(ping_req.as_bytes(), &shared);
        assert_eq!(pcode, 200);
        let _ = accept_handle.join();

        let parsed = perroute_core::json_mini::parse_json(&pbody).unwrap();
        let servers = match parsed.get("servers") {
            Some(perroute_core::json_mini::JsonValue::Array(arr)) => arr.clone(),
            _ => panic!("missing servers array"),
        };
        assert_eq!(servers.len(), 2);

        // Ping sorts fastest reachable server first and dead/timed-out servers last.
        let live_lat = servers[0].get("latencyMs").and_then(|v| v.as_i64()).unwrap();
        let live_id = servers[0].get("id").and_then(|v| v.as_str()).unwrap();
        let dead_lat = servers[1].get("latencyMs").and_then(|v| v.as_i64()).unwrap();
        assert!(live_lat >= 1);
        assert_eq!(dead_lat, -1);
        assert_eq!(servers[0].get("name").and_then(|v| v.as_str()), Some("LiveNode"));
        assert_eq!(servers[1].get("name").and_then(|v| v.as_str()), Some("DeadNode"));
        assert_eq!(parsed.get("mainServerId").and_then(|v| v.as_str()), Some(live_id));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn split_cli_wrappers_firefox_isolation_and_desktop_ui_boot_work() {
        let root = std::env::temp_dir().join(format!("perroute-desktop-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let state_dir = root.join("state");
        let home_dir = root.join("home");
        fs::create_dir_all(&home_dir).unwrap();

        let geo = resolve_geo(Some("DE"), None);
        let apps = vec![
            perroute_core::model::AppTarget {
                display_name: "Claude Code CLI".into(),
                identifier: "claude".into(),
                server_id: None,
            },
            perroute_core::model::AppTarget {
                display_name: "Unsafe".into(),
                identifier: "rm".into(),
                server_id: None,
            },
        ];

        let shield = AtomicDesktopShield::new(state_dir.clone(), home_dir.clone(), OsKind::MacOs);
        let exec = FakeExec { calls: RefCell::new(Vec::new()) };
        shield
            .apply_with_apps(&geo, RoutingMode::SplitPerApp, 17890, 17891, &apps, &exec)
            .unwrap();

        let sh = fs::read_to_string(shield.posix_script_path()).unwrap();
        assert!(sh.contains("claude() { perroute_shielded claude \"$@\"; }"));
        assert!(!sh.contains("rm()"));
        assert!(home_dir.join(".zshenv").is_file());

        let ps = fs::read_to_string(shield.powershell_script_path()).unwrap();
        assert!(ps.contains("function global:claude"));
        assert!(!ps.contains("function global:rm"));

        shield.restore(&exec).unwrap();
        let sh_after = fs::read_to_string(shield.posix_script_path()).unwrap();
        assert!(sh_after.contains("unset -f claude"));

        // Firefox isolated clean profile generation + Windows/macOS Native vs Electron classification
        assert_eq!(classify_app(std::path::Path::new("ChatGPT.exe")), AppKind::ChromiumOrElectron);
        assert_eq!(classify_app(std::path::Path::new("/Applications/Gemini.app/Contents/MacOS/Gemini")), AppKind::MacNative);
        let mac_nat_spec = build_launch_spec("/Applications/Gemini.app/Contents/MacOS/Gemini", &[], &geo, 17890, 17891, None);
        assert_eq!(mac_nat_spec.kind, AppKind::MacNative);
        assert!(mac_nat_spec.args.contains(&"-AppleLocale".to_string()));
        assert!(mac_nat_spec.args.contains(&"de_DE".to_string()));
        assert!(mac_nat_spec.args.contains(&"-AppleLanguages".to_string()));

        let chrome_dir = root.join("chrome-prof");
        let chrome_spec = build_launch_spec("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", &[], &geo, 17890, 17891, Some(&chrome_dir));
        assert!(chrome_spec.args.iter().any(|a| a.contains("socks=socks5://127.0.0.1:17890")));
        let prefs_json = fs::read_to_string(chrome_dir.join("Default/Preferences")).unwrap();
        assert!(prefs_json.contains("disable_non_proxied_udp"));
        assert!(prefs_json.contains("de-DE"));

        assert_eq!(classify_app(std::path::Path::new("firefox.exe")), AppKind::Firefox);
        let ff_dir = root.join("ff-prof");
        let ff_spec = build_launch_spec("/Applications/Firefox.app", &[], &geo, 17890, 17891, Some(&ff_dir));
        assert!(ff_spec.args.contains(&"-no-remote".to_string()));
        let user_js = fs::read_to_string(ff_dir.join("user.js")).unwrap();
        assert!(user_js.contains("network.proxy.socks_remote_dns\", true"));
        assert!(user_js.contains("media.peerconnection.enabled\", false"));

        // Embedded desktop /ui/ asset enforces token and injects bootstrap config
        assert!(matches!(
            crate::desktop_ui::resolve_ui_asset("/ui/?token=wrong", 17899, "pr_secret"),
            Some(Err((401, _)))
        ));
        let ok_html = crate::desktop_ui::resolve_ui_asset("/ui/?token=pr_secret", 17899, "pr_secret")
            .unwrap()
            .unwrap();
        let html_str = String::from_utf8(ok_html.body).unwrap();
        assert!(html_str.contains("window.__PERROUTE_BOOT__={port:17899,token:\"pr_secret\"}"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reuses_chromium_preferences_cleanly_and_shields_mac_bundle_locales() {
        let root = std::env::temp_dir().join("perroute-clean-locale-shield-test");
        let _ = fs::remove_dir_all(&root);
        let state_dir = root.join("state");
        let home_dir = root.join("home");
        fs::create_dir_all(&home_dir).unwrap();

        // 1. Existing Chrome Preferences from DE session must be overwritten cleanly when switching to GB.
        let chrome_prof = root.join("chrome-prof");
        let geo_de = resolve_geo(Some("DE"), None);
        let geo_gb = resolve_geo(Some("GB"), None);
        let _ = build_launch_spec("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", &[], &geo_de, 17890, 17891, Some(&chrome_prof));
        let _ = build_launch_spec("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", &[], &geo_gb, 17890, 17891, Some(&chrome_prof));
        let prefs = fs::read_to_string(chrome_prof.join("Default/Preferences")).unwrap();
        assert!(prefs.contains("en-GB"), "Expected updated GB locale in reused Chromium Preferences");
        assert!(!prefs.contains("de-DE"), "Old DE locale leaked across profile reuse");

        // 2. Per-bundle + nested helper + global AppleLocale/AppleLanguages & Chromium policy atomic backup/restore.
        let fake_app = root.join("Applications/MockElectron.app/Contents");
        let fake_helper = fake_app.join("Frameworks/MockHelper.app/Contents");
        fs::create_dir_all(&fake_app).unwrap();
        fs::create_dir_all(&fake_helper).unwrap();
        fs::write(
            fake_app.join("Info.plist"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\"><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>dev.perroute.mockelectron</string></dict></plist>",
        )
        .unwrap();
        fs::write(
            fake_helper.join("Info.plist"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\"><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>dev.perroute.mockelectron.helper</string></dict></plist>",
        )
        .unwrap();
        let apps = vec![perroute_core::model::AppTarget {
            display_name: "MockElectron".into(),
            identifier: root.join("Applications/MockElectron.app").to_string_lossy().into_owned(),
            server_id: None,
        }];
        let shield = AtomicDesktopShield::new(state_dir.clone(), home_dir.clone(), OsKind::MacOs);
        let exec = FakeExec { calls: RefCell::new(Vec::new()) };
        shield
            .apply_with_apps(&geo_gb, RoutingMode::SplitPerApp, 17890, 17891, &apps, &exec)
            .unwrap();
        let calls = exec.calls.borrow().clone();
        assert!(calls.iter().any(|c| c.contains("defaults write dev.perroute.mockelectron AppleLocale -string en_GB")));
        assert!(calls.iter().any(|c| c.contains("defaults write dev.perroute.mockelectron.helper AppleLocale -string en_GB")));
        assert!(calls.iter().any(|c| c.contains("defaults write dev.perroute.mockelectron AppleLanguages -array en-GB en")));

        exec.calls.borrow_mut().clear();
        shield.restore(&exec).unwrap();
        let restore_calls = exec.calls.borrow().clone();
        assert!(restore_calls.iter().any(|c| c.contains("defaults delete dev.perroute.mockelectron AppleLocale")));
        assert!(restore_calls.iter().any(|c| c.contains("defaults delete dev.perroute.mockelectron.helper AppleLocale")));
        assert!(restore_calls.iter().any(|c| c.contains("defaults delete dev.perroute.mockelectron AppleLanguages")));

        // 2b. GlobalStrict NEVER alters system-wide -g AppleLanguages, while hardening Chrome policies & restoring cleanly.
        exec.calls.borrow_mut().clear();
        shield
            .apply_with_apps(&geo_gb, RoutingMode::GlobalStrict, 17890, 17891, &[], &exec)
            .unwrap();
        let g_calls = exec.calls.borrow().clone();
        assert!(!g_calls.iter().any(|c| c.contains("defaults write -g AppleLanguages")));
        assert!(!g_calls.iter().any(|c| c.contains("defaults write -g AppleLocale")));
        assert!(g_calls.iter().any(|c| c.contains("defaults write com.google.Chrome WebRtcIPHandlingPolicy -string disable_non_proxied_udp")));
        assert!(g_calls.iter().any(|c| c.contains("defaults write com.google.Chrome QuicAllowed -bool false")));
        exec.calls.borrow_mut().clear();
        shield.restore(&exec).unwrap();
        let g_restore = exec.calls.borrow().clone();
        assert!(g_restore.iter().any(|c| c.contains("defaults delete com.google.Chrome WebRtcIPHandlingPolicy")));

        // 2c. Chromium Preferences & Local State scrub removes countryid_at_install=18770 (IR) on isolated workspace,
        // while real user Google/Chrome/Default/Preferences stays untouched so Secure Preferences MACs remain valid.
        let ls = fs::read_to_string(chrome_prof.join("Local State")).unwrap();
        assert!(ls.contains("\"variations_country\": \"gb\""));
        let prefs2 = fs::read_to_string(chrome_prof.join("Default/Preferences")).unwrap();
        assert!(prefs2.contains("\"countryid_at_install\": 18242"));

        let real_chrome_root = home_dir.join("Library/Application Support/Google/Chrome");
        let real_chrome_prof = real_chrome_root.join("Default");
        fs::create_dir_all(&real_chrome_prof).unwrap();
        let sentinel_prefs = "{\"extensions\":{\"settings\":{\"dljni\":{\"path\":\"dist\"}}},\"keep\":true}";
        let sentinel_ls = "{\"variations_country\":\"ir\",\"os_crypt\":{\"encrypted_key\":\"v10\"}}";
        fs::write(real_chrome_prof.join("Preferences"), sentinel_prefs).unwrap();
        fs::write(real_chrome_root.join("Local State"), sentinel_ls).unwrap();
        crate::launcher::patch_chromium_default_profile_geo(
            &PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            &geo_gb,
            &home_dir,
        );
        assert_eq!(
            fs::read_to_string(real_chrome_prof.join("Preferences")).unwrap(),
            sentinel_prefs
        );
        assert_eq!(
            fs::read_to_string(real_chrome_root.join("Local State")).unwrap(),
            sentinel_ls
        );

        // 3. sing-box SplitPerApp config with TUN + blackhole_ipv6 + bundle path captures helpers without shared XPC.
        let mut policy = perroute_core::model::ShieldPolicy {
            mode: RoutingMode::SplitPerApp,
            engine: perroute_core::model::TunnelEngine::SingBox,
            tun_enabled: true,
            blackhole_ipv6: true,
            ..Default::default()
        };
        let split_apps = vec![
            perroute_core::model::AppTarget {
                display_name: "Gemini".into(),
                identifier: "Gemini".into(),
                server_id: None,
            },
            perroute_core::model::AppTarget {
                display_name: "Claude".into(),
                identifier: "/Applications/Claude.app/Contents/MacOS/Claude".into(),
                server_id: None,
            },
        ];
        let node = perroute_core::model::ProxyNode {
            id: "n1".into(),
            name: "n1".into(),
            protocol: perroute_core::model::Protocol::Vless,
            server: "1.2.3.4".into(),
            port: 443,
            secret: "uuid".into(),
            params: Default::default(),
        };
        let sb_cfg = perroute_core::config::generate_config(&node, &split_apps, &[], &policy);
        assert!(sb_cfg.contains("fdfe:dcba:9876::1/126"));
        let lock = perroute_core::config::generate_split_killswitch_sing_box(&split_apps, 17890, 17891, true);
        for cfg in [&sb_cfg, &lock] {
            let parsed = perroute_core::json_mini::parse_json(cfg).unwrap();
            let Some(perroute_core::json_mini::JsonValue::Array(rules)) =
                parsed.get("route").and_then(|route| route.get("rules")) else { panic!() };
            let mut found = false;
            for rule in rules {
                let body = rule.to_pretty_string();
                if body.contains("com.apple.WebKit.Networking") || body.contains("nsurlsessiond") {
                    if let Some(host) = rule.get("override_address") {
                            assert_eq!(rule.get("domain"), Some(host));
                            assert_eq!(rule.get("protocol").and_then(|v| v.as_str()), Some("tls"));
                            assert_eq!(rule.get("ip_version").and_then(|v| v.as_i64()), Some(6));
                            assert_eq!(rule.get("outbound").and_then(|v| v.as_str()), Some("proxy-main"));
                            continue;
                        }
                        assert!(rule.get("domain_suffix").is_some() && body.contains("gemini.google.com"));
                    assert!(!body.contains("chatgpt.com") && !body.contains(r#""google.com""#));
                    found = true;
                }
            }
            assert!(found);
        }
        assert!(sb_cfg.contains(r#"^/Applications/Claude\\.app/"#));
        policy.mode = RoutingMode::GlobalStrict;
        let sb_global = perroute_core::config::generate_config(&node, &[], &[], &policy);
        assert!(sb_global.contains("tun-in"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn settings_reset_restores_defaults_and_app_icon_validates_auth_and_paths() {
        use std::sync::{Arc, Mutex};

        let root = std::env::temp_dir().join(format!("perroute-reset-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let state_dir = root.join("state");
        let home_dir = root.join("home");
        fs::create_dir_all(&home_dir).unwrap();

        let shared = Arc::new(Mutex::new(
            crate::control_server::DaemonState::load(state_dir.clone(), home_dir, None).unwrap(),
        ));
        let token = shared.lock().unwrap().token.clone();

        // Import a server and add a split app so we verify /settings/reset preserves them.
        let import_body = r#"{"links":"vless://33333333-3333-3333-3333-333333333333@example.com:443#KeepNode"}"#;
        let import_req = format!(
            "POST /servers/import HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{}",
            import_body.len(),
            import_body
        );
        let (icode, _) = crate::control_server::process_http_request(import_req.as_bytes(), &shared);
        assert_eq!(icode, 200);

        let app_body = r#"{"displayName":"Claude","identifier":"claude"}"#;
        let app_req = format!(
            "POST /apps HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{}",
            app_body.len(),
            app_body
        );
        let (acode, _) = crate::control_server::process_http_request(app_req.as_bytes(), &shared);
        assert_eq!(acode, 200);

        let cfg_body = r#"{"socksPort":19990,"httpPort":19991,"countryOverride":"DE","tunEnabled":true,"autoShieldApps":false,"blackholeIpv6":false}"#;
        let cfg_req = format!(
            "POST /settings HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{}",
            cfg_body.len(),
            cfg_body
        );
        let (ccode, cbody) = crate::control_server::process_http_request(cfg_req.as_bytes(), &shared);
        assert_eq!(ccode, 200);
        assert!(cbody.contains("19990"));
        assert!(cbody.contains("KeepNode"));
        assert!(cbody.contains("Claude"));

        let reset_req = format!(
            "POST /settings/reset HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        let (rcode, rbody) = crate::control_server::process_http_request(reset_req.as_bytes(), &shared);
        assert_eq!(rcode, 200);
        let parsed = perroute_core::json_mini::parse_json(&rbody).unwrap();
        assert_eq!(parsed.get("socksPort").and_then(|v| v.as_i64()), Some(17890));
        assert_eq!(parsed.get("httpPort").and_then(|v| v.as_i64()), Some(17891));
        assert!(matches!(parsed.get("tunEnabled"), Some(perroute_core::json_mini::JsonValue::Bool(false))));
        assert!(matches!(parsed.get("autoShieldApps"), Some(perroute_core::json_mini::JsonValue::Bool(true))));
        assert!(matches!(parsed.get("blackholeIpv6"), Some(perroute_core::json_mini::JsonValue::Bool(true))));
        assert!(rbody.contains("KeepNode"));
        assert!(rbody.contains("Claude"));

        // Validate /apps/icon auth + path guards
        let bad_tok = crate::control_server::resolve_app_icon_png(
            "/apps/icon?path=/System/Applications/Calculator.app&token=wrong",
            &token,
            &state_dir,
        );
        assert_eq!(bad_tok.unwrap_err().0, 401);

        let missing = crate::control_server::resolve_app_icon_png(
            &format!("/apps/icon?path=/Applications/DefinitelyDoesNotExistPerRoute.app&token={token}"),
            &token,
            &state_dir,
        );
        assert_eq!(missing.unwrap_err().0, 404);

        #[cfg(target_os = "macos")]
        {
            let disallowed = crate::control_server::resolve_app_icon_png(
                &format!("/apps/icon?path=/System/Library/CoreServices/Finder.app&token={token}"),
                &token,
                &state_dir,
            );
            assert_eq!(disallowed.unwrap_err().0, 403);

            if std::path::Path::new("/System/Applications/Calculator.app").is_dir() {
                let ok_png = crate::control_server::resolve_app_icon_png(
                    &format!("/apps/icon?path=/System/Applications/Calculator.app&token={token}"),
                    &token,
                    &state_dir,
                )
                .unwrap();
                assert!(ok_png.starts_with(&[0x89, b'P', b'N', b'G']));
            }
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pf_killswitch_rules_validate_syntax_and_relaunch_skips_closed_apps() {
        let strict_pf = crate::engine::render_macos_pf_killswitch_rules(
            &["utun55".to_string(), "invalid_iface".to_string()],
            &[
                ("203.0.113.10".to_string(), 443),
                ("127.0.0.1".to_string(), 1080),
                ("not_an_ip".to_string(), 443),
                ("2001:db8::1".to_string(), 8443),
            ],
            false,
        );
        assert!(strict_pf.contains("pass quick on lo0 all"));
        assert!(strict_pf.contains("utun55"));
        assert!(!strict_pf.contains("invalid_iface"));
        assert!(!strict_pf.contains("not_an_ip"));
        assert!(!strict_pf.contains("127.0.0.1 port"));
        assert!(strict_pf.contains("to 203.0.113.10 port 443"));
        assert!(strict_pf.contains("to 2001:db8::1 port 8443"));
        assert!(!strict_pf.contains("192.168.0.0/16"));
        assert!(strict_pf.contains("block drop out quick inet all"));
        assert!(strict_pf.contains("block drop out quick inet6 all"));

        let lan_pf = crate::engine::render_macos_pf_killswitch_rules(&[], &[("203.0.113.10".to_string(), 443)], true);
        assert!(lan_pf.contains("192.168.0.0/16"));
        assert!(!lan_pf.contains("utun"));
        assert!(!strict_pf.contains("utun0 "));

        #[cfg(target_os = "macos")]
        {
            use std::io::Write;
            let ifaces = crate::engine::owned_tun_interfaces(
                "utun3: flags=1\n inet 10.1.1.1\nutun4: flags=1\n inet 172.19.0.1 --> 172.19.0.2\n"
            );
            assert_eq!(ifaces, ["utun4"]);
            let mut child = std::process::Command::new("/sbin/pfctl")
                .args(["-nvf", "-"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.as_mut().unwrap().write_all(strict_pf.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "pfctl -nvf failed: {}", String::from_utf8_lossy(&out.stderr));
        }

        // Closed apps in tunnelled list must NEVER be launched; only open apps restart.
        let closed_selected = crate::apps::DiscoveredApp {
            display_name: "ChatGPT".into(),
            identifier: "ChatGPT".into(),
            target_path: "/Applications/ChatGPT.app".into(),
            category: crate::apps::AppCategory::AiDesktop,
            selected: true,
            running: false,
        };
        let open_selected = crate::apps::DiscoveredApp {
            running: true,
            ..closed_selected.clone()
        };
        let closed_cli = crate::apps::DiscoveredApp {
            display_name: "Claude Code CLI".into(),
            identifier: "claude".into(),
            target_path: "/usr/local/bin/claude".into(),
            category: crate::apps::AppCategory::AiCli,
            selected: true,
            running: true,
        };
        let open_unselected = crate::apps::DiscoveredApp {
            display_name: "Google Chrome".into(),
            identifier: "Google Chrome".into(),
            target_path: "/Applications/Google Chrome.app".into(),
            category: crate::apps::AppCategory::Browser,
            selected: false,
            running: true,
        };
        let open_ide = crate::apps::DiscoveredApp {
            display_name: "Antigravity".into(),
            identifier: "Antigravity".into(),
            target_path: "/Applications/Antigravity.app".into(),
            category: crate::apps::AppCategory::AiDesktop,
            selected: false,
            running: true,
        };
        assert!(!crate::control_server::should_relaunch_discovered_app(&closed_selected, false, true));
        assert!(!crate::control_server::should_relaunch_discovered_app(&closed_selected, true, true));
        assert!(crate::control_server::should_relaunch_discovered_app(&open_selected, false, true));
        assert!(crate::control_server::should_relaunch_discovered_app(&open_selected, true, false));
        assert!(!crate::control_server::should_relaunch_discovered_app(&open_unselected, true, false));
        let selected_browser = crate::apps::DiscoveredApp { selected: true, ..open_unselected };
        assert!(!crate::control_server::should_relaunch_discovered_app(&selected_browser, false, false));
        assert!(crate::control_server::should_relaunch_discovered_app(&selected_browser, false, true));
        assert!(!crate::control_server::should_relaunch_discovered_app(&open_ide, true, true));
        assert!(!crate::control_server::should_relaunch_discovered_app(&closed_cli, true, true));

        // Disarm endpoint clears tripped kill switch state cleanly.
        let root = std::env::temp_dir().join("perroute-ks-disarm-test");
        let _ = fs::remove_dir_all(&root);
        let state_dir = root.join("state");
        let home_dir = root.join("home");
        fs::create_dir_all(&home_dir).unwrap();
        let mut daemon = crate::control_server::DaemonState::load(state_dir, home_dir, None).unwrap();
        daemon.snapshot.kill_switch = true;
        daemon.kill_switch_tripped = true;
        let token = daemon.token.clone();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(daemon));
        let disarm_req = format!(
            "POST /killswitch/disarm HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        let (code, body) = crate::control_server::process_http_request(disarm_req.as_bytes(), &shared);
        assert_eq!(code, 200);
        let parsed = perroute_core::json_mini::parse_json(&body).unwrap();
        assert!(matches!(parsed.get("killSwitchTripped"), Some(perroute_core::json_mini::JsonValue::Bool(false))));
        assert!(matches!(parsed.get("killSwitchSplitActive"), Some(perroute_core::json_mini::JsonValue::Bool(false))));
        assert!(matches!(parsed.get("connected"), Some(perroute_core::json_mini::JsonValue::Bool(false))));
        assert!(!shared.lock().unwrap().snapshot.kill_switch);

        // Unlock persists across selection changes and failed connects.
        let add_app_body = r#"{"identifier":"Claude","displayName":"Claude"}"#;
        let add_app_req = format!(
            "POST /apps HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{add_app_body}",
            add_app_body.len()
        );
        let (add_code, _) = crate::control_server::process_http_request(add_app_req.as_bytes(), &shared);
        assert_eq!(add_code, 200);
        assert!(!shared.lock().unwrap().snapshot.kill_switch);

        let mode_body = r#"{"mode":"global"}"#;
        let mode_req = format!(
            "POST /mode HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{mode_body}",
            mode_body.len()
        );
        let (mode_code, _) = crate::control_server::process_http_request(mode_req.as_bytes(), &shared);
        assert_eq!(mode_code, 200);
        assert!(!shared.lock().unwrap().snapshot.kill_switch);

        // Invalid /connect payload (no server / bad mainServerId) leaves the switch off.
        let bad_conn_body = r#"{"mainServerId":"nonexistent","mode":"split"}"#;
        let bad_conn_req = format!(
            "POST /connect HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{bad_conn_body}",
            bad_conn_body.len()
        );
        let (bad_conn_code, _) = crate::control_server::process_http_request(bad_conn_req.as_bytes(), &shared);
        assert_eq!(bad_conn_code, 404);
        assert!(!shared.lock().unwrap().snapshot.kill_switch);

        // Turning killSwitch OFF via POST /settings clears any tripped Kill Switch lock immediately.
        shared.lock().unwrap().kill_switch_tripped = true;
        let off_body = "{\"killSwitch\":false}";
        let off_req = format!(
            "POST /settings HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{off_body}",
            off_body.len()
        );
        shared.lock().unwrap().connect_in_progress = true;
        assert_eq!(crate::control_server::process_http_request(off_req.as_bytes(), &shared).0, 409);
        assert!(!shared.lock().unwrap().snapshot.kill_switch);
        shared.lock().unwrap().connect_in_progress = false;
        let (code2, body2) = crate::control_server::process_http_request(off_req.as_bytes(), &shared);
        assert_eq!(code2, 200);
        let parsed2 = perroute_core::json_mini::parse_json(&body2).unwrap();
        assert!(matches!(parsed2.get("killSwitch"), Some(perroute_core::json_mini::JsonValue::Bool(false))));
        assert!(matches!(parsed2.get("killSwitchTripped"), Some(perroute_core::json_mini::JsonValue::Bool(false))));

        // Persisted dns-cache.json reloads cleanly across daemon restarts for PF-locked connect.
        let cache_state_dir = root.join("state");
        fs::write(
            cache_state_dir.join("dns-cache.json"),
            r#"{"vpn.example.com":["203.0.113.42"]}"#,
        )
        .unwrap();
        let daemon_reloaded = crate::control_server::DaemonState::load(
            cache_state_dir,
            root.join("home"),
            None,
        )
        .unwrap();
        assert!(!daemon_reloaded.snapshot.kill_switch);
        assert_eq!(
            daemon_reloaded.cached_server_ips.get("vpn.example.com"),
            Some(&vec!["203.0.113.42".to_string()])
        );

        // Lock in Split mode with 0 apps must reject cleanly rather than locking Global PF.
        shared.lock().unwrap().snapshot.mode = perroute_core::model::RoutingMode::SplitPerApp;
        shared.lock().unwrap().snapshot.apps.clear();
        let lock_empty_req = format!(
            "POST /killswitch/lock HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        let (empty_lock_code, _) = crate::control_server::process_http_request(lock_empty_req.as_bytes(), &shared);
        assert_eq!(empty_lock_code, 400);

        // Lock in Split mode with an app arms Split Guard without tripping Global PF.
        shared.lock().unwrap().snapshot.apps.push(perroute_core::model::AppTarget {
            display_name: "Claude".into(),
            identifier: "Claude".into(),
            server_id: None,
        });
        let (split_lock_code, split_lock_body) =
            crate::control_server::process_http_request(lock_empty_req.as_bytes(), &shared);
        assert_eq!(split_lock_code, 200);
        assert!(shared.lock().unwrap().split_killswitch_active);
        let split_lock_json = perroute_core::json_mini::parse_json(&split_lock_body).unwrap();
        assert!(matches!(
            split_lock_json.get("killSwitchSplitArmed"),
            Some(perroute_core::json_mini::JsonValue::Bool(true))
        ));

        // Manual disconnect preserves the selected scope.
        let dc_req = format!(
            "POST /disconnect HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        let (dc_code, dc_body) = crate::control_server::process_http_request(dc_req.as_bytes(), &shared);
        assert_eq!(dc_code, 200);
        let dc_json = perroute_core::json_mini::parse_json(&dc_body).unwrap();
        assert!(matches!(
            dc_json.get("killSwitchSplitActive"),
            Some(perroute_core::json_mini::JsonValue::Bool(true))
        ));
        assert!(shared.lock().unwrap().split_killswitch_active);

        // Closing the UI leaves the guard running.
        let shutdown_req = format!(
            "POST /shutdown HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        let (sd_code, _) = crate::control_server::process_http_request(shutdown_req.as_bytes(), &shared);
        assert_eq!(sd_code, 200);
        assert!(shared.lock().unwrap().split_killswitch_active);
        assert!(shared.lock().unwrap().snapshot.kill_switch);

        // Re-evaluate the selection and mode offline without a new connection.
        let post = |path: &str, body: &str| {
            let request = format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-PerRoute-Token: {token}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let (status, _) = crate::control_server::process_http_request(request.as_bytes(), &shared);
            assert_eq!(status, 200, "{path}");
            shared.lock().unwrap().split_killswitch_active
        };
        assert!(!post("/mode", r#"{"mode":"global"}"#));
        assert!(post("/mode", r#"{"mode":"split"}"#));
        assert!(!post("/apps/remove", r#"{"identifier":"Claude"}"#));
        assert!(shared.lock().unwrap().snapshot.kill_switch);
        assert!(post("/apps", add_app_body));
        assert!(!post("/killswitch/disarm", "{}"));
        assert!(!post("/disconnect", "{}"));
        assert!(!post("/shutdown", "{}"));
        assert!(!crate::store::AppConfigStore::new(&root.join("state")).load().unwrap().kill_switch);

        let _ = fs::remove_dir_all(&root);
    }
}
