use std::collections::BTreeMap;

use crate::geo::{safe_timezone, GeoProfile};
use crate::model::RoutingMode;

pub const PROXY_ENV_KEYS: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "NODE_USE_ENV_PROXY",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentPlan {
    /// Applied strictly to PerRoute-launched apps, workspaces, and opted-in shells.
    pub scoped_env: BTreeMap<String, String>,
    /// Applied to OS-wide session (launchctl / HKCU\Environment) only in GlobalStrict mode.
    pub global_env: BTreeMap<String, String>,
}

/// Builds a conflict-free environment shield:
/// - In `SplitPerApp`: keeps unselected OS apps completely untouched on direct internet,
///   and injects `TZ`, `LC_TIME`, `socks5h`, and `NODE_USE_ENV_PROXY=1` only into shielded scope.
/// - In `GlobalStrict`: propagates timezone, locale, and loopback proxy OS-wide.
pub fn build_environment_plan(
    geo: &GeoProfile,
    mode: RoutingMode,
    socks_port: u16,
    http_port: u16,
) -> EnvironmentPlan {
    let tz = safe_timezone(&geo.timezone);
    let posix_locale = format!("{}.UTF-8", geo.locale.trim().replace('-', "_"));
    let lang_list = format!("{}:en", geo.locale.trim().replace('-', "_"));
    let http_url = format!("http://127.0.0.1:{http_port}");
    let socks_url = format!("socks5h://127.0.0.1:{socks_port}");
    let no_proxy = "localhost,127.0.0.1,::1,*.local".to_string();

    let mut scoped = BTreeMap::new();
    scoped.insert("TZ".into(), tz.clone());
    scoped.insert("LC_TIME".into(), posix_locale.clone());
    scoped.insert("LC_ALL".into(), posix_locale.clone());
    scoped.insert("LANG".into(), posix_locale);
    scoped.insert("LANGUAGE".into(), lang_list);
    scoped.insert("HTTP_PROXY".into(), http_url.clone());
    scoped.insert("HTTPS_PROXY".into(), http_url.clone());
    scoped.insert("ALL_PROXY".into(), socks_url.clone());
    scoped.insert("NO_PROXY".into(), no_proxy.clone());
    scoped.insert("http_proxy".into(), http_url);
    scoped.insert("https_proxy".into(), scoped["HTTPS_PROXY"].clone());
    scoped.insert("all_proxy".into(), socks_url);
    scoped.insert("no_proxy".into(), no_proxy);
    scoped.insert("NODE_USE_ENV_PROXY".into(), "1".into());

    let mut global = BTreeMap::new();
    if mode == RoutingMode::GlobalStrict {
        global.insert("TZ".into(), tz);
        for k in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "no_proxy",
            "NODE_USE_ENV_PROXY",
        ] {
            if let Some(v) = scoped.get(k) {
                global.insert(k.to_string(), v.clone());
            }
        }
    }

    EnvironmentPlan {
        scoped_env: scoped,
        global_env: global,
    }
}

/// Strips ambient proxy variables from PerRoute's own child core processes (`xray` / `sing-box`)
/// so they never loop through themselves.
pub fn strip_proxy_environment(env: &mut BTreeMap<String, String>) {
    for key in PROXY_ENV_KEYS {
        env.remove(*key);
    }
    env.insert("PERROUTE_DISABLE_SHIELD".into(), "1".into());
}

/// Detects pre-opened sensitive GUI/Electron apps that cache startup TZ/DNS/sockets
/// and require a Clean Relaunch to become 100% leak-free.
pub fn requires_clean_relaunch(process_name: &str) -> bool {
    let clean = process_name
        .trim()
        .trim_end_matches(".exe")
        .trim_end_matches(".app")
        .to_ascii_lowercase();
    if clean.is_empty()
        || clean.starts_with("com.apple.")
        || clean.ends_with("helper")
        || clean.ends_with("service")
        || clean.ends_with("handler")
        || clean.contains("xcode")
        || clean.contains("helper (")
    {
        return false;
    }
    matches!(
        clean.as_str(),
        "claude"
            | "claude desktop"
            | "cursor"
            | "code"
            | "visual studio code"
            | "windsurf"
            | "chatgpt"
            | "gemini"
            | "geminiapplauncher"
            | "agy"
            | "perplexity"
            | "antigravity"
            | "zed"
            | "discord"
            | "slack"
            | "telegram"
            | "telegram desktop"
            | "whatsapp"
            | "obsidian"
            | "notion"
            | "postman"
            | "google chrome"
            | "chrome"
            | "brave browser"
            | "brave"
            | "microsoft edge"
            | "msedge"
            | "firefox"
            | "arc"
            | "vivaldi"
            | "opera"
    )
}
