use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use perroute_core::json_mini::JsonValue;
use perroute_core::model::AppTarget;

#[cfg(windows)]
use crate::engine::hide_console_window;
use crate::engine::write_atomic;
use crate::launcher::resolve_executable;
use crate::os_shield::OsKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCategory {
    AiDesktop,
    AiCli,
    Browser,
    Developer,
    Messenger,
    Other,
}

impl AppCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AiDesktop => "ai-desktop",
            Self::AiCli => "ai-cli",
            Self::Browser => "browser",
            Self::Developer => "developer",
            Self::Messenger => "messenger",
            Self::Other => "other",
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::AiDesktop => 0,
            Self::AiCli => 1,
            Self::Browser => 2,
            Self::Developer => 3,
            Self::Messenger => 4,
            Self::Other => 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredApp {
    pub display_name: String,
    pub identifier: String,
    pub target_path: String,
    pub category: AppCategory,
    pub selected: bool,
    pub running: bool,
}

pub fn classify_category(name: &str, is_cli: bool) -> AppCategory {
    if is_cli {
        return AppCategory::AiCli;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("claude")
        || lower.contains("chatgpt")
        || lower.contains("gemini")
        || lower.contains("cursor")
        || lower.contains("perplexity")
        || lower.contains("codex")
        || lower.contains("grok")
        || lower.contains("poe")
        || lower.contains("copilot")
        || lower.contains("ollama")
        || lower.contains("lm studio")
        || lower.contains("antigravity")
        || lower.contains("trae")
        || lower.contains("kiro")
    {
        AppCategory::AiDesktop
    } else if lower.contains("chrome")
        || lower.contains("firefox")
        || lower.contains("safari")
        || lower.contains("brave")
        || lower.contains("edge")
        || lower.contains("msedge")
        || lower.contains("arc")
        || lower.contains("opera")
        || lower.contains("vivaldi")
        || lower.contains("chromium")
        || lower.contains("zen")
        || lower.contains("waterfox")
    {
        AppCategory::Browser
    } else if lower.contains("code")
        || lower.contains("terminal")
        || lower.contains("iterm")
        || lower.contains("warp")
        || lower.contains("ghostty")
        || lower.contains("alacritty")
        || lower.contains("kitty")
        || lower.contains("windsurf")
        || lower.contains("zed")
        || lower.contains("xcode")
        || lower.contains("intellij")
        || lower.contains("pycharm")
        || lower.contains("webstorm")
        || lower.contains("goland")
        || lower.contains("clion")
        || lower.contains("rustrover")
        || lower.contains("datagrip")
        || lower.contains("rider")
        || lower.contains("phpstorm")
        || lower.contains("fleet")
        || lower.contains("android studio")
        || lower.contains("postman")
        || lower.contains("insomnia")
        || lower.contains("docker")
        || lower.contains("tableplus")
    {
        AppCategory::Developer
    } else if lower.contains("telegram")
        || lower.contains("discord")
        || lower.contains("slack")
        || lower.contains("whatsapp")
        || lower.contains("signal")
        || lower.contains("zoom")
        || lower.contains("teams")
        || lower.contains("skype")
        || lower.contains("viber")
        || lower.contains("element")
    {
        AppCategory::Messenger
    } else {
        AppCategory::Other
    }
}

pub fn list_running_process_names() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    #[cfg(windows)]
    {
        let mut cmd = Command::new("tasklist");
        cmd.args(["/FO", "CSV", "/NH"]);
        hide_console_window(&mut cmd);
        if let Ok(out) = cmd.output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some(first) = line.split(',').next() {
                    let clean = first.trim().trim_matches('"');
                    if !clean.is_empty() {
                        let lower = clean.to_ascii_lowercase();
                        names.insert(lower.clone());
                        if let Some(stem) = lower.strip_suffix(".exe") {
                            names.insert(stem.to_string());
                        }
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(out) = Command::new("ps").args(["-eo", "comm="]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(base) = Path::new(trimmed).file_name().and_then(|s| s.to_str()) {
                    names.insert(base.to_ascii_lowercase());
                } else {
                    names.insert(trimmed.to_ascii_lowercase());
                }
                // Match ONLY top-level `<App>.app/Contents/MacOS/<Binary>` so nested helpers,
                // LoginItems, updaters, and crashpad agents never mark closed apps as running.
                if let Some(pos) = trimmed.find(".app/Contents/MacOS/") {
                    let prefix = &trimmed[..pos];
                    if !prefix.contains(".app/") {
                        names.insert(trimmed[..pos + 4].to_ascii_lowercase());
                        if let Some(stem) = Path::new(prefix).file_name().and_then(|s| s.to_str()) {
                            names.insert(stem.to_ascii_lowercase());
                        }
                    }
                }
            }
        }
    }
    names
}

pub fn discover_installed_apps(selected_apps: &[AppTarget], home_dir: &Path) -> Vec<DiscoveredApp> {
    let running_procs = list_running_process_names();
    let selected_ids: BTreeSet<String> = selected_apps
        .iter()
        .map(|a| a.identifier.to_ascii_lowercase())
        .collect();
    let selected_names: BTreeSet<String> = selected_apps
        .iter()
        .map(|a| a.display_name.to_ascii_lowercase())
        .collect();

    let mut out = Vec::new();
    let mut seen_ids = BTreeSet::new();

    for &(display, bin) in perroute_core::model::CLI_TARGETS {
        if let Some(resolved_path) = find_executable_in_path(bin) {
            let id = bin.to_string();
            let lower = id.to_ascii_lowercase();
            if seen_ids.insert(lower.clone()) {
                out.push(DiscoveredApp {
                    display_name: display.to_string(),
                    identifier: id,
                    target_path: resolved_path.to_string_lossy().into_owned(),
                    category: AppCategory::AiCli,
                    selected: selected_ids.contains(&lower)
                        || selected_names.contains(&display.to_ascii_lowercase()),
                    running: running_procs.contains(&lower),
                });
            }
        }
    }

    // 2. Desktop GUI Bundles / Apps
    let os = OsKind::current();
    match os {
        OsKind::MacOs => collect_mac_apps(home_dir, &running_procs, &selected_ids, &mut seen_ids, &mut out),
        OsKind::Windows => collect_windows_apps(home_dir, &running_procs, &selected_ids, &selected_names, &mut seen_ids, &mut out),
        OsKind::Linux => collect_linux_apps(home_dir, &running_procs, &selected_ids, &selected_names, &mut seen_ids, &mut out),
    }

    // 3. Ensure user-added custom apps always stay visible
    for custom in selected_apps {
        let lower = custom.identifier.to_ascii_lowercase();
        if seen_ids.insert(lower.clone()) {
            let base = Path::new(&custom.identifier)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&custom.identifier)
                .to_ascii_lowercase();
            let looks_cli = !custom.identifier.contains('/')
                && !custom.identifier.contains('\\')
                && !lower.ends_with(".exe")
                && !lower.ends_with(".app");
            out.push(DiscoveredApp {
                display_name: custom.display_name.clone(),
                identifier: custom.identifier.clone(),
                target_path: custom.identifier.clone(),
                category: classify_category(&custom.display_name, looks_cli),
                selected: true,
                running: running_procs.contains(&lower) || running_procs.contains(&base),
            });
        }
    }

    out.sort_by(|a, b| {
        b.selected
            .cmp(&a.selected)
            .then_with(|| a.category.sort_rank().cmp(&b.category.sort_rank()))
            .then_with(|| b.running.cmp(&a.running))
            .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
    });
    out
}

// Older desktop selections stored only a bundle stem. Resolve unambiguous
// entries without replacing a CLI selection or moving its server assignment.
pub(crate) fn resolve_saved_bundles(apps: &mut [AppTarget], home_dir: &Path) {
    if !cfg!(target_os = "macos") || !apps.iter().any(|app| !app.identifier.contains('/')) {
        return;
    }
    let bundles = mac_bundle_paths(home_dir);
    for app in apps {
        if app.identifier.contains('/') || app.identifier != app.display_name {
            continue;
        }
        let mut matches = bundles.iter().filter(|path| {
            path.file_stem().and_then(|v| v.to_str()) == Some(app.identifier.as_str())
        });
        if let (Some(path), None) = (matches.next(), matches.next()) {
            app.identifier = path.to_string_lossy().into_owned();
        }
    }
}

fn mac_bundle_paths(home_dir: &Path) -> Vec<PathBuf> {
    let scan_roots = [
        (PathBuf::from("/Applications"), 2u8),
        (home_dir.join("Applications"), 2u8),
        (PathBuf::from("/System/Applications"), 1u8),
    ];
    let mut bundle_paths = Vec::new();
    for (dir, max_depth) in scan_roots {
        collect_mac_bundles_recursive(&dir, 0, max_depth, &mut bundle_paths);
    }

    bundle_paths
}

fn collect_mac_apps(
    home_dir: &Path,
    running_procs: &BTreeSet<String>,
    selected_ids: &BTreeSet<String>,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DiscoveredApp>,
) {
    for path in mac_bundle_paths(home_dir) {
        let Some(stem) = path.file_stem().and_then(|v| v.to_str()) else { continue };
        let identifier = path.to_string_lossy().into_owned();
        let lower = identifier.to_ascii_lowercase();
        if !seen_ids.insert(lower.clone()) {
            continue;
        }
        out.push(DiscoveredApp {
            category: classify_category(stem, false),
            selected: selected_ids.contains(&lower),
            running: running_procs.contains(&lower),
            display_name: stem.into(),
            target_path: identifier.clone(),
            identifier,
        });
    }
}

fn collect_mac_bundles_recursive(dir: &Path, depth: u8, max_depth: u8, out: &mut Vec<PathBuf>) {
    if depth >= max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            out.push(path);
        } else if path.is_dir() && depth + 1 < max_depth {
            collect_mac_bundles_recursive(&path, depth + 1, max_depth, out);
        }
    }
}

fn collect_windows_apps(
    home_dir: &Path,
    running_procs: &BTreeSet<String>,
    selected_ids: &BTreeSet<String>,
    selected_names: &BTreeSet<String>,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DiscoveredApp>,
) {
    let local_app = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir.join("AppData/Local"));
    let roaming_app = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir.join("AppData/Roaming"));
    let prog_files = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let prog_files_x86 = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));

    let known_candidates = [
        ("Claude Desktop", "Claude.exe", local_app.join(r"AnthropicClaude\claude.exe")),
        ("Cursor", "Cursor.exe", local_app.join(r"Programs\cursor\Cursor.exe")),
        ("Windsurf", "Windsurf.exe", local_app.join(r"Programs\Windsurf\Windsurf.exe")),
        ("Perplexity", "Perplexity.exe", local_app.join(r"Programs\Perplexity\Perplexity.exe")),
        ("Google Chrome", "chrome.exe", prog_files.join(r"Google\Chrome\Application\chrome.exe")),
        ("Google Chrome", "chrome.exe", prog_files_x86.join(r"Google\Chrome\Application\chrome.exe")),
        ("Brave Browser", "brave.exe", prog_files.join(r"BraveSoftware\Brave-Browser\Application\brave.exe")),
        ("Mozilla Firefox", "firefox.exe", prog_files.join(r"Mozilla Firefox\firefox.exe")),
        ("Mozilla Firefox", "firefox.exe", prog_files_x86.join(r"Mozilla Firefox\firefox.exe")),
        ("Microsoft Edge", "msedge.exe", prog_files_x86.join(r"Microsoft\Edge\Application\msedge.exe")),
        ("Microsoft Edge", "msedge.exe", prog_files.join(r"Microsoft\Edge\Application\msedge.exe")),
        ("Vivaldi", "vivaldi.exe", local_app.join(r"Vivaldi\Application\vivaldi.exe")),
        ("Opera", "opera.exe", local_app.join(r"Programs\Opera\opera.exe")),
        ("VS Code", "Code.exe", local_app.join(r"Programs\Microsoft VS Code\Code.exe")),
        ("VS Code", "Code.exe", prog_files.join(r"Microsoft VS Code\Code.exe")),
        ("Zed", "Zed.exe", local_app.join(r"Programs\Zed\Zed.exe")),
        ("Telegram Desktop", "Telegram.exe", roaming_app.join(r"Telegram Desktop\Telegram.exe")),
        ("Discord", "Discord.exe", local_app.join(r"Discord\Update.exe")),
        ("Slack", "slack.exe", local_app.join(r"slack\slack.exe")),
        ("Obsidian", "Obsidian.exe", local_app.join(r"Programs\obsidian\Obsidian.exe")),
        ("Obsidian", "Obsidian.exe", local_app.join(r"Obsidian\Obsidian.exe")),
        ("Notion", "Notion.exe", local_app.join(r"Programs\Notion\Notion.exe")),
        ("Ollama", "ollama app.exe", local_app.join(r"Programs\Ollama\ollama app.exe")),
        ("Postman", "Postman.exe", local_app.join(r"Postman\Postman.exe")),
        ("Spotify", "Spotify.exe", roaming_app.join(r"Spotify\Spotify.exe")),
    ];

    for (name, exe_name, path) in known_candidates {
        if !path.is_file() {
            continue;
        }
        // Skip Discord's raw Update.exe launcher if an actual app-*\Discord.exe exists
        let final_path = if exe_name.eq_ignore_ascii_case("Discord.exe")
            && path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Update.exe"))
        {
            find_latest_versioned_exe(&local_app.join("Discord"), "Discord.exe").unwrap_or(path)
        } else {
            path
        };
        push_windows_app(
            name.to_string(),
            exe_name.to_string(),
            final_path,
            running_procs,
            selected_ids,
            selected_names,
            seen_ids,
            out,
        );
    }

    // Dynamic scan of user-installed programs & Program Files (depth <= 2) + Microsoft Store / Registry entries
    for (scan_root, max_depth) in [
        (local_app.join("Programs"), 2u8),
        (prog_files.clone(), 2u8),
        (prog_files_x86.clone(), 2u8),
    ] {
        scan_windows_dir_apps(&scan_root, 0, max_depth, running_procs, selected_ids, selected_names, seen_ids, out);
    }
    for (name, exe_name, path) in collect_windows_registry_apps() {
        push_windows_app(name, exe_name, path, running_procs, selected_ids, selected_names, seen_ids, out);
    }
}

fn find_latest_versioned_exe(root: &Path, exe_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(root).ok()?;
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.reverse();
    for d in dirs {
        let candidate = d.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn is_ignored_windows_exe(file_lower: &str) -> bool {
    file_lower.starts_with("unins")
        || file_lower.starts_with("setup")
        || file_lower.starts_with("install")
        || file_lower.contains("updater")
        || file_lower == "update.exe"
        || file_lower.contains("crash")
        || file_lower.contains("squirrel")
        || file_lower.contains("elevate")
        || file_lower.contains("helper")
        || file_lower.contains("redist")
        || file_lower.contains("diagnos")
        || file_lower.starts_with("vc_")
        || file_lower.starts_with("choco")
        || file_lower == "createdump.exe"
        || file_lower == "notification_helper.exe"
        || file_lower == "elevation_service.exe"
}

fn push_windows_app(
    display_name: String,
    exe_name: String,
    path: PathBuf,
    running_procs: &BTreeSet<String>,
    selected_ids: &BTreeSet<String>,
    selected_names: &BTreeSet<String>,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DiscoveredApp>,
) {
    let lower = exe_name.to_ascii_lowercase();
    let stem_lower = lower.strip_suffix(".exe").unwrap_or(&lower).to_string();
    if is_ignored_windows_exe(&lower) || !seen_ids.insert(lower.clone()) {
        return;
    }
    let path_lower = path.to_string_lossy().to_ascii_lowercase();
    out.push(DiscoveredApp {
        category: classify_category(&display_name, false),
        selected: selected_ids.contains(&lower)
            || selected_ids.contains(&stem_lower)
            || selected_ids.contains(&path_lower)
            || selected_names.contains(&display_name.to_ascii_lowercase()),
        running: running_procs.contains(&lower) || running_procs.contains(&stem_lower),
        display_name,
        identifier: exe_name,
        target_path: path.to_string_lossy().into_owned(),
    });
}

fn scan_windows_dir_apps(
    dir: &Path,
    depth: u8,
    max_depth: u8,
    running_procs: &BTreeSet<String>,
    selected_ids: &BTreeSet<String>,
    selected_names: &BTreeSet<String>,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DiscoveredApp>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if p.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("exe")) && depth >= 1 {
                if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                    let clean_name = fname
                        .trim_end_matches(".exe")
                        .trim_end_matches(".EXE")
                        .replace(['-', '_'], " ");
                    push_windows_app(
                        clean_name,
                        fname.to_string(),
                        p,
                        running_procs,
                        selected_ids,
                        selected_names,
                        seen_ids,
                        out,
                    );
                }
            }
        } else if p.is_dir() && depth < max_depth {
            let folder = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if matches!(
                folder.as_str(),
                "windows" | "windows defender" | "windowsapps" | "common files" | "reference assemblies" | "msbuild" | "dotnet" | "internet explorer"
            ) {
                continue;
            }
            subdirs.push(p);
        }
    }
    for sub in subdirs {
        scan_windows_dir_apps(&sub, depth + 1, max_depth, running_procs, selected_ids, selected_names, seen_ids, out);
    }
}

fn collect_windows_registry_apps() -> Vec<(String, String, PathBuf)> {
    #[cfg(not(windows))]
    {
        Vec::new()
    }
    #[cfg(windows)]
    {
        let mut results = Vec::new();
        for hive in [
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
            r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
            r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ] {
            let mut cmd = Command::new("reg.exe");
            cmd.args(["query", hive, "/s", "/v", "DisplayIcon"]);
            hide_console_window(&mut cmd);
            let Ok(out) = cmd.output() else { continue };
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let trimmed = line.trim();
                let Some(rest) = trimmed.strip_prefix("DisplayIcon") else { continue };
                let Some(idx) = rest.find("REG_SZ") else { continue };
                let raw_val = rest[idx + 6..].trim().trim_matches('"');
                let exe_part = raw_val.split(',').next().unwrap_or("").trim().trim_matches('"');
                if !exe_part.to_ascii_lowercase().ends_with(".exe") {
                    continue;
                }
                let p = PathBuf::from(exe_part);
                if p.is_file() {
                    if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                        let name = fname.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
                        results.push((name, fname.to_string(), p));
                    }
                }
            }
        }
        results
    }
}

fn collect_linux_apps(
    home_dir: &Path,
    running_procs: &BTreeSet<String>,
    selected_ids: &BTreeSet<String>,
    selected_names: &BTreeSet<String>,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DiscoveredApp>,
) {
    let dirs = [
        home_dir.join(".local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ];
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let mut name = None;
            let mut exec = None;
            let mut no_display = false;
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("Name=") {
                    if name.is_none() {
                        name = Some(v.trim().to_string());
                    }
                } else if let Some(v) = line.strip_prefix("Exec=") {
                    if exec.is_none() {
                        let first = v.trim().split_whitespace().next().unwrap_or("");
                        exec = Some(first.trim_matches('"').to_string());
                    }
                } else if line.trim() == "NoDisplay=true" {
                    no_display = true;
                }
            }
            if no_display {
                continue;
            }
            if let (Some(display_name), Some(target_path)) = (name, exec) {
                let id = Path::new(&target_path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&target_path)
                    .to_string();
                let lower = id.to_ascii_lowercase();
                if !seen_ids.insert(lower.clone()) {
                    continue;
                }
                out.push(DiscoveredApp {
                    category: classify_category(&display_name, false),
                    selected: selected_ids.contains(&lower)
                        || selected_names.contains(&display_name.to_ascii_lowercase()),
                    running: running_procs.contains(&lower),
                    display_name,
                    identifier: id,
                    target_path,
                });
            }
        }
    }
}

fn find_executable_in_path(bin: &str) -> Option<PathBuf> {
    let resolved = resolve_executable(bin);
    if resolved.is_file() {
        return Some(resolved);
    }
    let path_var = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let exts: &[&str] = &["", ".exe", ".cmd", ".bat"];
    #[cfg(not(windows))]
    let exts: &[&str] = &[""];
    for dir in std::env::split_paths(&path_var) {
        for ext in exts {
            let candidate = dir.join(format!("{bin}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub const DEFAULT_CHROME_EXT_ID: &str = "dljnipldmiebnkdedbmeacgiefkledmi";

/// Installs Native Messaging host manifests for Firefox (`shield@perroute.local`) and Chromium browsers
/// so browser extensions auto-pair with `127.0.0.1:<control_port>` + `X-PerRoute-Token`.
pub fn install_browser_native_hosts(
    state_dir: &Path,
    home_dir: &Path,
    cli_exe: &Path,
    chrome_ext_id: Option<&str>,
) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(state_dir).map_err(|e| format!("State dir error: {e}"))?;
    let os = OsKind::current();

    let host_script = if os == OsKind::Windows {
        let p = state_dir.join("perroute-native-host.cmd");
        let content = format!("@echo off\r\n\"{}\" native-host\r\n", cli_exe.display());
        write_atomic(&p, &content)?;
        p
    } else {
        let p = state_dir.join("perroute-native-host.sh");
        let content = format!("#!/bin/sh\nexec \"{}\" native-host\n", cli_exe.display());
        write_atomic(&p, &content)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
        }
        p
    };

    let mut installed = Vec::new();
    let host_name = "perroute.browser.host";

    // Firefox manifest dirs
    let firefox_dirs: Vec<PathBuf> = match os {
        OsKind::MacOs => vec![home_dir.join("Library/Application Support/Mozilla/NativeMessagingHosts")],
        OsKind::Linux => vec![home_dir.join(".mozilla/native-messaging-hosts")],
        OsKind::Windows => vec![state_dir.join("native-messaging-firefox")],
    };
    let firefox_manifest = JsonValue::obj(vec![
        ("name", JsonValue::Str(host_name.into())),
        ("description", JsonValue::Str("Egress Zero-Leak Native Host".into())),
        ("path", JsonValue::Str(host_script.to_string_lossy().into_owned())),
        ("type", JsonValue::Str("stdio".into())),
        (
            "allowed_extensions",
            JsonValue::Array(vec![JsonValue::Str("shield@perroute.local".into())]),
        ),
    ])
    .to_pretty_string();

        for dir in firefox_dirs {
        let target = dir.join(format!("{host_name}.json"));
        write_atomic(&target, &firefox_manifest)?;
        #[cfg(windows)]
        if os == OsKind::Windows {
            let _ = register_windows_native_host(
                r"HKCU\Software\Mozilla\NativeMessagingHosts\perroute.browser.host",
                &target,
            );
        }
        installed.push(target);
    }

    // Chromium manifests (default pinned extension ID if caller did not override)
    let resolved_chrome_id = chrome_ext_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_CHROME_EXT_ID);
    if !resolved_chrome_id.is_empty() {
        let mut allowed_origins = vec![JsonValue::Str(format!("chrome-extension://{resolved_chrome_id}/"))];
        if resolved_chrome_id == DEFAULT_CHROME_EXT_ID {
            allowed_origins.push(JsonValue::Str(
                "chrome-extension://kjjkoadhckidppiflopfcahfmnkeecec/".into(),
            ));
        }
        let chrome_manifest = JsonValue::obj(vec![
            ("name", JsonValue::Str(host_name.into())),
            ("description", JsonValue::Str("Egress Zero-Leak Native Host".into())),
            ("path", JsonValue::Str(host_script.to_string_lossy().into_owned())),
            ("type", JsonValue::Str("stdio".into())),
            ("allowed_origins", JsonValue::Array(allowed_origins)),
        ])
        .to_pretty_string();

        let chrome_dirs: Vec<PathBuf> = match os {
            OsKind::MacOs => vec![
                home_dir.join("Library/Application Support/Google/Chrome/NativeMessagingHosts"),
                home_dir.join("Library/Application Support/Chromium/NativeMessagingHosts"),
                home_dir.join("Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts"),
                home_dir.join("Library/Application Support/Microsoft Edge/NativeMessagingHosts"),
            ],
            OsKind::Linux => vec![
                home_dir.join(".config/google-chrome/NativeMessagingHosts"),
                home_dir.join(".config/chromium/NativeMessagingHosts"),
                home_dir.join(".config/BraveSoftware/Brave-Browser/NativeMessagingHosts"),
            ],
            OsKind::Windows => vec![state_dir.join("native-messaging-chrome")],
        };

        for dir in chrome_dirs {
            let target = dir.join(format!("{host_name}.json"));
            write_atomic(&target, &chrome_manifest)?;
            #[cfg(windows)]
            if os == OsKind::Windows {
                for reg_key in [
                    r"HKCU\Software\Google\Chrome\NativeMessagingHosts\perroute.browser.host",
                    r"HKCU\Software\Chromium\NativeMessagingHosts\perroute.browser.host",
                    r"HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\perroute.browser.host",
                    r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\perroute.browser.host",
                ] {
                    let _ = register_windows_native_host(reg_key, &target);
                }
            }
            installed.push(target);
        }
    }

    Ok(installed)
}

#[cfg(windows)]
fn register_windows_native_host(key_path: &str, manifest_path: &Path) -> Result<(), String> {
    let target = manifest_path.to_string_lossy().into_owned();
    let status = Command::new("reg")
        .args(["add", key_path, "/ve", "/t", "REG_SZ", "/d", &target, "/f"])
        .status()
        .map_err(|e| format!("reg add failed: {e}"))?;
    if !status.success() {
        return Err(format!("reg add failed with {status}"));
    }
    Ok(())
}
