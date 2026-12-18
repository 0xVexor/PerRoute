use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use perroute_core::geo::GeoProfile;
use perroute_core::json_mini::{parse_json, JsonValue};
use perroute_core::model::RoutingMode;
use perroute_core::shield::build_environment_plan;

#[cfg(windows)]
use crate::engine::hide_console_window;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppKind {
    ChromiumOrElectron,
    MacNative,
    Firefox,
    JetBrains,
    CliOrGeneric,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub kind: AppKind,
}

pub fn classify_app(executable: &Path) -> AppKind {
    let name = executable
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    const CHROMIUM: &[&str] = &[
        "google chrome",
        "chrome",
        "chrome.exe",
        "brave browser",
        "brave",
        "brave.exe",
        "microsoft edge",
        "msedge.exe",
        "chromium",
        "chromium.exe",
        "vivaldi",
        "vivaldi.exe",
        "opera",
        "opera.exe",
        "arc",
        "arc.exe",
        "claude",
        "claude.exe",
        "chatgpt",
        "chatgpt.exe",
        "codex",
        "codex (aperitif)",
        "gemini.exe",
        "agy",
        "agy.exe",
        "perplexity",
        "perplexity.exe",
        "antigravity",
        "antigravity.exe",
        "cursor",
        "cursor.exe",
        "visual studio code",
        "code",
        "code.exe",
        "windsurf",
        "windsurf.exe",
        "zed",
        "zed.exe",
        "discord",
        "discord.exe",
        "slack",
        "slack.exe",
        "telegram.exe",
        "whatsapp.exe",
        "signal",
        "signal.exe",
        "obsidian",
        "obsidian.exe",
        "notion",
        "notion.exe",
        "postman",
        "postman.exe",
        "spotify",
        "spotify.exe",
    ];
    if CHROMIUM.iter().any(|candidate| name == *candidate) {
        return AppKind::ChromiumOrElectron;
    }

    const FIREFOX: &[&str] = &[
        "firefox",
        "firefox.exe",
        "zen",
        "zen.exe",
        "waterfox",
        "waterfox.exe",
        "librewolf",
        "librewolf.exe",
    ];
    if FIREFOX.iter().any(|candidate| name == *candidate) {
        return AppKind::Firefox;
    }

    const JETBRAINS: &[&str] = &[
        "idea", "idea64.exe", "pycharm", "pycharm64.exe", "webstorm", "webstorm64.exe",
        "clion", "clion64.exe", "goland", "goland64.exe", "rustrover", "rustrover64.exe",
        "fleet", "fleet.exe",
    ];
    if JETBRAINS.iter().any(|candidate| name == *candidate) {
        return AppKind::JetBrains;
    }

    if let Some(bundle) = executable.ancestors().find(|a| {
        a.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    }) {
        let fw = bundle.join("Contents/Frameworks");
        if fw.join("Electron Framework.framework").exists()
            || fw.join("Codex Framework.framework").exists()
            || fw.join("Chromium Embedded Framework.framework").exists()
            || fw.join("Google Chrome Framework.framework").exists()
        {
            return AppKind::ChromiumOrElectron;
        }
        return AppKind::MacNative;
    }

    AppKind::CliOrGeneric
}

/// Resolves macOS `.app` bundle executables when needed and leaves raw binary paths unchanged.
pub fn resolve_executable(raw: &str) -> PathBuf {
    let candidate = PathBuf::from(raw);
    if cfg!(target_os = "macos")
        && candidate.is_dir()
        && candidate
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        let macos_dir = candidate.join("Contents/MacOS");
        if macos_dir.is_dir() {
            if let Some(stem) = candidate.file_stem() {
                let exact = macos_dir.join(stem);
                if exact.is_file() {
                    return exact;
                }
            }
            if let Ok(entries) = fs::read_dir(&macos_dir) {
                for entry in entries.flatten() {
                    if entry.path().is_file() {
                        return entry.path();
                    }
                }
            }
        }
    }
    candidate
}

fn chromium_privacy_args(geo: &GeoProfile) -> Vec<String> {
    vec![
        "--disable-features=AsyncDns".into(),
        "--disable-quic".into(),
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
        "--webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
        format!("--lang={}", geo.locale),
    ]
}

fn tz_locale_only_env(geo: &GeoProfile) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let posix = format!("{}.UTF-8", geo.locale.trim().replace('-', "_"));
    let lang_list = format!("{}:en", geo.locale.trim().replace('-', "_"));
    env.insert("TZ".into(), geo.timezone.clone());
    env.insert("LANG".into(), posix.clone());
    env.insert("LC_ALL".into(), posix.clone());
    env.insert("LC_TIME".into(), posix);
    env.insert("LANGUAGE".into(), lang_list);
    env
}

pub fn app_disallows_proxy_cli_flags(executable: &Path) -> bool {
    let stem = executable
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(stem.as_str(), "claude" | "claude desktop")
}

/// Builds a strict zero-leak launch plan for an isolated clean browser profile or standalone shielded app
/// (routed unconditionally through the Helper HTTP/SOCKS proxy).
pub fn build_launch_spec(
    raw_target: &str,
    extra_args: &[String],
    geo: &GeoProfile,
    socks_port: u16,
    http_port: u16,
    workspace_profile_dir: Option<&Path>,
) -> LaunchSpec {
    build_launch_spec_with_proxy_flags(
        raw_target,
        extra_args,
        geo,
        socks_port,
        http_port,
        workspace_profile_dir,
        true,
    )
}

pub fn build_launch_spec_with_proxy_flags(
    raw_target: &str,
    extra_args: &[String],
    geo: &GeoProfile,
    socks_port: u16,
    http_port: u16,
    workspace_profile_dir: Option<&Path>,
    allow_proxy_cli_flags: bool,
) -> LaunchSpec {
    let executable = resolve_executable(raw_target);
    let kind = classify_app(&executable);
    let plan = build_environment_plan(geo, RoutingMode::SplitPerApp, socks_port, http_port);
    let mut env = plan.scoped_env;
    let mut args = Vec::new();
    let pass_proxy_cli = allow_proxy_cli_flags && !app_disallows_proxy_cli_flags(&executable);

    match kind {
        AppKind::ChromiumOrElectron => {
            if pass_proxy_cli {
                args.push(format!(
                    "--proxy-server=http=127.0.0.1:{http_port};https=127.0.0.1:{http_port};socks=socks5://127.0.0.1:{socks_port}"
                ));
                args.push("--proxy-bypass-list=localhost;127.0.0.1;[::1]".into());
                // Force proxy-side name resolution in Chromium/Electron: local host DNS returns NOTFOUND.
                args.push("--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1".into());
                args.extend(chromium_privacy_args(geo));
            } else {
                args.push("--disable-quic".into());
                args.push("--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into());
                args.push(format!("--lang={}", geo.locale));
            }
            if let Some(profile_dir) = workspace_profile_dir {
                seed_chromium_preferences(profile_dir, geo);
                args.push(format!("--user-data-dir={}", profile_dir.display()));
                args.push("--no-first-run".into());
            }
        }
        AppKind::MacNative => {
            let apple_locale = geo.locale.replace('-', "_");
            args.push("-AppleLocale".into());
            args.push(apple_locale);
            args.push("-AppleLanguages".into());
            args.push(format!("({}, en)", geo.locale));
        }
        AppKind::Firefox => {
            if let Some(profile_dir) = workspace_profile_dir {
                let _ = fs::create_dir_all(profile_dir);
                let accept_lang = geo.accept_language.replace('"', "");
                let user_js = format!(
                    "// Generated by PerRoute Zero-Leak Launcher\n\
user_pref(\"network.proxy.type\", 1);\n\
user_pref(\"network.proxy.socks\", \"127.0.0.1\");\n\
user_pref(\"network.proxy.socks_port\", {socks_port});\n\
user_pref(\"network.proxy.socks_version\", 5);\n\
user_pref(\"network.proxy.socks_remote_dns\", true);\n\
user_pref(\"network.http.http3.enable\", false);\n\
user_pref(\"media.peerconnection.enabled\", false);\n\
user_pref(\"geo.enabled\", false);\n\
user_pref(\"intl.accept_languages\", \"{accept_lang}\");\n"
                );
                let _ = fs::write(profile_dir.join("user.js"), user_js);
                args.push("-no-remote".into());
                args.push("-profile".into());
                args.push(profile_dir.to_string_lossy().into_owned());
            }
        }
        AppKind::JetBrains => {
            let jvm_flags = format!(
                "-Duser.timezone={} -Dhttp.proxyHost=127.0.0.1 -Dhttp.proxyPort={http_port} -Dhttps.proxyHost=127.0.0.1 -Dhttps.proxyPort={http_port} -DsocksProxyHost=127.0.0.1 -DsocksProxyPort={socks_port}",
                geo.timezone
            );
            env.insert("JAVA_TOOL_OPTIONS".into(), jvm_flags);
        }
        AppKind::CliOrGeneric => {}
    }

    args.extend(extra_args.iter().cloned());
    LaunchSpec {
        executable,
        args,
        env,
        kind,
    }
}

/// Builds a relaunch spec for the user's normal browser profile so V8/Workers/ServiceWorkers inherit
/// the exit timezone & WebRTC/DNS hardening while the PerRoute extension retains PAC Split/All control.
pub fn build_relaunch_spec(raw_target: &str, geo: &GeoProfile) -> LaunchSpec {
    let executable = resolve_executable(raw_target);
    let kind = classify_app(&executable);
    let env = tz_locale_only_env(geo);
    let mut args = Vec::new();
    match kind {
        AppKind::ChromiumOrElectron => {
            args.extend(chromium_privacy_args(geo));
        }
        AppKind::MacNative => {
            args.push("-AppleLocale".into());
            args.push(geo.locale.replace('-', "_"));
            args.push("-AppleLanguages".into());
            args.push(format!("({}, en)", geo.locale));
        }
        _ => {}
    }
    LaunchSpec {
        executable,
        args,
        env,
        kind,
    }
}

fn chromium_country_id(country: &str) -> i64 {
    let bytes: Vec<u8> = country
        .trim()
        .to_ascii_uppercase()
        .bytes()
        .filter(|b| b.is_ascii_alphabetic())
        .collect();
    if bytes.len() >= 2 {
        ((bytes[0] as i64) << 8) | (bytes[1] as i64)
    } else {
        (('U' as i64) << 8) | ('S' as i64)
    }
}

fn seed_chromium_preferences(profile_dir: &Path, geo: &GeoProfile) {
    let default_dir = profile_dir.join("Default");
    let _ = fs::create_dir_all(&default_dir);
    patch_chromium_profile_dir_geo(profile_dir, &default_dir, geo);
}

fn patch_chromium_local_state(user_data_dir: &Path, geo: &GeoProfile) {
    let cc_lower = geo.country.trim().to_ascii_lowercase();
    if cc_lower.is_empty() {
        return;
    }
    let local_state_path = user_data_dir.join("Local State");
    let mut ls_map = if local_state_path.exists() {
        let Ok(txt) = fs::read_to_string(&local_state_path) else {
            return;
        };
        match parse_json(&txt) {
            Ok(JsonValue::Object(m)) => m,
            _ => return,
        }
    } else {
        BTreeMap::new()
    };
    ls_map.insert("variations_country".into(), JsonValue::Str(cc_lower.clone()));
    ls_map.insert(
        "variations_permanent_consistency_country".into(),
        JsonValue::Array(vec![
            JsonValue::Str("130.0.0.0".into()),
            JsonValue::Str(cc_lower),
        ]),
    );
    let _ = fs::write(local_state_path, JsonValue::Object(ls_map).to_pretty_string());
}

fn patch_chromium_profile_dir_geo(user_data_dir: &Path, profile_sub_dir: &Path, geo: &GeoProfile) {
    let accept_langs = geo.accept_language.replace('"', "");
    let selected = geo.locale.replace('"', "");
    let cc_id = chromium_country_id(&geo.country);

    let prefs_path = profile_sub_dir.join("Preferences");
    let mut map = if prefs_path.exists() {
        match fs::read_to_string(&prefs_path)
            .ok()
            .and_then(|txt| parse_json(&txt).ok())
        {
            Some(JsonValue::Object(m)) => m,
            _ => return,
        }
    } else {
        BTreeMap::new()
    };
    map.insert(
        "intl".into(),
        JsonValue::obj(vec![
            ("accept_languages", JsonValue::Str(accept_langs)),
            ("selected_languages", JsonValue::Str(selected)),
        ]),
    );
    map.insert("countryid_at_install".into(), JsonValue::Number(cc_id));
    map.insert(
        "webrtc".into(),
        JsonValue::obj(vec![
            ("ip_handling_policy", JsonValue::Str("disable_non_proxied_udp".into())),
            ("multiple_routes_enabled", JsonValue::Bool(false)),
            ("nonproxied_udp_enabled", JsonValue::Bool(false)),
        ]),
    );
    map.insert(
        "dns_prefetching".into(),
        JsonValue::obj(vec![("enabled", JsonValue::Bool(false))]),
    );
    let _ = fs::write(prefs_path, JsonValue::Object(map).to_pretty_string());

    patch_chromium_local_state(user_data_dir, geo);
}

/// Leaves the user's real browser profile files (`Preferences`, `Secure Preferences`, `Local State`)
/// completely untouched so Chrome never resets unpacked extensions, Developer Mode state, or MACs
/// on relaunch. Isolated profiles (`clean-browser-profile`) continue using `seed_chromium_preferences`.
pub fn patch_chromium_default_profile_geo(_executable: &Path, _geo: &GeoProfile, _home_dir: &Path) {}

#[cfg(target_os = "macos")]
fn macos_app_bundle_name(executable: &Path) -> Option<String> {
    for anc in executable.ancestors() {
        if anc.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            return anc.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string());
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn process_running_exact(name: &str) -> bool {
    Command::new("pgrep")
        .args(["-x", name])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Checks whether the target main GUI executable itself is genuinely running (not merely a helper daemon).
pub fn is_executable_running(executable: &Path) -> bool {
    let Some(name) = executable.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    #[cfg(not(target_os = "windows"))]
    {
        process_running_exact(name)
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("tasklist");
        cmd.args(["/FI", &format!("IMAGENAME eq {name}"), "/FO", "CSV", "/NH"]);
        hide_console_window(&mut cmd);
        cmd.output().is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_ascii_lowercase()
                .contains(&name.to_ascii_lowercase())
        })
    }
}

/// Terminates a pre-opened GUI process cleanly when `relaunch` is requested so it loses cached TZ/DNS
/// without triggering a crash/restore warning banner when possible.
pub fn stop_pre_opened(executable: &Path) {
    let Some(name) = executable.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        if process_running_exact(name) {
            if let Some(app_name) = macos_app_bundle_name(executable) {
                let script = format!("tell application \"{}\" to quit", app_name.replace('"', "\\\""));
                if let Ok(mut child) = Command::new("osascript").args(["-e", &script]).spawn() {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1400);
                    loop {
                        match child.try_wait() {
                            Ok(Some(_)) => break,
                            Ok(None) if std::time::Instant::now() < deadline => {
                                std::thread::sleep(std::time::Duration::from_millis(80));
                            }
                            _ => {
                                let _ = child.kill();
                                let _ = child.wait();
                                break;
                            }
                        }
                    }
                }
                for _ in 0..30 {
                    if !process_running_exact(name) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
            if process_running_exact(name) {
                let _ = Command::new("pkill").args(["-x", name]).status();
            }
            std::thread::sleep(std::time::Duration::from_millis(450));
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if process_running_exact(name) {
            let _ = Command::new("pkill").args(["-TERM", "-x", name]).status();
            for _ in 0..10 {
                if !process_running_exact(name) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut c1 = Command::new("taskkill");
        c1.args(["/IM", name]);
        hide_console_window(&mut c1);
        let _ = c1.status();
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let mut c2 = Command::new("taskkill");
        c2.args(["/IM", name, "/T", "/F"]);
        hide_console_window(&mut c2);
        let _ = c2.status();
    }
}

pub fn spawn_shielded(spec: &LaunchSpec) -> Result<std::process::Child, String> {
    let mut cmd = Command::new(&spec.executable);
    if let Some(parent) = spec.executable.parent().filter(|p| !p.as_os_str().is_empty()) {
        cmd.current_dir(parent);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.args(&spec.args);
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to launch {}: {e}", spec.executable.display()))
}

/// Spawns a shielded app and reaps its exit status asynchronously so closed GUI apps
/// never linger as `<defunct>` zombie processes under the daemon.
pub fn spawn_shielded_reaped(spec: &LaunchSpec) -> Result<u32, String> {
    let mut child = spawn_shielded(spec)?;
    let pid = child.id();
    let _ = std::thread::Builder::new()
        .name("perroute-reaper".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(pid)
}

/// Spawns a shielded app, verifies it does not immediately crash on Electron/CLI fuses within ~280ms
/// (automatically retrying with pure env isolation if proxy CLI switches caused immediate exit), and reaps it.
pub fn spawn_shielded_verified(spec: &LaunchSpec) -> Result<u32, String> {
    let mut child = spawn_shielded(spec)?;
    let check_deadline = std::time::Instant::now() + std::time::Duration::from_millis(280);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() && !spec.args.is_empty() {
                    let env_only = LaunchSpec {
                        executable: spec.executable.clone(),
                        args: Vec::new(),
                        env: spec.env.clone(),
                        kind: spec.kind.clone(),
                    };
                    let mut retry_child = spawn_shielded(&env_only)?;
                    std::thread::sleep(std::time::Duration::from_millis(220));
                    if let Ok(Some(retry_status)) = retry_child.try_wait() {
                        if !retry_status.success() {
                            return Err(format!(
                                "{} exited immediately with status {}",
                                spec.executable.display(),
                                retry_status
                            ));
                        }
                    }
                    let pid = retry_child.id();
                    let _ = std::thread::Builder::new()
                        .name("perroute-reaper".into())
                        .spawn(move || {
                            let _ = retry_child.wait();
                        });
                    return Ok(pid);
                }
                if !status.success() {
                    return Err(format!(
                        "{} exited immediately with status {}",
                        spec.executable.display(),
                        status
                    ));
                }
                return Ok(child.id());
            }
            Ok(None) => {
                if std::time::Instant::now() >= check_deadline {
                    let pid = child.id();
                    let _ = std::thread::Builder::new()
                        .name("perroute-reaper".into())
                        .spawn(move || {
                            let _ = child.wait();
                        });
                    return Ok(pid);
                }
                std::thread::sleep(std::time::Duration::from_millis(45));
            }
            Err(_) => {
                let pid = child.id();
                let _ = std::thread::Builder::new()
                    .name("perroute-reaper".into())
                    .spawn(move || {
                        let _ = child.wait();
                    });
                return Ok(pid);
            }
        }
    }
}
