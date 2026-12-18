use std::env;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};

use perroute_core::config::generate_config;
use perroute_core::geo::resolve_geo;
use perroute_core::json_mini::JsonValue;
use perroute_core::leak_gate::{evaluate_leak_gate, LeakProbeInput, LeakSeverity};
use perroute_core::model::{AppTarget, RoutingMode, ShieldPolicy, TunnelEngine};
use perroute_core::parser::{parse_share_links, parse_single_link};
use perroute_core::shield::build_environment_plan;
use perroute_runtime::apps::{discover_installed_apps, install_browser_native_hosts};
use perroute_runtime::control_server::{serve_daemon, DaemonState};
use perroute_runtime::launcher::{build_launch_spec, resolve_executable, spawn_shielded, stop_pre_opened};
use perroute_runtime::session::ShieldedSession;
use perroute_runtime::store::{AppConfigStore, AppStateSnapshot};
use perroute_runtime::subscription::fetch_subscription;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print_usage();
        return ExitCode::SUCCESS;
    }

    if matches!(args[0].as_str(), "browser-daemon" | "native-host" | "browser-token" | "install-browser-host") {
        perroute_runtime::enter_browser_process();
    }
    match args[0].as_str() {
        "browser-daemon" => cmd_daemon(&args[1..]),
        "browser-token" => cmd_pair_token(),
        "daemon" => cmd_daemon(&args[1..]),
        "desktop" => cmd_desktop(),
        "tun-helper" => {
            if let Err(e) = perroute_runtime::engine::run_macos_tun_helper_daemon() {
                eprintln!("{e}");
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        "pair-token" => cmd_pair_token(),
        "native-host" => cmd_native_host(),
        "install-browser-host" => cmd_install_browser_host(&args[1..]),
        "apps" => cmd_apps(),
        "import" => cmd_import(&args[1..]),
        "add-app" => cmd_add_app(&args[1..]),
        "set-mode" => cmd_set_mode(&args[1..]),
        "state" => cmd_state(),
        "config" => cmd_config(&args[1..]),
        "env" => cmd_env(&args[1..]),
        "run-shielded" => cmd_run_shielded(&args[1..]),
        "launch" => cmd_launch(&args[1..]),
        "connect" => cmd_connect(&args[1..]),
        "restore" => cmd_restore(),
        "leak-gate" => cmd_leak_gate(&args[1..]),
        other => {
            eprintln!("Unknown subcommand: {other}");
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn print_usage() {
    println!(
        "perroute-cli (Egress — Zero-Leak & Split-Tunnel Engine)\n\
         Subcommands:\n\
         \x20 daemon [--core path] [--control-port N]\n\
         \x20 desktop\n\
         \x20 pair-token\n\
         \x20 install-browser-host [--chrome-id ID]\n\
         \x20 apps\n\
         \x20 import (--link <uri> | --sub <https://...>)\n\
         \x20 add-app --name <name> [--id <identifier>] [--server <id>]\n\
         \x20 set-mode <split|global>\n\
         \x20 state\n\
         \x20 connect [--link <uri>] [--mode split|global] [--engine xray|sing-box] [--core path] [--app name] [--chain uri]\n\
         \x20 launch [--country CC] [--colo IATA] [--relaunch] [--socks-port N] [--http-port N] -- <app-or-cmd> [args...]\n\
         \x20 restore\n\
         \x20 config --link <uri> [--mode split|global] [--engine sing-box|xray] [--app <name>] [--chain <uri>]\n\
         \x20 env [--country CC] [--colo IATA] [--mode split|global] [--socks-port N] [--http-port N]\n\
         \x20 run-shielded [--country CC] [--colo IATA] [--socks-port N] [--http-port N] -- <cmd> [args...]\n\
         \x20 leak-gate --direct-ip IP --tunnel-ip IP --tunnel-country CC --dns-country CC --tz ZONE [--ipv6-exposed]"
    );
}

fn default_dirs() -> (PathBuf, PathBuf) {
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let browser = perroute_runtime::browser_only();
    let state = home.join(if browser { ".perroute-browser" } else { ".perroute-clean" });
    (state, home)
}

struct RouteArgs {
    link: Option<String>,
    chain_uri: Option<String>,
    core_path: Option<PathBuf>,
    mode: Option<RoutingMode>,
    engine: Option<TunnelEngine>,
    apps: Vec<AppTarget>,
    socks_port: Option<u16>,
    http_port: Option<u16>,
    isolate_lan: Option<bool>,
}

impl RouteArgs {
    fn parse(args: &[String]) -> Self {
        let mut link = None;
        let mut chain_uri = None;
        let mut core_path = None;
        let mut mode = None;
        let mut engine = None;
        let mut apps = Vec::new();
        let mut socks_port = None;
        let mut http_port = None;
        let mut isolate_lan = None;

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--link" => { i += 1; link = args.get(i).cloned(); }
                "--chain" => { i += 1; chain_uri = args.get(i).cloned(); }
                "--core" => { i += 1; core_path = args.get(i).map(PathBuf::from); }
                "--socks-port" => { i += 1; socks_port = args.get(i).and_then(|s| s.parse().ok()); }
                "--http-port" => { i += 1; http_port = args.get(i).and_then(|s| s.parse().ok()); }
                "--allow-lan" => isolate_lan = Some(false),
                "--mode" => {
                    i += 1;
                    mode = Some(match args.get(i).map(String::as_str) {
                        Some("global") => RoutingMode::GlobalStrict,
                        _ => RoutingMode::SplitPerApp,
                    });
                }
                "--engine" => {
                    i += 1;
                    engine = match args.get(i).map(String::as_str) {
                        Some("sing-box") => Some(TunnelEngine::SingBox),
                        Some("xray") => Some(TunnelEngine::Xray),
                        _ => None,
                    };
                }
                "--app" => {
                    i += 1;
                    if let Some(name) = args.get(i) {
                        apps.push(AppTarget { display_name: name.clone(), identifier: name.clone(), server_id: None });
                    }
                }
                _ => {}
            }
            i += 1;
        }

        Self { link, chain_uri, core_path, mode, engine, apps, socks_port, http_port, isolate_lan }
    }

    fn build_config(&self, default_engine: TunnelEngine) -> Result<String, String> {
        let Some(link) = &self.link else {
            return Err("--link is required".into());
        };
        let node = parse_single_link(link)?;
        let chain_exit = match &self.chain_uri {
            Some(c) => Some(parse_single_link(c)?),
            None => None,
        };
        let policy = ShieldPolicy {
            mode: self.mode.unwrap_or(RoutingMode::SplitPerApp),
            engine: self.engine.unwrap_or(default_engine),
            socks_port: self.socks_port.unwrap_or(17890),
            http_port: self.http_port.unwrap_or(17891),
            isolate_lan: self.isolate_lan.unwrap_or(true),
            chain_exit,
            ..ShieldPolicy::default()
        };
        Ok(generate_config(&node, &self.apps, &[], &policy))
    }

    fn apply_to_snapshot(&self, mut snap: AppStateSnapshot) -> Result<AppStateSnapshot, String> {
        if let Some(m) = self.mode {
            snap.mode = m;
        }
        if let Some(e) = self.engine {
            snap.engine = e;
        }
        if let Some(p) = self.socks_port {
            snap.socks_port = p;
        }
        if let Some(p) = self.http_port {
            snap.http_port = p;
        }
        if let Some(iso) = self.isolate_lan {
            snap.isolate_lan = iso;
        }
        if let Some(link) = &self.link {
            let node = parse_single_link(link)?;
            let id = node.id.clone();
            if !snap.servers.iter().any(|s| s.id == id) {
                snap.servers.insert(0, node);
            }
            snap.main_server_id = Some(id);
        }
        if let Some(chain_uri) = &self.chain_uri {
            let exit = parse_single_link(chain_uri)?;
            let id = exit.id.clone();
            if !snap.servers.iter().any(|s| s.id == id) {
                snap.servers.push(exit);
            }
            snap.chain_exit_id = Some(id);
        }
        if !self.apps.is_empty() {
            for app in &self.apps {
                if !snap.apps.iter().any(|a| a.identifier == app.identifier) {
                    snap.apps.push(app.clone());
                }
            }
        }
        Ok(snap)
    }
}

fn cmd_daemon(args: &[String]) -> ExitCode {
    let mut core_path = None;
    let mut control_port = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--core" => { i += 1; core_path = args.get(i).map(PathBuf::from); }
            "--control-port" => { i += 1; control_port = args.get(i).and_then(|s| s.parse().ok()); }
            _ => {}
        }
        i += 1;
    }

    let (state_dir, home_dir) = default_dirs();

    let mut daemon = match DaemonState::load(state_dir, home_dir, core_path) {
        Ok(d) => d,
        Err(e) => { eprintln!("{e}"); return ExitCode::from(1); }
    };
    if let Some(port) = control_port.filter(|_| !perroute_runtime::browser_only()) {
        daemon.snapshot.control_port = port;
    }

    match serve_daemon(Arc::new(Mutex::new(daemon))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("{e}"); ExitCode::from(1) }
    }
}

fn pair_payload_json() -> Result<String, String> {
    use std::net::{SocketAddr, TcpStream};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    let (state_dir, home_dir) = default_dirs();
    let clean_shutdown_recent = std::fs::read_to_string(state_dir.join("clean-shutdown.ts"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .is_some_and(|ts| {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            now.saturating_sub(ts) < 86_400
        });
    let daemon = DaemonState::load(state_dir, home_dir, None)?;
    let addr: SocketAddr = ([127, 0, 0, 1], daemon.snapshot.control_port).into();
    let daemon_running = TcpStream::connect_timeout(&addr, Duration::from_millis(80)).is_ok();
    Ok(JsonValue::obj(vec![
        ("ok", JsonValue::Bool(true)),
        ("controlPort", JsonValue::Number(daemon.snapshot.control_port as i64)),
        ("socksPort", JsonValue::Number(daemon.snapshot.socks_port as i64)),
        ("httpPort", JsonValue::Number(daemon.snapshot.http_port as i64)),
        ("token", JsonValue::Str(daemon.token)),
        ("cleanShutdown", JsonValue::Bool(clean_shutdown_recent && !daemon_running)),
    ])
    .to_pretty_string())
}

fn cmd_pair_token() -> ExitCode {
    match pair_payload_json() {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

fn ensure_daemon_background(browser: bool) -> u16 {
    use std::net::{SocketAddr, TcpStream};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let (state_dir, _) = default_dirs();
    let port = if browser { 17999 } else { AppConfigStore::new(&state_dir)
        .load()
        .map(|s| s.control_port)
        .unwrap_or(17899) };
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    if TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_err() {
        if let Ok(exe) = env::current_exe() {
            let mut cmd = Command::new(exe);
            cmd.args([if browser { "browser-daemon" } else { "daemon" }, "--control-port", &port.to_string()]);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                const DETACHED_PROCESS: u32 = 0x0000_0008;
                cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
            }
            if cmd.spawn().is_ok() {
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(60));
                }
            }
        }
    }
    port
}

fn cmd_desktop() -> ExitCode {
    let port = ensure_daemon_background(false);
    let (state_dir, home_dir) = default_dirs();
    let token = match DaemonState::load(state_dir, home_dir, None) {
        Ok(d) => d.token,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let url = format!("http://127.0.0.1:{port}/ui/?token={token}");
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(&url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", &url]).spawn();
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = Command::new("xdg-open").arg(&url).spawn();
    }
    println!("Opened Egress Desktop UI -> http://127.0.0.1:{port}/ui/");
    ExitCode::SUCCESS
}

fn cmd_native_host() -> ExitCode {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    let mut len_buf = [0u8; 4];
    let mut req_text = String::new();
    if stdin.read_exact(&mut len_buf).is_ok() {
        let len = u32::from_le_bytes(len_buf) as usize;
        if len > 0 && len <= 1024 * 64 {
            let mut body = vec![0u8; len];
            if stdin.read_exact(&mut body).is_ok() {
                req_text = String::from_utf8_lossy(&body).into_owned();
            }
        }
    }

    if req_text.contains("ensureDaemon") {
        let _ = ensure_daemon_background(true);
    }

    let reply = pair_payload_json().unwrap_or_else(|e| {
        JsonValue::obj(vec![
            ("ok", JsonValue::Bool(false)),
            ("error", JsonValue::Str(e)),
        ])
        .to_pretty_string()
    });
    let bytes = reply.as_bytes();
    let out_len = (bytes.len() as u32).to_le_bytes();
    if stdout.write_all(&out_len).is_err() || stdout.write_all(bytes).is_err() || stdout.flush().is_err() {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn cmd_install_browser_host(args: &[String]) -> ExitCode {
    let mut chrome_id = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--chrome-id" {
            i += 1;
            chrome_id = args.get(i).cloned();
        }
        i += 1;
    }
    let (state_dir, home_dir) = default_dirs();
    let Ok(exe) = env::current_exe() else {
        eprintln!("Could not determine current executable path");
        return ExitCode::from(1);
    };
    match install_browser_native_hosts(&state_dir, &home_dir, &exe, chrome_id.as_deref()) {
        Ok(paths) => {
            println!("Installed browser native messaging host(s):");
            for p in paths {
                println!("  - {}", p.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Install failed: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_apps() -> ExitCode {
    let (state_dir, home_dir) = default_dirs();
    let snap = AppConfigStore::new(&state_dir).load().unwrap_or_default();
    let list = discover_installed_apps(&snap.apps, &home_dir);
    println!("Discovered apps ({}):", list.len());
    for app in list {
        let sel = if app.selected { "[TUNNEL]" } else { "[direct]" };
        let run = if app.running { " running" } else { "" };
        println!("  {sel:<8} {:<10} {} (id={}){run}", app.category.as_str(), app.display_name, app.identifier);
    }
    ExitCode::SUCCESS
}

fn cmd_import(args: &[String]) -> ExitCode {
    let mut link = None;
    let mut sub_url = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--link" => { i += 1; link = args.get(i).cloned(); }
            "--sub" => { i += 1; sub_url = args.get(i).cloned(); }
            _ => {}
        }
        i += 1;
    }

    let (state_dir, _) = default_dirs();
    let store = AppConfigStore::new(&state_dir);
    let mut snap = match store.load() {
        Ok(s) => s,
        Err(e) => { eprintln!("{e}"); return ExitCode::from(1); }
    };

    let nodes = if let Some(raw) = link {
        parse_share_links(&raw)
    } else if let Some(url) = sub_url {
        match fetch_subscription(&url, None) {
            Ok(list) => {
                if !snap.subscriptions.iter().any(|u| u == &url) {
                    snap.subscriptions.push(url);
                }
                list
            }
            Err(e) => { eprintln!("{e}"); return ExitCode::from(1); }
        }
    } else {
        eprintln!("Provide --link <uri> or --sub <https://...>");
        return ExitCode::from(2);
    };

    let imported = nodes.len();
    for node in nodes {
        if !snap.servers.iter().any(|s| s.id == node.id) {
            snap.servers.push(node);
        }
    }
    if snap.main_server_id.is_none() {
        snap.main_server_id = snap.servers.first().map(|s| s.id.clone());
    }

    match store.save(&snap) {
        Ok(()) => {
            println!("Imported {imported} server(s) (total: {}).", snap.servers.len());
            ExitCode::SUCCESS
        }
        Err(e) => { eprintln!("{e}"); ExitCode::from(1) }
    }
}

fn cmd_add_app(args: &[String]) -> ExitCode {
    let mut name = None;
    let mut identifier = None;
    let mut server_id = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--name" => { i += 1; name = args.get(i).cloned(); }
            "--id" => { i += 1; identifier = args.get(i).cloned(); }
            "--server" => { i += 1; server_id = args.get(i).cloned(); }
            _ => {}
        }
        i += 1;
    }
    let Some(id) = identifier.or_else(|| name.clone()) else {
        eprintln!("Provide --name <app> (and optionally --id <identifier>)");
        return ExitCode::from(2);
    };
    let display_name = name.unwrap_or_else(|| id.clone());

    let (state_dir, _) = default_dirs();
    let store = AppConfigStore::new(&state_dir);
    let mut snap = match store.load() {
        Ok(s) => s,
        Err(e) => { eprintln!("{e}"); return ExitCode::from(1); }
    };
    if let Some(existing) = snap.apps.iter_mut().find(|a| a.identifier == id) {
        existing.display_name = display_name;
        existing.server_id = server_id;
    } else {
        snap.apps.push(AppTarget { display_name, identifier: id.clone(), server_id });
    }

    match store.save(&snap) {
        Ok(()) => {
            println!("Split-tunnel app '{}' saved ({} total apps).", id, snap.apps.len());
            ExitCode::SUCCESS
        }
        Err(e) => { eprintln!("{e}"); ExitCode::from(1) }
    }
}

fn cmd_set_mode(args: &[String]) -> ExitCode {
    let mode = match args.first().map(String::as_str) {
        Some("global") => RoutingMode::GlobalStrict,
        Some("split") => RoutingMode::SplitPerApp,
        _ => {
            eprintln!("Usage: perroute-cli set-mode <split|global>");
            return ExitCode::from(2);
        }
    };
    let (state_dir, _) = default_dirs();
    let store = AppConfigStore::new(&state_dir);
    let mut snap = match store.load() {
        Ok(s) => s,
        Err(e) => { eprintln!("{e}"); return ExitCode::from(1); }
    };
    snap.mode = mode;
    match store.save(&snap) {
        Ok(()) => {
            println!("Routing mode set to {:?}.", snap.mode);
            ExitCode::SUCCESS
        }
        Err(e) => { eprintln!("{e}"); ExitCode::from(1) }
    }
}

fn cmd_state() -> ExitCode {
    let (state_dir, _) = default_dirs();
    let store = AppConfigStore::new(&state_dir);
    let snap = match store.load() {
        Ok(s) => s,
        Err(e) => { eprintln!("{e}"); return ExitCode::from(1); }
    };
    println!(
        "State Dir: {}\nMode: {:?} | Engine: {:?} | SOCKS5h: 127.0.0.1:{} | HTTP: 127.0.0.1:{} | Control: 127.0.0.1:{}\n\
         Anti-leak: IPv6 blackhole={}, QUIC block={}, Kill switch={}, LAN isolated={}\n\
         Main server: {}\n\
         Servers ({}):",
        state_dir.display(),
        snap.mode,
        snap.engine,
        snap.socks_port,
        snap.http_port,
        snap.control_port,
        snap.blackhole_ipv6,
        snap.block_quic,
        snap.kill_switch,
        snap.isolate_lan,
        snap.main_server_id.as_deref().unwrap_or("<none>"),
        snap.servers.len(),
    );
    for s in &snap.servers {
        println!("  - {} ({:?} {}:{})", s.name, s.protocol, s.server, s.port);
    }
    println!("Split Apps ({}):", snap.apps.len());
    for a in &snap.apps {
        println!("  - {} [id={}]", a.display_name, a.identifier);
    }
    ExitCode::SUCCESS
}

fn cmd_connect(args: &[String]) -> ExitCode {
    let parsed = RouteArgs::parse(args);
    let (state_dir, home_dir) = default_dirs();
    let saved = AppConfigStore::new(&state_dir).load().unwrap_or_default();
    let snap = match parsed.apply_to_snapshot(saved) {
        Ok(s) => s,
        Err(e) => { eprintln!("Invalid link or args: {e}"); return ExitCode::from(2); }
    };
    let Some(node_name) = snap.resolve_main().map(|n| n.name.clone()) else {
        eprintln!("No server configured. Pass --link <uri> or run `import --link <uri>` first.");
        return ExitCode::from(2);
    };

    println!("Starting {:?} tunnel for {node_name} (mode: {:?})...", snap.engine, snap.mode);
    let session = match ShieldedSession::start(&snap, &state_dir, &home_dir, parsed.core_path.as_deref()) {
        Ok(s) => s,
        Err(e) => { eprintln!("Start failed: {e}"); return ExitCode::from(1); }
    };

    let exit_str = session.exit_ip.as_deref().unwrap_or("unreachable");
    let direct_str = session.direct_ip.as_deref().unwrap_or("unknown");
    println!(
        "Tunnel IP: {exit_str} | Direct IP: {direct_str} | Exit Geo: {} ({})",
        session.geo.country, session.geo.timezone
    );
    if session.leak_report.protected {
        println!("STATUS: PROTECTED (Zero-leak gate passed)");
    } else {
        println!("STATUS: BLOCKED / WARNING");
    }
    for f in &session.leak_report.findings {
        println!("  [{:?}] {}: {}", f.severity, f.code, f.message);
    }
    println!(
        "Shield endpoints: SOCKS5h 127.0.0.1:{} | HTTP 127.0.0.1:{}\n\
         Scoped shell script: {}/perroute-shield.sh\n\
         Press Enter to disconnect and atomically restore the host...",
        session.socks_port,
        session.http_port,
        state_dir.display()
    );

    let stdin = std::io::stdin();
    let _ = stdin.lock().lines().next();

    match session.stop() {
        Ok(()) => {
            println!("Disconnected and atomically restored.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Disconnect restore warning: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_launch(args: &[String]) -> ExitCode {
    let mut country = Some("US".to_string());
    let mut colo = None;
    let mut socks_port = 17890u16;
    let mut http_port = 17891u16;
    let mut relaunch = false;
    let mut workspace_dir: Option<PathBuf> = None;
    let mut split_idx = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" {
            split_idx = Some(i + 1);
            break;
        }
        match args[i].as_str() {
            "--country" => { i += 1; country = args.get(i).cloned(); }
            "--colo" => { i += 1; colo = args.get(i).cloned(); }
            "--socks-port" => { i += 1; if let Some(p) = args.get(i).and_then(|s| s.parse().ok()) { socks_port = p; } }
            "--http-port" => { i += 1; if let Some(p) = args.get(i).and_then(|s| s.parse().ok()) { http_port = p; } }
            "--relaunch" => relaunch = true,
            "--profile" => { i += 1; workspace_dir = args.get(i).map(PathBuf::from); }
            _ => {}
        }
        i += 1;
    }
    let Some(start) = split_idx.filter(|&idx| idx < args.len()) else {
        eprintln!("Provide target app/command after -- (e.g. -- /Applications/Claude.app)");
        return ExitCode::from(2);
    };

    let target = &args[start];
    if relaunch {
        let resolved = resolve_executable(target);
        stop_pre_opened(&resolved);
    }
    let geo = resolve_geo(country.as_deref(), colo.as_deref());
    let spec = build_launch_spec(
        target,
        &args[start + 1..],
        &geo,
        socks_port,
        http_port,
        workspace_dir.as_deref(),
    );
    match spawn_shielded(&spec) {
        Ok(child) => {
            println!(
                "Launched {} (pid={}, kind={:?}, TZ={}, HTTP=127.0.0.1:{http_port}, SOCKS5h=127.0.0.1:{socks_port})",
                spec.executable.display(),
                child.id(),
                spec.kind,
                geo.timezone
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}

fn cmd_restore() -> ExitCode {
    let (state_dir, home_dir) = default_dirs();
    match ShieldedSession::recover_leftovers(&state_dir, &home_dir) {
        Ok(()) => {
            println!("System proxy and desktop shield restored cleanly.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Restore failed: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_config(args: &[String]) -> ExitCode {
    let parsed = RouteArgs::parse(args);
    match parsed.build_config(TunnelEngine::SingBox) {
        Ok(cfg) => { print!("{cfg}"); ExitCode::SUCCESS }
        Err(e) => { eprintln!("Invalid link or args: {e}"); ExitCode::from(2) }
    }
}

fn cmd_env(args: &[String]) -> ExitCode {
    let mut country = Some("US".to_string());
    let mut colo = None;
    let mut mode = RoutingMode::SplitPerApp;
    let mut socks_port = 17890u16;
    let mut http_port = 17891u16;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--country" => { i += 1; country = args.get(i).cloned(); }
            "--colo" => { i += 1; colo = args.get(i).cloned(); }
            "--mode" => {
                i += 1;
                mode = match args.get(i).map(String::as_str) {
                    Some("global") => RoutingMode::GlobalStrict,
                    _ => RoutingMode::SplitPerApp,
                };
            }
            "--socks-port" => { i += 1; if let Some(p) = args.get(i).and_then(|s| s.parse().ok()) { socks_port = p; } }
            "--http-port" => { i += 1; if let Some(p) = args.get(i).and_then(|s| s.parse().ok()) { http_port = p; } }
            _ => {}
        }
        i += 1;
    }
    let geo = resolve_geo(country.as_deref(), colo.as_deref());
    let plan = build_environment_plan(&geo, mode, socks_port, http_port);
    for (k, v) in &plan.scoped_env {
        println!("export {k}='{}'", v.replace('\'', "'\"'\"'"));
    }
    ExitCode::SUCCESS
}

fn cmd_run_shielded(args: &[String]) -> ExitCode {
    let mut country = Some("US".to_string());
    let mut colo = None;
    let mut socks_port = 17890u16;
    let mut http_port = 17891u16;
    let mut split_idx = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" { split_idx = Some(i + 1); break; }
        match args[i].as_str() {
            "--country" => { i += 1; country = args.get(i).cloned(); }
            "--colo" => { i += 1; colo = args.get(i).cloned(); }
            "--socks-port" => { i += 1; if let Some(p) = args.get(i).and_then(|s| s.parse().ok()) { socks_port = p; } }
            "--http-port" => { i += 1; if let Some(p) = args.get(i).and_then(|s| s.parse().ok()) { http_port = p; } }
            _ => {}
        }
        i += 1;
    }

    let Some(cmd_start) = split_idx.filter(|&idx| idx < args.len()) else {
        eprintln!("Provide command after -- (e.g. -- claude)");
        return ExitCode::from(2);
    };

    let geo = resolve_geo(country.as_deref(), colo.as_deref());
    let plan = build_environment_plan(&geo, RoutingMode::SplitPerApp, socks_port, http_port);

    let mut command = Command::new(&args[cmd_start]);
    command.args(&args[cmd_start + 1..]);
    for (k, v) in plan.scoped_env {
        command.env(k, v);
    }

    match command.status() {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(err) => { eprintln!("Could not start {}: {err}", args[cmd_start]); ExitCode::from(1) }
    }
}

fn cmd_leak_gate(args: &[String]) -> ExitCode {
    let mut direct_ip = None;
    let mut tunnel_ip = None;
    let mut tunnel_country = None;
    let mut dns_country = None;
    let mut active_tz = String::new();
    let mut ipv6_exposed = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--direct-ip" => { i += 1; direct_ip = args.get(i).cloned(); }
            "--tunnel-ip" => { i += 1; tunnel_ip = args.get(i).cloned(); }
            "--tunnel-country" => { i += 1; tunnel_country = args.get(i).cloned(); }
            "--dns-country" => { i += 1; dns_country = args.get(i).cloned(); }
            "--tz" => { i += 1; active_tz = args.get(i).cloned().unwrap_or_default(); }
            "--ipv6-exposed" => ipv6_exposed = true,
            _ => {}
        }
        i += 1;
    }

    let geo = resolve_geo(tunnel_country.as_deref(), None);
    let report = evaluate_leak_gate(
        &LeakProbeInput {
            direct_ip,
            tunnel_ip,
            tunnel_country,
            dns_resolver_country: dns_country,
            ipv6_exposed,
            webrtc_leaks_local_or_isp: false,
            active_timezone: active_tz,
            pre_opened_unshielded_apps: Vec::new(),
        },
        &geo,
    );

    if report.protected {
        println!("PROTECTED (TZ={}, Country={})", geo.timezone, geo.country);
        ExitCode::SUCCESS
    } else {
        println!("BLOCKED:");
        for f in report.findings {
            let tag = match f.severity {
                LeakSeverity::Blocker => "BLOCKER",
                LeakSeverity::Warning => "WARN",
            };
            println!("  [{tag}] {}: {}", f.code, f.message);
        }
        ExitCode::from(1)
    }
}
