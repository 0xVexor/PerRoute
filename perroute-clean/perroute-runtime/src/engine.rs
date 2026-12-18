use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use perroute_core::model::TunnelEngine;
use perroute_core::shield::strip_proxy_environment;

/// Prevents Windows console-window flashes when launching background core/probe subprocesses.
pub fn hide_console_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

pub const MACOS_TUN_SOCK_PATH: &str = "/var/run/perroute-tun.sock";

/// Manages the lifecycle of an owned `xray` or `sing-box` child process without ambient proxy loops.
pub struct TunnelRunner {
    engine: TunnelEngine,
    binary: PathBuf,
    config_path: PathBuf,
    child: Option<Child>,
    elevated_pid: Option<u32>,
    tun_pid_file: Option<PathBuf>,
    uses_helper_daemon: bool,
}

impl TunnelRunner {
    pub fn start(
        engine: TunnelEngine,
        state_dir: &Path,
        config_json: &str,
        explicit_binary: Option<&Path>,
        socks_port: u16,
    ) -> Result<Self, String> {
        Self::start_with_net_shield(engine, state_dir, config_json, explicit_binary, socks_port, true)
    }

    pub fn start_with_net_shield(
        engine: TunnelEngine,
        state_dir: &Path,
        config_json: &str,
        explicit_binary: Option<&Path>,
        socks_port: u16,
        apply_net_shield: bool,
    ) -> Result<Self, String> {
        let binary = resolve_core_binary(engine, explicit_binary)?;
        fs::create_dir_all(state_dir).map_err(|e| format!("Cannot create state dir: {e}"))?;

        let config_path = state_dir.join("active-config.json");
        write_atomic(&config_path, config_json)?;
        let log_path = state_dir.join("engine.log");
        let tun_pid_file = state_dir.join("tun.pid");
        let needs_tun_elevation = engine == TunnelEngine::SingBox
            && config_json.contains("\"type\": \"tun\"")
            && !is_process_elevated();

        if needs_tun_elevation {
            return Self::start_elevated_tun(
                engine,
                binary,
                config_path,
                log_path,
                tun_pid_file,
                socks_port,
                apply_net_shield,
            );
        }

        let mut env_map: BTreeMap<String, String> = env::vars().collect();
        strip_proxy_environment(&mut env_map);
        if let Some(asset_dir) = binary.parent() {
            let res_dir = asset_dir.parent().map(|p| p.join("Resources"));
            let resolved_asset = match res_dir {
                Some(ref r) if r.join("geoip.dat").is_file() || r.join("geosite.dat").is_file() => {
                    r.as_path()
                }
                _ => asset_dir,
            };
            env_map.insert(
                "XRAY_LOCATION_ASSET".to_string(),
                resolved_asset.to_string_lossy().into_owned(),
            );
        }

        let mut cmd = Command::new(&binary);
        if let Some(parent) = binary.parent() {
            cmd.current_dir(parent);
        }
        cmd.env_clear();
        for (k, v) in env_map {
            cmd.env(k, v);
        }

        match engine {
            TunnelEngine::Xray => {
                cmd.args(["run", "-config"]);
                cmd.arg(&config_path);
            }
            TunnelEngine::SingBox => {
                cmd.args(["run", "-c"]);
                cmd.arg(&config_path);
            }
        }

        let log_file = fs::File::create(&log_path)
            .map_err(|e| format!("Cannot open engine log file: {e}"))?;
        let err_file = log_file
            .try_clone()
            .map_err(|e| format!("Cannot clone log file handle: {e}"))?;
        cmd.stdout(Stdio::from(log_file)).stderr(Stdio::from(err_file));
        hide_console_window(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start {}: {e}", binary.display()))?;

        let deadline = Instant::now() + Duration::from_secs(6);
        let addr: SocketAddr = ([127, 0, 0, 1], socks_port).into();
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                let tail = fs::read_to_string(&log_path).unwrap_or_default();
                return Err(format!(
                    "Core exited immediately ({status}): {}",
                    tail.lines().rev().take(5).collect::<Vec<_>>().join(" | ")
                ));
            }
            if TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok() {
                return Ok(Self {
                    engine,
                    binary,
                    config_path,
                    child: Some(child),
                    elevated_pid: None,
                    tun_pid_file: None,
                    uses_helper_daemon: false,
                });
            }
            std::thread::sleep(Duration::from_millis(80));
        }

        let _ = child.kill();
        let _ = child.wait();
        let tail = fs::read_to_string(&log_path).unwrap_or_default();
        Err(format!(
            "Tunnel listener 127.0.0.1:{socks_port} did not open in time. {}",
            tail.lines().rev().take(5).collect::<Vec<_>>().join(" | ")
        ))
    }

    fn start_elevated_tun(
        engine: TunnelEngine,
        binary: PathBuf,
        config_path: PathBuf,
        log_path: PathBuf,
        tun_pid_file: PathBuf,
        socks_port: u16,
        apply_net_shield: bool,
    ) -> Result<Self, String> {
        cleanup_stale_tun_pid(&tun_pid_file);
        let _ = fs::File::create(&log_path);

        #[cfg(target_os = "macos")]
        {
            if is_tun_helper_ready() {
                helper_start_tun_with_options(&config_path, &log_path, apply_net_shield)?;
                let deadline = Instant::now() + Duration::from_secs(15);
                let addr: SocketAddr = ([127, 0, 0, 1], socks_port).into();
                while Instant::now() < deadline {
                    if TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok() {
                        return Ok(Self {
                            engine,
                            binary,
                            config_path,
                            child: None,
                            elevated_pid: None,
                            tun_pid_file: Some(tun_pid_file),
                            uses_helper_daemon: true,
                        });
                    }
                    if !is_tun_helper_tunnel_running() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let tail = fs::read_to_string(&log_path).unwrap_or_default();
                let _ = helper_stop_tun_preserving_killswitch();
                return Err(format!(
                    "OS TUN failed to start on 127.0.0.1:{socks_port}. {}",
                    tail.lines().rev().take(5).collect::<Vec<_>>().join(" | ")
                ));
            }
        }

        #[cfg(target_os = "macos")]
        {
            let state_dir = config_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("/tmp"));
            let stop_file = state_dir.join("tun.stop");
            let tz_file = state_dir.join("desired-timezone");
            let _ = fs::remove_file(&stop_file);
            let _ = fs::remove_file(&tz_file);
            let supervisor_script = state_dir.join("tun-supervisor.sh");
            let script_body = build_macos_tun_supervisor_script(
                &binary,
                &config_path,
                &log_path,
                &tun_pid_file,
                &stop_file,
                &tz_file,
                &state_dir,
                apply_net_shield,
            );
            write_atomic(&supervisor_script, &script_body)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&supervisor_script, fs::Permissions::from_mode(0o700));
            }
            let sh_cmd = format!(
                "nohup /bin/sh '{}' > /dev/null 2>&1 < /dev/null &",
                escape_single(&supervisor_script.display().to_string()),
            );
            let osa = format!(
                "do shell script \"{}\" with administrator privileges",
                sh_cmd.replace('\\', "\\\\").replace('"', "\\\"")
            );
            let out = Command::new("osascript")
                .args(["-e", &osa])
                .output()
                .map_err(|e| format!("Failed to request OS TUN authorization: {e}"))?;
            if !out.status.success() {
                let err_txt = String::from_utf8_lossy(&out.stderr);
                return Err(if err_txt.contains("User canceled") || err_txt.contains("-128") {
                    "Administrator permission was cancelled (required for OS TUN). Disable OS TUN or retry."
                        .into()
                } else {
                    format!("OS TUN launch failed: {}", err_txt.trim())
                });
            }
            for _ in 0..20 {
                if tun_pid_file.is_file() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        }
        #[cfg(target_os = "windows")]
        {
            let ps = format!(
                "$p = Start-Process -FilePath '{}' -ArgumentList @('run','-c','{}') -Verb RunAs -WindowStyle Hidden -PassThru; $p.Id | Set-Content -Path '{}'",
                binary.display().to_string().replace('\'', "''"),
                config_path.display().to_string().replace('\'', "''"),
                tun_pid_file.display().to_string().replace('\'', "''"),
            );
            let mut cmd = Command::new("powershell.exe");
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
            hide_console_window(&mut cmd);
            let out = cmd
                .output()
                .map_err(|e| format!("Failed to request Windows UAC elevation for TUN: {e}"))?;
            if !out.status.success() {
                return Err("Administrator UAC permission was cancelled (required for Wintun). Disable OS TUN or retry.".into());
            }
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            return Err("OS TUN requires running perroute-cli daemon with CAP_NET_ADMIN or root.".into());
        }

        let pid = fs::read_to_string(&tun_pid_file)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        let deadline = Instant::now() + Duration::from_secs(18);
        let addr: SocketAddr = ([127, 0, 0, 1], socks_port).into();
        while Instant::now() < deadline {
            if TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok() {
                return Ok(Self {
                    engine,
                    binary,
                    config_path,
                    child: None,
                    elevated_pid: pid,
                    tun_pid_file: Some(tun_pid_file),
                    uses_helper_daemon: false,
                });
            }
            if let Some(p) = pid {
                if !is_pid_running(p) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        let tail = fs::read_to_string(&log_path).unwrap_or_default();
        if let Some(p) = pid {
            stop_elevated_pid(p);
        }
        let _ = fs::remove_file(&tun_pid_file);
        Err(format!(
            "OS TUN failed to start on 127.0.0.1:{socks_port}. {}",
            tail.lines().rev().take(5).collect::<Vec<_>>().join(" | ")
        ))
    }

    pub fn engine(&self) -> TunnelEngine {
        self.engine
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn is_alive(&mut self) -> bool {
        if let Some(child) = &mut self.child {
            return matches!(child.try_wait(), Ok(None));
        }
        #[cfg(target_os = "macos")]
        if self.uses_helper_daemon {
            return is_tun_helper_tunnel_running();
        }
        if let Some(pid) = self.elevated_pid {
            return is_pid_running(pid);
        }
        false
    }

    pub fn stop(&mut self) {
        if let Err(e) = self.stop_checked() {
            eprintln!("Tunnel cleanup failed: {e}");
        }
    }

    pub fn stop_checked(&mut self) -> Result<(), String> {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(target_os = "macos")]
        if self.uses_helper_daemon {
            helper_stop_tun()?;
            self.uses_helper_daemon = false;
            if let Some(pf) = self.tun_pid_file.take() {
                if let Some(dir) = pf.parent() {
                    let _ = fs::remove_file(dir.join("desired-timezone"));
                }
                let _ = fs::remove_file(pf);
            }
            return Ok(());
        }
        if let Some(pid) = self.elevated_pid.take() {
            if let Some(ref pf) = self.tun_pid_file {
                if let Some(dir) = pf.parent() {
                    let _ = fs::write(dir.join("tun.stop"), b"stop\n");
                    let deadline = Instant::now() + Duration::from_secs(12);
                    while Instant::now() < deadline {
                        if !is_pid_running(pid) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    let _ = fs::remove_file(dir.join("desired-timezone"));
                }
            }
            if is_pid_running(pid) {
                stop_elevated_pid(pid);
            }
        }
        if let Some(pf) = self.tun_pid_file.take() {
            let _ = fs::remove_file(pf);
        }
        Ok(())
    }

    /// Stops only the tunnel core and restores TZ/DNS while keeping any armed PF Kill Switch locked.
    pub fn stop_preserving_killswitch(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(target_os = "macos")]
        if self.uses_helper_daemon {
            self.uses_helper_daemon = false;
            let _ = helper_stop_tun_preserving_killswitch();
            if let Some(pf) = self.tun_pid_file.take() {
                if let Some(dir) = pf.parent() {
                    let _ = fs::remove_file(dir.join("desired-timezone"));
                }
                let _ = fs::remove_file(pf);
            }
            return;
        }
        self.stop();
    }
}

impl Drop for TunnelRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn is_core_available(engine: TunnelEngine, explicit: Option<&Path>) -> bool {
    resolve_core_binary(engine, explicit).is_ok()
}

pub fn resolve_core_binary(
    engine: TunnelEngine,
    explicit: Option<&Path>,
) -> Result<PathBuf, String> {
    let exe_name = match (engine, cfg!(target_os = "windows")) {
        (TunnelEngine::Xray, true) => "xray.exe",
        (TunnelEngine::Xray, false) => "xray",
        (TunnelEngine::SingBox, true) => "sing-box.exe",
        (TunnelEngine::SingBox, false) => "sing-box",
    };

    if let Some(p) = explicit {
        let fname = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let matches_engine = match engine {
            TunnelEngine::Xray => fname.contains("xray"),
            TunnelEngine::SingBox => fname.contains("sing-box"),
        };
        if matches_engine {
            if p.is_file() {
                return Ok(p.to_path_buf());
            }
            return Err(format!("Core executable not found: {}", p.display()));
        }
        if let Some(sibling) = p.parent().map(|dir| dir.join(exe_name)) {
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
    }
    if let Ok(env_path) = env::var("PERROUTE_CORE_PATH") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Ok(p);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(cur_exe) = env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            candidates.push(dir.join(exe_name));
        }
    }
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    match engine {
        TunnelEngine::Xray => {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                candidates.push(cwd.join("tools/xray/macos-arm64/xray"));
                candidates.push(cwd.join("../tools/xray/macos-arm64/xray"));
            }
            #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
            {
                candidates.push(cwd.join("tools/xray/macos-x64/xray"));
                candidates.push(cwd.join("../tools/xray/macos-x64/xray"));
            }
            #[cfg(target_os = "windows")]
            {
                candidates.push(cwd.join("tools/xray/xray.exe"));
                candidates.push(cwd.join("../tools/xray/xray.exe"));
            }
            #[cfg(target_os = "linux")]
            {
                candidates.push(cwd.join("tools/xray/linux/xray"));
                candidates.push(cwd.join("../tools/xray/linux/xray"));
            }
        }
        TunnelEngine::SingBox => {
            #[cfg(target_os = "windows")]
            {
                candidates.push(cwd.join("tools/sing-box/sing-box.exe"));
                candidates.push(cwd.join("../tools/sing-box/sing-box.exe"));
            }
            #[cfg(not(target_os = "windows"))]
            {
                candidates.push(cwd.join("tools/sing-box/sing-box"));
                candidates.push(cwd.join("../tools/sing-box/sing-box"));
                #[cfg(target_os = "macos")]
                if explicit.is_none() {
                    candidates.push(PathBuf::from(
                        "/Applications/PerRoute.app/Contents/Library/Engines/sing-box",
                    ));
                }
            }
        }
    }

    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let full = dir.join(exe_name);
            if full.is_file() {
                return Ok(full);
            }
        }
    }

    Err(format!(
        "{exe_name} is not installed/bundled. Switch Engine to Xray or install {exe_name}."
    ))
}

pub fn write_atomic(target: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create dir: {e}"))?;
    }
    let tmp = target.with_extension("tmp");
    fs::write(&tmp, content.as_bytes()).map_err(|e| format!("Cannot write temp file: {e}"))?;
    fs::rename(&tmp, target).map_err(|e| format!("Cannot replace {}: {e}", target.display()))
}

fn is_process_elevated() -> bool {
    #[cfg(unix)]
    {
        Command::new("id")
            .arg("-u")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("net");
        cmd.arg("session");
        hide_console_window(&mut cmd);
        cmd.output().is_ok_and(|o| o.status.success())
    }
}

fn is_pid_running(pid: u32) -> bool {
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
            || Command::new("ps")
                .args(["-p", &pid.to_string(), "-o", "pid="])
                .output()
                .is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("tasklist");
        cmd.args(["/FI", &format!("PID eq {pid}"), "/NH"]);
        hide_console_window(&mut cmd);
        cmd.output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
    }
}

fn stop_elevated_pid(pid: u32) {
    #[cfg(target_os = "macos")]
    {
        if !is_pid_running(pid) {
            return;
        }
        if Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
        {
            return;
        }
        let osa = format!(
            "do shell script \"kill -TERM {pid} 2>/dev/null || kill -KILL {pid} 2>/dev/null || true\" with administrator privileges"
        );
        let _ = Command::new("osascript").args(["-e", &osa]).status();
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        hide_console_window(&mut cmd);
        if !cmd.status().is_ok_and(|s| s.success()) {
            let ps = format!("Start-Process -FilePath 'taskkill' -ArgumentList '/PID {pid} /T /F' -Verb RunAs -WindowStyle Hidden -Wait");
            let mut psc = Command::new("powershell.exe");
            psc.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
            hide_console_window(&mut psc);
            let _ = psc.status();
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();
    }
}

fn cleanup_stale_tun_pid(pid_file: &Path) {
    if let Ok(raw) = fs::read_to_string(pid_file) {
        if let Ok(pid) = raw.trim().parse::<u32>() {
            if is_pid_running(pid) {
                stop_elevated_pid(pid);
            }
        }
        let _ = fs::remove_file(pid_file);
    }
}

#[cfg(target_os = "macos")]
fn build_macos_tun_supervisor_script(
    binary: &Path,
    config_path: &Path,
    log_path: &Path,
    pid_file: &Path,
    stop_file: &Path,
    tz_file: &Path,
    state_dir: &Path,
    apply_net_shield: bool,
) -> String {
    let bin = escape_single(&binary.display().to_string());
    let cfg = escape_single(&config_path.display().to_string());
    let log = escape_single(&log_path.display().to_string());
    let pidf = escape_single(&pid_file.display().to_string());
    let stopf = escape_single(&stop_file.display().to_string());
    let tzf = escape_single(&tz_file.display().to_string());
    let bak = escape_single(&state_dir.join("tun-net-backup").display().to_string());
    format!(
        r#"#!/bin/sh
set -u
SB_BIN='{bin}'
SB_CFG='{cfg}'
SB_LOG='{log}'
PID_FILE='{pidf}'
STOP_FILE='{stopf}'
TZ_FILE='{tzf}'
BAK_DIR='{bak}'
SB_PID=""
ORIG_TZ=""
if {apply_net_shield}; then ORIG_TZ=$(readlink /etc/localtime 2>/dev/null || true); fi

rm -rf "$BAK_DIR"
mkdir -p "$BAK_DIR"
echo "$$" > "$PID_FILE"

list_hw_services() {{
  networksetup -listallnetworkservices 2>/dev/null | sed '1d' | while IFS= read -r svc; do
    case "$svc" in
      ""|"*"*) continue ;;
    esac
    low=$(printf '%s' "$svc" | tr '[:upper:]' '[:lower:]')
    case "$low" in
      *tailscale*|*wireguard*|*openvpn*|*vpn*|*happ*|*sing-box*|*clash*|*utun*) continue ;;
    esac
    printf '%s\n' "$svc"
  done
}}

cleanup() {{
  if [ -n "$SB_PID" ]; then
    kill -TERM "$SB_PID" >/dev/null 2>&1 || true
    wait "$SB_PID" >/dev/null 2>&1 || true
  fi
  if [ -n "$ORIG_TZ" ] && [ -e "$ORIG_TZ" ]; then
    ln -sf "$ORIG_TZ" /etc/localtime >/dev/null 2>&1 || true
  fi
  for nf in "$BAK_DIR"/*.name; do
    [ -f "$nf" ] || continue
    svc=$(cat "$nf")
    base=${{nf%.name}}
    if [ -f "$base.dns" ]; then
      dns_raw=$(cat "$base.dns")
      case "$dns_raw" in
        *"There aren't any DNS Servers"*|"") networksetup -setdnsservers "$svc" Empty >/dev/null 2>&1 || true ;;
        *) set -- $dns_raw; networksetup -setdnsservers "$svc" "$@" >/dev/null 2>&1 || true ;;
      esac
    fi
    if [ -f "$base.v6" ]; then
      v6=$(cat "$base.v6")
      case "$v6" in
        *Off*) networksetup -setv6off "$svc" >/dev/null 2>&1 || true ;;
        *LinkLocal*) networksetup -setv6linklocal "$svc" >/dev/null 2>&1 || true ;;
        *) networksetup -setv6automatic "$svc" >/dev/null 2>&1 || true ;;
      esac
    fi
  done
  dscacheutil -flushcache >/dev/null 2>&1 || true
  killall -HUP mDNSResponder >/dev/null 2>&1 || true
  rm -rf "$BAK_DIR" "$PID_FILE" "$STOP_FILE" "$TZ_FILE"
}}
trap cleanup EXIT INT TERM

# Serialize host changes with cleanup so a short connection cannot leave a background writer.
"$SB_BIN" run -c "$SB_CFG" > "$SB_LOG" 2>&1 &
SB_PID=$!

if {apply_net_shield}; then
  idx=0
  list_hw_services | while IFS= read -r svc; do
    idx=$((idx + 1))
    printf '%s' "$svc" > "$BAK_DIR/$idx.name"
    networksetup -getdnsservers "$svc" 2>/dev/null > "$BAK_DIR/$idx.dns" || true
    networksetup -getinfo "$svc" 2>/dev/null | awk -F': ' '/^IPv6:/{{print $2; exit}}' > "$BAK_DIR/$idx.v6" || true
    networksetup -setdnsservers "$svc" 1.1.1.1 >/dev/null 2>&1 || true
    networksetup -setv6off "$svc" >/dev/null 2>&1 || true
  done
  dscacheutil -flushcache >/dev/null 2>&1 || true
  killall -HUP mDNSResponder >/dev/null 2>&1 || true
fi

LAST_TZ=""
while kill -0 "$SB_PID" >/dev/null 2>&1; do
  if [ -f "$STOP_FILE" ]; then
    break
  fi
  if {apply_net_shield} && [ -f "$TZ_FILE" ]; then
    want=$(tr -d ' \r\n' < "$TZ_FILE" 2>/dev/null || true)
    if [ -n "$want" ] && [ "$want" != "$LAST_TZ" ] && [ -f "/var/db/timezone/zoneinfo/$want" ]; then
      ln -sf "/var/db/timezone/zoneinfo/$want" /etc/localtime >/dev/null 2>&1 || true
      systemsetup -settimezone "$want" >/dev/null 2>&1 || true
      LAST_TZ="$want"
    fi
  fi
  sleep 0.3
done
"#
    )
}

#[cfg(target_os = "macos")]
pub fn is_tun_helper_ready() -> bool {
    if crate::browser_only() || cfg!(test) {
        return false;
    }
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let Ok(mut s) = UnixStream::connect(MACOS_TUN_SOCK_PATH) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(400)));
    if s.write_all(b"{\"action\":\"ping\"}\n").is_err() {
        return false;
    }
    let mut buf = [0u8; 256];
    matches!(s.read(&mut buf), Ok(n) if String::from_utf8_lossy(&buf[..n]).contains("\"ok\":true"))
}

#[cfg(not(target_os = "macos"))]
pub fn is_tun_helper_ready() -> bool {
    false
}

#[cfg(target_os = "macos")]
fn tun_helper_rpc(payload: &str) -> Result<String, String> {
    if crate::browser_only() {
        return Err("Browser helper cannot control the system tunnel".into());
    }
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let mut s = UnixStream::connect(MACOS_TUN_SOCK_PATH)
        .map_err(|e| format!("TUN helper unavailable: {e}"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(25)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(3)));
    s.write_all(payload.as_bytes())
        .map_err(|e| format!("TUN helper write error: {e}"))?;
    s.write_all(b"\n")
        .map_err(|e| format!("TUN helper newline error: {e}"))?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).map_err(|e| format!("TUN helper read error: {e}"))?;
    if resp.contains("\"ok\":true") {
        Ok(resp)
    } else {
        Err(format!("TUN helper error: {}", resp.trim()))
    }
}

/// Best-effort detection of the Mac's active physical DNS IPv4 server so direct-mode DNS
/// inside TUN uses the local router/ISP DNS without looping back into `utun` or depending on `1.1.1.1`.
#[cfg(target_os = "macos")]
pub fn detect_macos_primary_dns_ip() -> Option<String> {
    if cfg!(test) {
        return None;
    }
    let out = Command::new("/usr/sbin/scutil").arg("--dns").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("nameserver[0]") {
            if let Some((_, ip_raw)) = rest.split_once(':') {
                let ip = ip_raw.trim();
                if let Ok(std::net::IpAddr::V4(v4)) = ip.parse::<std::net::IpAddr>() {
                    if !v4.is_loopback()
                        && !v4.is_link_local()
                        && !v4.octets().starts_with(&[172, 19])
                    {
                        return Some(ip.to_string());
                    }
                }
            }
        }
    }
    None
}

#[cfg(not(target_os = "macos"))]
pub fn detect_macos_primary_dns_ip() -> Option<String> {
    None
}

// (is_tun_helper_tunnel_running moved below with #[cfg] guards)

#[cfg(target_os = "macos")]
pub fn helper_start_tun(config_path: &Path, log_path: &Path) -> Result<(), String> {
    helper_start_tun_with_options(config_path, log_path, true)
}

#[cfg(target_os = "macos")]
pub fn helper_start_tun_with_options(
    config_path: &Path,
    log_path: &Path,
    apply_net_shield: bool,
) -> Result<(), String> {
    let req = perroute_core::json_mini::JsonValue::obj(vec![
        ("action", perroute_core::json_mini::JsonValue::Str("start".into())),
        (
            "ownerPid",
            perroute_core::json_mini::JsonValue::Number(std::process::id() as i64),
        ),
        (
            "configPath",
            perroute_core::json_mini::JsonValue::Str(config_path.display().to_string()),
        ),
        (
            "logPath",
            perroute_core::json_mini::JsonValue::Str(log_path.display().to_string()),
        ),
        (
            "applyNetShield",
            perroute_core::json_mini::JsonValue::Bool(apply_net_shield),
        ),
    ])
    .to_pretty_string()
    .replace('\n', " ");
    tun_helper_rpc(&req).map(|_| ())
}

#[cfg(not(target_os = "macos"))]
pub fn helper_start_tun(_config_path: &Path, _log_path: &Path) -> Result<(), String> {
    Err("Kernel TUN helper is only supported on macOS".into())
}

#[cfg(not(target_os = "macos"))]
pub fn helper_start_tun_with_options(
    _config_path: &Path,
    _log_path: &Path,
    _apply_net_shield: bool,
) -> Result<(), String> {
    Err("Kernel TUN helper is only supported on macOS".into())
}

#[cfg(target_os = "macos")]
pub fn helper_set_timezone(tz: &str) {
    if !is_tun_helper_ready() {
        return;
    }
    let req = perroute_core::json_mini::JsonValue::obj(vec![
        ("action", perroute_core::json_mini::JsonValue::Str("set-tz".into())),
        ("timezone", perroute_core::json_mini::JsonValue::Str(tz.into())),
    ])
    .to_pretty_string()
    .replace('\n', " ");
    let _ = tun_helper_rpc(&req);
}

#[cfg(not(target_os = "macos"))]
pub fn helper_set_timezone(_tz: &str) {}

#[cfg(target_os = "macos")]
pub fn helper_stop_tun() -> Result<(), String> {
    tun_helper_rpc("{\"action\":\"stop\"}").map(|_| ())
}

#[cfg(not(target_os = "macos"))]
pub fn helper_stop_tun() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn is_tun_helper_tunnel_running() -> bool {
    if cfg!(test) {
        return false;
    }
    tun_helper_rpc("{\"action\":\"ping\"}")
        .is_ok_and(|r| r.contains("\"running\":true"))
}

#[cfg(not(target_os = "macos"))]
pub fn is_tun_helper_tunnel_running() -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn helper_stop_tun_preserving_killswitch() -> Result<(), String> {
    tun_helper_rpc("{\"action\":\"stop\",\"preserveKillswitch\":true}").map(|_| ())
}

#[cfg(not(target_os = "macos"))]
pub fn helper_stop_tun_preserving_killswitch() -> Result<(), String> {
    Ok(())
}

pub fn start_split_killswitch_tun(config_path: &Path, log_path: &Path, socks_port: u16) -> Result<(), String> {
    if !is_tun_helper_ready() {
        return Err("1-Time Kernel Service not installed".into());
    }
    let _ = fs::File::create(log_path);
    helper_start_tun_with_options(config_path, log_path, false)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let addr: SocketAddr = ([127, 0, 0, 1], socks_port).into();
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok() {
            return Ok(());
        }
        if !is_tun_helper_tunnel_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let tail = fs::read_to_string(log_path).unwrap_or_default();
    let _ = helper_stop_tun_preserving_killswitch();
    Err(format!(
        "Split Kill-Switch TUN failed to boot: {}",
        tail.lines().rev().take(4).collect::<Vec<_>>().join(" | ")
    ))
}

#[cfg(target_os = "macos")]
pub(crate) fn owned_tun_interfaces(ifconfig: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = None;
    for line in ifconfig.lines() {
        if !line.starts_with(char::is_whitespace) {
            current = line.split_once(':').map(|(name, _)| name).filter(|n| n.starts_with("utun"));
        } else if line.split_whitespace().take(2).eq(["inet", "172.19.0.1"]) {
            if let Some(name) = current.take() {
                result.push(name.to_owned());
            }
        }
    }
    result
}

/// Builds strict, fail-closed macOS `pf` anchor rules (`com.apple/perroute`) allowing only loopback,
/// `utun` tunnel interfaces, DHCP, optional RFC1918 LAN, and explicit upstream VPN endpoints.
pub fn render_macos_pf_killswitch_rules(
    utun_ifaces: &[String],
    allowed_endpoints: &[(String, u16)],
    allow_lan: bool,
) -> String {
    use std::collections::BTreeSet;
    use std::net::IpAddr;

    let mut utuns = BTreeSet::new();
    for iface in utun_ifaces {
        let clean = iface.trim();
        if clean.starts_with("utun")
            && (5..=10).contains(&clean.len())
            && clean[4..].bytes().all(|b| b.is_ascii_digit())
        {
            utuns.insert(clean.to_string());
        }
    }
    let utun_list = utuns.into_iter().collect::<Vec<_>>().join(" ");

    let mut rules = vec![
        "pass quick on lo0 all".to_string(),
        "pass quick from 127.0.0.0/8 to 127.0.0.0/8".to_string(),
        "pass quick inet6 from ::1 to ::1".to_string(),
        "pass out quick proto udp from any port 68 to any port 67".to_string(),
        "pass out quick proto udp from any port 67 to any port 68".to_string(),
    ];

    if !utun_list.is_empty() {
        rules.push(format!("pass quick on {{ {utun_list} }} all"));
    }
    if allow_lan {
        for cidr in ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16"] {
            rules.push(format!("pass out quick inet from any to {cidr}"));
        }
        rules.push("pass out quick inet6 from any to fe80::/10".to_string());
    }

    let mut seen_ep = BTreeSet::new();
    for (host, port) in allowed_endpoints {
        if *port == 0 {
            continue;
        }
        let Ok(ip) = host.trim().parse::<IpAddr>() else {
            continue;
        };
        if ip.is_loopback() || !seen_ep.insert((ip, *port)) {
            continue;
        }
        match ip {
            IpAddr::V4(v4) => {
                rules.push(format!(
                    "pass out quick inet proto {{ tcp udp }} from any to {v4} port {port}"
                ));
            }
            IpAddr::V6(v6) => {
                rules.push(format!(
                    "pass out quick inet6 proto {{ tcp udp }} from any to {v6} port {port}"
                ));
            }
        }
    }

    rules.push("block drop out quick inet all".to_string());
    rules.push("block drop out quick inet6 all".to_string());
    rules.join("\n") + "\n"
}

#[cfg(target_os = "macos")]
pub fn helper_arm_killswitch(endpoints: &[(String, u16)], allow_lan: bool) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    use perroute_core::json_mini::JsonValue;
    let ep_arr = endpoints
        .iter()
        .map(|(ip, port)| {
            JsonValue::obj(vec![
                ("ip", JsonValue::Str(ip.clone())),
                ("port", JsonValue::Number(*port as i64)),
            ])
        })
        .collect();
    let req = JsonValue::obj(vec![
        ("action", JsonValue::Str("arm-killswitch".into())),
        ("ownerPid", JsonValue::Number(std::process::id() as i64)),
        ("allowLan", JsonValue::Bool(allow_lan)),
        ("endpoints", JsonValue::Array(ep_arr)),
    ])
    .to_pretty_string()
    .replace('\n', " ");
    tun_helper_rpc(&req).map(|_| ())
}

#[cfg(not(target_os = "macos"))]
pub fn helper_arm_killswitch(_endpoints: &[(String, u16)], _allow_lan: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn helper_disarm_killswitch() -> Result<(), String> {
    if crate::browser_only() || cfg!(test) || !Path::new(MACOS_TUN_SOCK_PATH).exists() {
        return Ok(());
    }
    match tun_helper_rpc("{\"action\":\"disarm-killswitch\"}") {
        Ok(_) => Ok(()),
        Err(e) if e.contains("Unknown action") => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn helper_disarm_killswitch() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn is_killswitch_pf_active() -> bool {
    if cfg!(test) {
        return false;
    }
    tun_helper_rpc("{\"action\":\"ping\"}")
        .is_ok_and(|r| r.contains("\"killswitchActive\":true"))
}

#[cfg(not(target_os = "macos"))]
pub fn is_killswitch_pf_active() -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn install_macos_tun_helper(cli_bin: &Path, sing_box_bin: &Path) -> Result<(), String> {
    if !cli_bin.is_file() || !sing_box_bin.is_file() {
        return Err("Missing perroute-cli or sing-box binary for helper install".into());
    }
    let plist_body = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.perroute.tun</string>
  <key>ProgramArguments</key>
  <array>
    <string>/Library/Application Support/PerRoute/bin/perroute-cli</string>
    <string>tun-helper</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>/var/log/perroute-tun-helper.log</string>
  <key>StandardErrorPath</key>
  <string>/var/log/perroute-tun-helper.log</string>
</dict>
</plist>
"#;
    let tmp_plist = std::env::temp_dir().join("dev.perroute.tun.plist");
    write_atomic(&tmp_plist, plist_body)?;
    let cmd = format!(
        "mkdir -p '/Library/Application Support/PerRoute/bin' && \
         cp -f '{}' '/Library/Application Support/PerRoute/bin/perroute-cli' && \
         cp -f '{}' '/Library/Application Support/PerRoute/bin/sing-box' && \
         chown -R root:wheel '/Library/Application Support/PerRoute' && \
         chmod 755 '/Library/Application Support/PerRoute/bin/perroute-cli' '/Library/Application Support/PerRoute/bin/sing-box' && \
         cp -f '{}' '/Library/LaunchDaemons/dev.perroute.tun.plist' && \
         chown root:wheel '/Library/LaunchDaemons/dev.perroute.tun.plist' && \
         chmod 644 '/Library/LaunchDaemons/dev.perroute.tun.plist' && \
         launchctl bootout system '/Library/LaunchDaemons/dev.perroute.tun.plist' 2>/dev/null || true && \
         launchctl bootstrap system '/Library/LaunchDaemons/dev.perroute.tun.plist'",
        escape_single(&cli_bin.display().to_string()),
        escape_single(&sing_box_bin.display().to_string()),
        escape_single(&tmp_plist.display().to_string()),
    );
    let osa = format!(
        "do shell script \"{}\" with administrator privileges",
        cmd.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let out = Command::new("osascript")
        .args(["-e", &osa])
        .output()
        .map_err(|e| format!("Failed to install macOS TUN helper: {e}"))?;
    let _ = fs::remove_file(&tmp_plist);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(if err.contains("User canceled") || err.contains("-128") {
            "Administrator permission cancelled.".into()
        } else {
            format!("TUN helper install failed: {}", err.trim())
        });
    }
    for _ in 0..40 {
        if is_tun_helper_ready() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("TUN helper installed but socket did not come up in time.".into())
}

#[cfg(not(target_os = "macos"))]
pub fn install_macos_tun_helper(_cli_bin: &Path, _sing_box_bin: &Path) -> Result<(), String> {
    Err("macOS TUN helper is only supported on macOS.".into())
}

#[cfg(target_os = "macos")]
pub fn run_macos_tun_helper_daemon() -> Result<(), String> {
    use perroute_core::json_mini::{parse_json, JsonValue};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let _ = fs::remove_file(MACOS_TUN_SOCK_PATH);
    let listener = UnixListener::bind(MACOS_TUN_SOCK_PATH)
        .map_err(|e| format!("Bind {MACOS_TUN_SOCK_PATH} failed: {e}"))?;
    let _ = fs::set_permissions(MACOS_TUN_SOCK_PATH, fs::Permissions::from_mode(0o666));

    struct HelperState {
        child: Option<Child>,
        orig_tz_link: Option<String>,
        dns_backups: Vec<(String, String, String)>,
        pf_token: Option<String>,
        pf_active: bool,
        owner_pid: Option<u32>,
    }

    let mut st = HelperState {
        child: None,
        orig_tz_link: None,
        dns_backups: Vec::new(),
        pf_token: None,
        pf_active: false,
        owner_pid: None,
    };

    fn is_owner_alive(pid: u32) -> bool {
        Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    const PF_ANCHOR: &str = "com.apple/perroute";
    const HELPER_RESTORE_PATH: &str = "/Library/Application Support/PerRoute/helper-restore-state.json";

    fn persist_helper_restore_state(st: &HelperState) -> bool {
        if st.orig_tz_link.is_none() && st.dns_backups.is_empty() {
            let _ = fs::remove_file(HELPER_RESTORE_PATH);
            return true;
        }
        let dns_arr = st
            .dns_backups
            .iter()
            .map(|(svc, dns, v6)| {
                JsonValue::obj(vec![
                    ("svc", JsonValue::Str(svc.clone())),
                    ("dns", JsonValue::Str(dns.clone())),
                    ("v6", JsonValue::Str(v6.clone())),
                ])
            })
            .collect();
        let obj = JsonValue::obj(vec![
            (
                "origTzLink",
                st.orig_tz_link
                    .as_ref()
                    .map(|s| JsonValue::Str(s.clone()))
                    .unwrap_or(JsonValue::Null),
            ),
            ("dnsBackups", JsonValue::Array(dns_arr)),
        ]);
        write_atomic(Path::new(HELPER_RESTORE_PATH), &obj.to_pretty_string()).is_ok()
    }

    fn load_helper_restore_state(st: &mut HelperState) {
        let Ok(raw) = fs::read_to_string(HELPER_RESTORE_PATH) else {
            return;
        };
        let Ok(json) = parse_json(&raw) else {
            return;
        };
        if st.orig_tz_link.is_none() {
            st.orig_tz_link = json
                .get("origTzLink")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .filter(|s| !s.is_empty());
        }
        if st.dns_backups.is_empty() {
            if let Some(JsonValue::Array(items)) = json.get("dnsBackups") {
                for item in items {
                    let Some(svc) = item.get("svc").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let dns = item.get("dns").and_then(|v| v.as_str()).unwrap_or("");
                    let v6 = item.get("v6").and_then(|v| v.as_str()).unwrap_or("");
                    st.dns_backups.push((svc.to_string(), dns.to_string(), v6.to_string()));
                }
            }
        }
    }

    fn tunnel_interfaces(st: &HelperState) -> Vec<String> {
        if st.child.is_none() {
            return Vec::new();
        }
        let Ok(out) = Command::new("/sbin/ifconfig").arg("-a").output() else {
            return Vec::new();
        };
        owned_tun_interfaces(&String::from_utf8_lossy(&out.stdout))
    }

    fn arm_pf_killswitch(
        st: &mut HelperState,
        endpoints: &[(String, u16)],
        allow_lan: bool,
    ) -> Result<(), String> {
        let interfaces = if endpoints.is_empty() { Vec::new() } else { tunnel_interfaces(st) };
        let rules = render_macos_pf_killswitch_rules(&interfaces, endpoints, allow_lan);
        let mut child = Command::new("/sbin/pfctl")
            .args(["-a", PF_ANCHOR, "-f", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("pfctl spawn failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(rules.as_bytes());
        }
        let out = child
            .wait_with_output()
            .map_err(|e| format!("pfctl anchor wait failed: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("pfctl anchor load failed: {}", err.trim()));
        }

        if st.pf_token.is_none() {
            if let Ok(en) = Command::new("/sbin/pfctl").arg("-E").output() {
                if !en.status.success() {
                    disarm_pf_killswitch(st);
                    return Err("PF could not be enabled".into());
                }
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&en.stdout),
                    String::from_utf8_lossy(&en.stderr)
                );
                if let Some(tok) = text.lines().find_map(|line| {
                    line.split_once("Token :")
                        .map(|(_, rhs)| rhs.trim().to_string())
                        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
                }) {
                    st.pf_token = Some(tok);
                }
            } else {
                disarm_pf_killswitch(st);
                return Err("Could not start pfctl".into());
            }
        }
        st.pf_active = true;
        Ok(())
    }

    fn disarm_pf_killswitch(st: &mut HelperState) -> bool {
        let flushed = Command::new("/sbin/pfctl")
            .args(["-a", PF_ANCHOR, "-F", "all"])
            .output()
            .is_ok_and(|out| out.status.success());
        if !flushed {
            st.pf_active = true;
            return false;
        }
        if let Some(tok) = st.pf_token.take() {
            let _ = Command::new("/sbin/pfctl")
                .args(["-X", &tok])
                .output();
        }
        st.pf_active = false;
        true
    }

    // Clear any stale anchor and restore leftover DNS/IPv6/TZ state from a prior crash/reboot.
    disarm_pf_killswitch(&mut st);
    load_helper_restore_state(&mut st);
    if st.orig_tz_link.is_some() || !st.dns_backups.is_empty() {
        stop_and_restore(&mut st);
    }

    fn mac_hw_services() -> Vec<String> {
        let Ok(out) = Command::new("networksetup")
            .arg("-listallnetworkservices")
            .output()
        else {
            return Vec::new();
        };
        let mut res = Vec::new();
        for line in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
            let s = line.trim();
            if s.is_empty() || s.starts_with('*') {
                continue;
            }
            let low = s.to_ascii_lowercase();
            if low.contains("tailscale")
                || low.contains("wireguard")
                || low.contains("openvpn")
                || low.contains("vpn")
                || low.contains("happ")
                || low.contains("sing-box")
                || low.contains("clash")
                || low.contains("utun")
            {
                continue;
            }
            res.push(s.to_string());
        }
        res
    }

    fn apply_helper_net_shield(st: &mut HelperState) {
        if st.orig_tz_link.is_none() {
            if let Ok(target) = fs::read_link("/etc/localtime") {
                st.orig_tz_link = Some(target.to_string_lossy().into_owned());
            }
        }
        if st.dns_backups.is_empty() {
            for svc in mac_hw_services() {
                let read = |command: &str| {
                    let output = Command::new("networksetup").args([command, &svc]).output().ok()?;
                    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                };
                let (Some(dns), Some(info)) = (read("-getdnsservers"), read("-getinfo")) else {
                    continue;
                };
                let Some(v6) = info.lines().find_map(|l| l.trim().strip_prefix("IPv6:").map(str::trim)) else {
                    continue;
                };
                // Never overwrite manual IPv6 addresses or an unreadable DNS configuration.
                if !matches!(v6, "Off" | "Automatic" | "LinkLocal")
                    || (!dns.starts_with("There aren't any DNS Servers")
                        && !dns.split_whitespace().all(|ip| ip.parse::<std::net::IpAddr>().is_ok())) {
                    continue;
                }
                st.dns_backups.push((svc.clone(), dns, v6.to_owned()));
                if !persist_helper_restore_state(st) {
                    st.dns_backups.pop();
                    continue;
                }
                let _ = Command::new("networksetup")
                    .args(["-setdnsservers", &svc, "1.1.1.1"])
                    .status();
                let _ = Command::new("networksetup")
                    .args(["-setv6off", &svc])
                    .status();
            }
            let _ = Command::new("dscacheutil").arg("-flushcache").status();
            let _ = Command::new("killall").args(["-HUP", "mDNSResponder"]).status();
        }
        persist_helper_restore_state(st);
    }

    fn stop_and_restore(st: &mut HelperState) {
        if let Some(mut child) = st.child.take() {
            if matches!(child.try_wait(), Ok(None)) {
                // Give sing-box time to remove its own routes before forcing exit.
                let _ = Command::new("/bin/kill").args(["-TERM", &child.id().to_string()]).status();
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if !matches!(child.try_wait(), Ok(Some(_))) {
                    let _ = child.kill();
                }
            }
            let _ = child.wait();
        }
        let had_tz = st.orig_tz_link.is_some();
        if let Some(orig) = st.orig_tz_link.take() {
            let p = Path::new(&orig);
            if p.exists() {
                let _ = std::os::unix::fs::symlink(p, "/etc/localtime.tmp")
                    .and_then(|_| fs::rename("/etc/localtime.tmp", "/etc/localtime"));
                if let Some(tz_name) = orig.split("zoneinfo/").nth(1).map(str::trim).filter(|s| !s.is_empty()) {
                    let _ = Command::new("systemsetup")
                        .args(["-settimezone", tz_name])
                        .status();
                }
            }
        }
        let had_dns = !st.dns_backups.is_empty();
        st.dns_backups.retain(|(svc, dns, v6)| {
            let mut args = vec!["-setdnsservers", svc.as_str()];
            if dns.is_empty() || dns.contains("There aren't any DNS Servers") {
                args.push("Empty");
            } else {
                args.extend(dns.split_whitespace());
            }
            let restored_dns = Command::new("networksetup").args(args).status().is_ok_and(|s| s.success());
            let mode = match v6.as_str() {
                "Off" => "-setv6off",
                "LinkLocal" => "-setv6linklocal",
                _ => "-setv6automatic",
            };
            let restored_v6 = Command::new("networksetup").args([mode, svc]).status().is_ok_and(|s| s.success());
            !restored_dns || !restored_v6
        });
        if had_dns || had_tz {
            let _ = Command::new("dscacheutil").arg("-flushcache").status();
            let _ = Command::new("killall").args(["-HUP", "mDNSResponder"]).status();
        }
        persist_helper_restore_state(st);
    }

    let _ = listener.set_nonblocking(true);
    let mut next_check = Instant::now();
    let mut dead_owner_ticks: u8 = 0;

    loop {
        if Instant::now() >= next_check {
            next_check = Instant::now() + Duration::from_millis(1500);
            // Anti-brick safeguard: if owner Egress daemon exited or crashed without cleanup,
            // automatically release PF Firewall Lock, stop root TUN, and restore host DNS/IPv6/TZ.
            if let Some(pid) = st.owner_pid {
                if is_owner_alive(pid) {
                    dead_owner_ticks = 0;
                } else {
                    dead_owner_ticks = dead_owner_ticks.saturating_add(1);
                    if dead_owner_ticks >= 2 {
                        stop_and_restore(&mut st);
                        if disarm_pf_killswitch(&mut st) {
                            st.owner_pid = None;
                        }
                        dead_owner_ticks = 0;
                    }
                }
            }
            if st.child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None))) {
                stop_and_restore(&mut st);
            }
        }
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        };
        // The helper runs as root. Accept requests only from root or the active
        // macOS console account, using credentials supplied by the kernel.
        use std::os::unix::fs::MetadataExt;
        use std::os::fd::AsRawFd;
        extern "C" {
            fn getpeereid(fd: i32, uid: *mut u32, gid: *mut u32) -> i32;
        }
        let (mut uid, mut gid) = (0u32, 0u32);
        if unsafe { getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0
            || (uid != 0 && !fs::metadata("/dev/console").is_ok_and(|m| m.uid() == uid)) {
            continue;
        }
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let mut line = String::new();
        {
            let mut reader = BufReader::new(&stream);
            let _ = reader.read_line(&mut line);
        }
        let parsed = match parse_json(line.trim()) {
            Ok(v) => v,
            Err(e) => {
                let _ = stream.write_all(format!("{{\"ok\":false,\"error\":\"{e}\"}}\n").as_bytes());
                continue;
            }
        };
        let action = parsed.get("action").and_then(|v| v.as_str()).unwrap_or("");
        match action {
            "ping" => {
                let running = st
                    .child
                    .as_mut()
                    .is_some_and(|c| matches!(c.try_wait(), Ok(None)));
                if !running && st.child.is_some() {
                    // Core exited unexpectedly: restore TZ/DNS cache, but preserve PF kill switch lock!
                    stop_and_restore(&mut st);
                }
                let _ = stream.write_all(
                    format!(
                        "{{\"ok\":true,\"running\":{running},\"killswitchActive\":{}}}\n",
                        st.pf_active
                    )
                    .as_bytes(),
                );
            }
            "arm-killswitch" => {
                if let Some(pid) = parsed.get("ownerPid").and_then(|v| v.as_i64()).and_then(|n| u32::try_from(n).ok()) {
                    st.owner_pid = Some(pid);
                    dead_owner_ticks = 0;
                }
                let allow_lan = parsed
                    .get("allowLan")
                    .is_some_and(|v| matches!(v, JsonValue::Bool(true)));
                let mut endpoints = Vec::new();
                if let Some(JsonValue::Array(items)) = parsed.get("endpoints") {
                    for item in items {
                        let Some(ip) = item.get("ip").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let Some(port) = item.get("port").and_then(|v| v.as_i64()).and_then(|n| u16::try_from(n).ok()) else {
                            continue;
                        };
                        endpoints.push((ip.to_string(), port));
                    }
                }
                match arm_pf_killswitch(&mut st, &endpoints, allow_lan) {
                    Ok(()) => {
                        let _ = stream.write_all(b"{\"ok\":true}\n");
                    }
                    Err(e) => {
                        let _ = stream.write_all(
                            JsonValue::obj(vec![
                                ("ok", JsonValue::Bool(false)),
                                ("error", JsonValue::Str(e)),
                            ])
                            .to_pretty_string()
                            .as_bytes(),
                        );
                    }
                }
            }
            "disarm-killswitch" => {
                if disarm_pf_killswitch(&mut st) {
                    let _ = stream.write_all(b"{\"ok\":true}\n");
                } else {
                    let _ = stream.write_all(b"{\"ok\":false,\"error\":\"PF unlock failed\"}\n");
                }
            }
            "start" => {
                if let Some(pid) = parsed.get("ownerPid").and_then(|v| v.as_i64()).and_then(|n| u32::try_from(n).ok()) {
                    st.owner_pid = Some(pid);
                    dead_owner_ticks = 0;
                }
                stop_and_restore(&mut st);
                if !st.dns_backups.is_empty() {
                    let _ = stream.write_all(b"{\"ok\":false,\"error\":\"Previous DNS or IPv6 restoration is incomplete\"}\n");
                    continue;
                }
                let cfg_raw = parsed.get("configPath").and_then(|v| v.as_str()).unwrap_or("");

                let cfg_path = Path::new(cfg_raw);
                if cfg_raw.is_empty()
                    || !cfg_path.is_file()
                    || cfg_path.file_name().and_then(|s| s.to_str()) != Some("active-config.json")
                {
                    let _ = stream.write_all(b"{\"ok\":false,\"error\":\"Invalid configPath\"}\n");
                    continue;
                }
                let sb = Path::new("/Library/Application Support/PerRoute/bin/sing-box");
                // Never truncate a user-supplied path with root privileges.
                let mut cmd = Command::new(sb);
                cmd.args(["run", "-c", cfg_raw]);
                cmd.stdout(Stdio::null()).stderr(Stdio::null());
                match cmd.spawn() {
                    Ok(mut child) => {
                        std::thread::sleep(Duration::from_millis(80));
                        if let Ok(Some(exit_st)) = child.try_wait() {
                            let msg = format!("sing-box exited immediately ({exit_st})");
                            let _ = stream.write_all(
                                JsonValue::obj(vec![
                                    ("ok", JsonValue::Bool(false)),
                                    ("error", JsonValue::Str(msg)),
                                ])
                                .to_pretty_string()
                                .as_bytes(),
                            );
                            continue;
                        }
                        st.child = Some(child);
                        let apply_shield = !matches!(
                            parsed.get("applyNetShield"),
                            Some(JsonValue::Bool(false))
                        );
                        if apply_shield {
                            apply_helper_net_shield(&mut st);
                        }
                        let _ = stream.write_all(b"{\"ok\":true}\n");
                    }
                    Err(e) => {
                        let _ = stream.write_all(
                            JsonValue::obj(vec![
                                ("ok", JsonValue::Bool(false)),
                                ("error", JsonValue::Str(format!("sing-box spawn error: {e}"))),
                            ])
                            .to_pretty_string()
                            .as_bytes(),
                        );
                    }
                }
            }
            "set-tz" => {
                let tz = parsed.get("timezone").and_then(|v| v.as_str()).unwrap_or("").trim();
                let valid = !tz.is_empty()
                    && !tz.contains("..")
                    && tz.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'/' | b'+' | b'-'));
                let zone_path = PathBuf::from(format!("/var/db/timezone/zoneinfo/{tz}"));
                if valid && zone_path.is_file() {
                    if st.orig_tz_link.is_none() {
                        if let Ok(t) = fs::read_link("/etc/localtime") {
                            st.orig_tz_link = Some(t.to_string_lossy().into_owned());
                            persist_helper_restore_state(&st);
                        }
                    }
                    let _ = std::os::unix::fs::symlink(&zone_path, "/etc/localtime.tmp")
                        .and_then(|_| fs::rename("/etc/localtime.tmp", "/etc/localtime"));
                    let _ = Command::new("systemsetup")
                        .args(["-settimezone", tz])
                        .status();
                    let _ = stream.write_all(b"{\"ok\":true}\n");
                } else {
                    let _ = stream.write_all(b"{\"ok\":false,\"error\":\"Invalid timezone\"}\n");
                }
            }
            "stop" => {
                let preserve_ks = parsed
                    .get("preserveKillswitch")
                    .is_some_and(|v| matches!(v, JsonValue::Bool(true)));
                stop_and_restore(&mut st);
                if !preserve_ks {
                    if !disarm_pf_killswitch(&mut st) {
                        let _ = stream.write_all(b"{\"ok\":false,\"error\":\"PF unlock failed\"}\n");
                        continue;
                    }
                    st.owner_pid = None;
                }
                if !st.dns_backups.is_empty() {
                    let _ = stream.write_all(b"{\"ok\":false,\"error\":\"DNS or IPv6 restoration failed. Backup retained.\"}\n");
                    continue;
                }
                let _ = stream.write_all(b"{\"ok\":true}\n");
            }
            _ => {
                let _ = stream.write_all(b"{\"ok\":false,\"error\":\"Unknown action\"}\n");
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn run_macos_tun_helper_daemon() -> Result<(), String> {
    Err("tun-helper is only supported on macOS.".into())
}

#[cfg(target_os = "macos")]
fn escape_single(s: &str) -> String {
    s.replace('\'', "'\"'\"'")
}
