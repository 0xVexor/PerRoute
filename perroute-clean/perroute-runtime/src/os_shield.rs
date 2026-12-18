use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use perroute_core::geo::GeoProfile;
use perroute_core::json_mini::{parse_json, JsonValue};
use perroute_core::model::{AppTarget, RoutingMode};
use perroute_core::shield::{build_environment_plan, PROXY_ENV_KEYS};

use crate::engine::{hide_console_window, write_atomic};

const BACKUP_NAME: &str = "shield-backup.json";
const POSIX_SHIELD_NAME: &str = "shell-shield.sh";
const PS_SHIELD_NAME: &str = "shell-shield.ps1";
const MARKER_START: &str = "# >>> PerRoute Clean Shield >>>";
const MARKER_END: &str = "# <<< PerRoute Clean Shield <<<";

pub trait ShieldCommandExecutor {
    fn exec(&self, program: &str, args: &[&str]) -> Result<(i32, String), String>;
}

pub struct SystemExecutor;

impl ShieldCommandExecutor for SystemExecutor {
    fn exec(&self, program: &str, args: &[&str]) -> Result<(i32, String), String> {
        let mut cmd = Command::new(program);
        cmd.args(args);
        hide_console_window(&mut cmd);
        let out = cmd
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        let code = out.status.code().unwrap_or(1);
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        Ok((code, text))
    }
}

/// Manages OS-level and shell-level timezone/proxy shields with atomic backup & restore.
pub struct AtomicDesktopShield {
    state_dir: PathBuf,
    home_dir: PathBuf,
    os_kind: OsKind,
    transparent_tun: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsKind {
    MacOs,
    Windows,
    Linux,
}

impl OsKind {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

impl AtomicDesktopShield {
    pub fn new(state_dir: PathBuf, home_dir: PathBuf, os_kind: OsKind) -> Self {
        Self {
            state_dir,
            home_dir,
            os_kind,
            transparent_tun: false,
        }
    }

    pub fn with_tun(mut self, enabled: bool) -> Self {
        self.transparent_tun = enabled && self.os_kind == OsKind::MacOs;
        self
    }

    pub fn backup_path(&self) -> PathBuf {
        self.state_dir.join(BACKUP_NAME)
    }

    pub fn posix_script_path(&self) -> PathBuf {
        self.state_dir.join(POSIX_SHIELD_NAME)
    }

    pub fn powershell_script_path(&self) -> PathBuf {
        self.state_dir.join(PS_SHIELD_NAME)
    }

    pub fn has_pending_restore(&self) -> bool {
        self.backup_path().is_file()
    }

    pub fn apply(
        &self,
        geo: &GeoProfile,
        mode: RoutingMode,
        socks_port: u16,
        http_port: u16,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        self.apply_with_apps(geo, mode, socks_port, http_port, &[], exec)
    }

    pub fn apply_with_apps(
        &self,
        geo: &GeoProfile,
        mode: RoutingMode,
        socks_port: u16,
        http_port: u16,
        selected_apps: &[AppTarget],
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        fs::create_dir_all(&self.state_dir).map_err(|e| format!("State dir error: {e}"))?;
        let mut plan = build_environment_plan(geo, mode, socks_port, http_port);
        // Long-lived shells and GUI apps keep inherited proxy variables after disconnect.
        if self.transparent_tun {
            for key in perroute_core::shield::PROXY_ENV_KEYS {
                plan.global_env.remove(*key);
                plan.scoped_env.remove(*key);
            }
        }
        let cli_wrappers = collect_safe_cli_wrappers(selected_apps);

        let (mut env_backup, _prev_wrappers, mut bundle_backup, mut policy_backup) =
            self.load_existing_backup()?;
        if !plan.global_env.is_empty() {
            self.capture_missing_baseline(&mut env_backup, &plan.global_env, exec);
        }
        if self.os_kind == OsKind::MacOs {
            let bundle_ids = collect_mac_bundle_ids_to_shield(mode, selected_apps, &self.home_dir);
            if !bundle_ids.is_empty() {
                self.capture_bundle_locale_baseline(&mut bundle_backup, &bundle_ids, exec);
            }
            let policy_ids = collect_mac_chromium_policy_ids(mode, &bundle_ids);
            if !policy_ids.is_empty() {
                self.capture_mac_browser_policies(&mut policy_backup, &policy_ids, exec);
            }
        }

        let backup_json = serialize_backup(
            mode,
            &env_backup,
            &cli_wrappers,
            &bundle_backup,
            &policy_backup,
        );
        write_atomic(&self.backup_path(), &backup_json)?;

        write_atomic(
            &self.posix_script_path(),
            &render_posix_active(&plan.scoped_env, mode, &cli_wrappers),
        )?;
        write_atomic(
            &self.powershell_script_path(),
            &render_powershell_active(&plan.scoped_env, mode, &cli_wrappers),
        )?;

        if mode == RoutingMode::GlobalStrict || !cli_wrappers.is_empty() {
            self.install_shell_hooks()?;
        }
        if self.os_kind == OsKind::MacOs {
            if !bundle_backup.is_empty() {
                self.apply_mac_bundle_locales(geo, &bundle_backup, exec);
            }
            if !policy_backup.is_empty() {
                self.apply_mac_browser_policies(&policy_backup, exec);
            }
        }
        if mode == RoutingMode::GlobalStrict {
            self.apply_global_os(&plan.global_env, exec)?;
        }
        Ok(())
    }

    pub fn restore(&self, exec: &dyn ShieldCommandExecutor) -> Result<(), String> {
        let (env_backup, prev_wrappers, bundle_backup, policy_backup) =
            self.load_existing_backup()?;

        write_atomic(
            &self.posix_script_path(),
            &render_posix_restore(&env_backup, &prev_wrappers),
        )?;
        write_atomic(
            &self.powershell_script_path(),
            &render_powershell_restore(&env_backup, &prev_wrappers),
        )?;

        if self.os_kind == OsKind::MacOs {
            if !policy_backup.is_empty() {
                self.restore_mac_browser_policies(&policy_backup, exec);
            }
            if !bundle_backup.is_empty() {
                self.restore_mac_bundle_locales(&bundle_backup, exec);
            }
        }
        self.restore_global_os(&env_backup, exec)?;
        if self.backup_path().exists() {
            fs::remove_file(self.backup_path()).map_err(|e| format!("Remove backup failed: {e}"))?;
        }
        Ok(())
    }

    fn load_existing_backup(
        &self,
    ) -> Result<
        (
            BTreeMap<String, Option<String>>,
            Vec<String>,
            BTreeMap<String, Option<String>>,
            BTreeMap<String, Option<String>>,
        ),
        String,
    > {
        let path = self.backup_path();
        if !path.is_file() {
            return Ok((BTreeMap::new(), Vec::new(), BTreeMap::new(), BTreeMap::new()));
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("Read backup error: {e}"))?;
        let parsed = parse_json(&text)?;
        let mut out = BTreeMap::new();
        if let Some(JsonValue::Object(map)) = parsed.get("env") {
            for (k, v) in map {
                out.insert(k.clone(), v.as_str().map(str::to_string));
            }
        }
        let mut wrappers = Vec::new();
        if let Some(JsonValue::Array(items)) = parsed.get("wrappers") {
            for item in items {
                if let Some(w) = item.as_str() {
                    if !w.is_empty() {
                        wrappers.push(w.to_string());
                    }
                }
            }
        }
        let mut bundles = BTreeMap::new();
        if let Some(JsonValue::Object(map)) = parsed.get("bundleLocales") {
            for (k, v) in map {
                bundles.insert(k.clone(), v.as_str().map(str::to_string));
            }
        }
        let mut policies = BTreeMap::new();
        if let Some(JsonValue::Object(map)) = parsed.get("browserPolicies") {
            for (k, v) in map {
                policies.insert(k.clone(), v.as_str().map(str::to_string));
            }
        }
        Ok((out, wrappers, bundles, policies))
    }

    fn capture_missing_baseline(
        &self,
        backup: &mut BTreeMap<String, Option<String>>,
        target: &BTreeMap<String, String>,
        exec: &dyn ShieldCommandExecutor,
    ) {
        for key in target.keys() {
            if backup.contains_key(key) {
                continue;
            }
            let prev = match self.os_kind {
                OsKind::MacOs => match exec.exec("launchctl", &["getenv", key]) {
                    Ok((0, val)) => {
                        let clean = val.trim_end_matches(&['\r', '\n'][..]).to_string();
                        if clean.is_empty() { None } else { Some(clean) }
                    }
                    _ => None,
                },
                OsKind::Windows => match exec.exec("reg.exe", &["query", "HKCU\\Environment", "/v", key]) {
                    Ok((0, out)) => parse_reg_value(&out, key),
                    _ => None,
                },
                OsKind::Linux => std::env::var(key).ok(),
            };
            backup.insert(key.clone(), prev);
        }
    }

    fn apply_global_os(
        &self,
        values: &BTreeMap<String, String>,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        match self.os_kind {
            OsKind::MacOs => {
                for (k, v) in values {
                    let _ = exec.exec("launchctl", &["setenv", k, v]);
                }
            }
            OsKind::Windows => {
                for (k, v) in values {
                    if k.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                        continue;
                    }
                    let _ = exec.exec(
                        "reg.exe",
                        &["add", "HKCU\\Environment", "/v", k, "/t", "REG_SZ", "/d", v, "/f"],
                    );
                }
                notify_windows_env(exec);
            }
            OsKind::Linux => {}
        }
        Ok(())
    }

    fn restore_global_os(
        &self,
        backup: &BTreeMap<String, Option<String>>,
        exec: &dyn ShieldCommandExecutor,
    ) -> Result<(), String> {
        if backup.is_empty() {
            return Ok(());
        }
        match self.os_kind {
            OsKind::MacOs => {
                for (k, prev) in backup {
                    if let Some(val) = prev {
                        let _ = exec.exec("launchctl", &["setenv", k, val]);
                    } else {
                        let _ = exec.exec("launchctl", &["unsetenv", k]);
                    }
                }
            }
            OsKind::Windows => {
                for (k, prev) in backup {
                    if k.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                        continue;
                    }
                    if let Some(val) = prev {
                        let _ = exec.exec(
                            "reg.exe",
                            &["add", "HKCU\\Environment", "/v", k, "/t", "REG_SZ", "/d", val, "/f"],
                        );
                    } else {
                        let _ = exec.exec("reg.exe", &["delete", "HKCU\\Environment", "/v", k, "/f"]);
                    }
                }
                notify_windows_env(exec);
            }
            OsKind::Linux => {}
        }
        Ok(())
    }

    fn install_shell_hooks(&self) -> Result<(), String> {
        match self.os_kind {
            OsKind::MacOs | OsKind::Linux => {
                let block = posix_rc_block(&self.posix_script_path());
                upsert_block(&self.home_dir.join(".zshenv"), &block)?;
                upsert_block(&self.home_dir.join(".zshrc"), &block)?;
                for optional in [".bashrc", ".bash_profile"] {
                    let p = self.home_dir.join(optional);
                    if p.is_file() {
                        upsert_block(&p, &block)?;
                    }
                }
            }
            OsKind::Windows => {
                let docs = self.home_dir.join("Documents");
                if docs.is_dir() {
                    let ps_block = ps_rc_block(&self.powershell_script_path());
                    for sub in ["PowerShell", "WindowsPowerShell"] {
                        let target = docs.join(sub).join("Microsoft.PowerShell_profile.ps1");
                        upsert_block(&target, &ps_block)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn capture_bundle_locale_baseline(
        &self,
        backup: &mut BTreeMap<String, Option<String>>,
        bundle_ids: &[String],
        exec: &dyn ShieldCommandExecutor,
    ) {
        for bid in bundle_ids {
            let loc_key = format!("{bid}|locale");
            if !backup.contains_key(&loc_key) {
                let prev = match exec.exec("defaults", &["read", bid, "AppleLocale"]) {
                    Ok((0, val)) => {
                        let clean = val.trim().to_string();
                        if clean.is_empty() { None } else { Some(clean) }
                    }
                    _ => None,
                };
                backup.insert(loc_key, prev);
            }
            let langs_key = format!("{bid}|langs");
            if !backup.contains_key(&langs_key) {
                let prev = match exec.exec("defaults", &["read", bid, "AppleLanguages"]) {
                    Ok((0, val)) => {
                        let joined = parse_defaults_array(&val).join(",");
                        if joined.is_empty() { None } else { Some(joined) }
                    }
                    _ => None,
                };
                backup.insert(langs_key, prev);
            }
            if bid == "-g" {
                for extra_key in ["AppleCollationOrder", "AKLastLocale", "Country"] {
                    let k = format!("-g|{extra_key}");
                    if !backup.contains_key(&k) {
                        let prev = match exec.exec("defaults", &["read", "-g", extra_key]) {
                            Ok((0, val)) => {
                                let clean = val.trim().to_string();
                                if clean.is_empty() { None } else { Some(clean) }
                            }
                            _ => None,
                        };
                        backup.insert(k, prev);
                    }
                }
            }
        }
    }

    fn apply_mac_bundle_locales(
        &self,
        geo: &GeoProfile,
        bundle_backup: &BTreeMap<String, Option<String>>,
        exec: &dyn ShieldCommandExecutor,
    ) {
        let country_upper = geo.country.trim().to_ascii_uppercase();
        // Keep macOS/app UI in English while aligning the region suffix (`en_DE`, `en_PL`, `en_GB`, `en_US`)
        // so desktop apps never flip their menus into Polish/German/Japanese when connecting.
        let safe_lang = if geo.locale.to_ascii_lowercase().starts_with("en-") {
            geo.locale.clone()
        } else {
            "en-US".to_string()
        };
        let apple_locale = if !country_upper.is_empty() && country_upper.len() == 2 {
            format!("en_{country_upper}")
        } else {
            safe_lang.replace('-', "_")
        };
        let mut seen = Vec::new();
        for key in bundle_backup.keys() {
            if let Some((bid, _)) = key.split_once('|') {
                if bid == "-g" {
                    continue;
                }
                if !seen.iter().any(|x| x == bid) {
                    seen.push(bid.to_string());
                }
            }
        }
        for bid in seen {
            let _ = exec.exec("defaults", &["write", &bid, "AppleLocale", "-string", &apple_locale]);
            let _ = exec.exec(
                "defaults",
                &["write", &bid, "AppleLanguages", "-array", &safe_lang, "en"],
            );
        }
    }

    fn restore_mac_bundle_locales(
        &self,
        bundle_backup: &BTreeMap<String, Option<String>>,
        exec: &dyn ShieldCommandExecutor,
    ) {
        for (key, prev) in bundle_backup {
            let Some((bid, kind)) = key.split_once('|') else {
                continue;
            };
            match kind {
                "locale" => {
                    if let Some(val) = prev {
                        let _ = exec.exec("defaults", &["write", bid, "AppleLocale", "-string", val]);
                    } else {
                        let _ = exec.exec("defaults", &["delete", bid, "AppleLocale"]);
                    }
                }
                "langs" => {
                    if let Some(val) = prev {
                        let items: Vec<&str> = val.split(',').filter(|s| !s.is_empty()).collect();
                        if !items.is_empty() {
                            let mut args = vec!["write", bid, "AppleLanguages", "-array"];
                            args.extend(items);
                            let _ = exec.exec("defaults", &args);
                        }
                    } else {
                        let _ = exec.exec("defaults", &["delete", bid, "AppleLanguages"]);
                    }
                }
                other => {
                    if let Some(val) = prev {
                        let _ = exec.exec("defaults", &["write", bid, other, "-string", val]);
                    } else {
                        let _ = exec.exec("defaults", &["delete", bid, other]);
                    }
                }
            }
        }
    }

    fn capture_mac_browser_policies(
        &self,
        backup: &mut BTreeMap<String, Option<String>>,
        browser_ids: &[String],
        exec: &dyn ShieldCommandExecutor,
    ) {
        const POLICY_KEYS: &[&str] = &[
            "WebRtcIPHandlingPolicy",
            "QuicAllowed",
            "BuiltInDnsClientEnabled",
            "DnsOverHttpsMode",
        ];
        for bid in browser_ids {
            for key in POLICY_KEYS {
                let k = format!("{bid}|{key}");
                if backup.contains_key(&k) {
                    continue;
                }
                let prev = match exec.exec("defaults", &["read", bid, key]) {
                    Ok((0, val)) => {
                        let clean = val.trim().to_string();
                        if clean.is_empty() { None } else { Some(clean) }
                    }
                    _ => None,
                };
                backup.insert(k, prev);
            }
        }
    }

    fn apply_mac_browser_policies(
        &self,
        policy_backup: &BTreeMap<String, Option<String>>,
        exec: &dyn ShieldCommandExecutor,
    ) {
        let mut seen = Vec::new();
        for key in policy_backup.keys() {
            if let Some((bid, _)) = key.split_once('|') {
                if !seen.iter().any(|x| x == bid) {
                    seen.push(bid.to_string());
                }
            }
        }
        for bid in seen {
            let _ = exec.exec(
                "defaults",
                &["write", &bid, "WebRtcIPHandlingPolicy", "-string", "disable_non_proxied_udp"],
            );
            let _ = exec.exec("defaults", &["write", &bid, "QuicAllowed", "-bool", "false"]);
            let _ = exec.exec(
                "defaults",
                &["write", &bid, "BuiltInDnsClientEnabled", "-bool", "false"],
            );
            let _ = exec.exec("defaults", &["write", &bid, "DnsOverHttpsMode", "-string", "off"]);
        }
    }

    fn restore_mac_browser_policies(
        &self,
        policy_backup: &BTreeMap<String, Option<String>>,
        exec: &dyn ShieldCommandExecutor,
    ) {
        for (entry, prev) in policy_backup {
            let Some((bid, key)) = entry.split_once('|') else {
                continue;
            };
            if let Some(val) = prev {
                let (flag, norm) = match key {
                    "QuicAllowed" | "BuiltInDnsClientEnabled" => (
                        "-bool",
                        if val == "1" || val.eq_ignore_ascii_case("true") {
                            "true"
                        } else {
                            "false"
                        },
                    ),
                    _ => ("-string", val.as_str()),
                };
                let _ = exec.exec("defaults", &["write", bid, key, flag, norm]);
            } else {
                let _ = exec.exec("defaults", &["delete", bid, key]);
            }
        }
    }
}

fn parse_defaults_array(raw: &str) -> Vec<String> {
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != "(" && *l != ")")
        .map(|l| l.trim_end_matches(',').trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn push_unique_id(list: &mut Vec<String>, bid: String) {
    if !bid.is_empty() && !list.iter().any(|x| x == &bid) {
        list.push(bid);
    }
}

fn collect_mac_bundle_ids_to_shield(
    mode: RoutingMode,
    selected_apps: &[AppTarget],
    home_dir: &Path,
) -> Vec<String> {
    let mut bundle_ids = Vec::new();

    for app in selected_apps {
        if let Some(root) = resolve_bundle_root_for_target(&app.identifier, home_dir) {
            collect_bundle_and_helper_ids(&root, 0, &mut bundle_ids);
        }
    }

    if mode == RoutingMode::GlobalStrict {
        // Never mutate global `-g` (NSGlobalDomain) so macOS system UI language & menu bar locale stay intact.
        const CURATED_BUNDLES: &[&str] = &[
            "/Applications/Claude.app",
            "/Applications/Gemini.app",
            "/Applications/ChatGPT.app",
            "/Applications/Cursor.app",
            "/Applications/Windsurf.app",
            "/Applications/Antigravity.app",
            "/Applications/Google Chrome.app",
            "/Applications/Brave Browser.app",
            "/Applications/Microsoft Edge.app",
            "/Applications/Arc.app",
            "/Applications/Firefox.app",
            "/Applications/Telegram.app",
            "/Applications/WhatsApp.app",
        ];
        for path in CURATED_BUNDLES {
            let p = Path::new(path);
            if p.is_dir() {
                if let Some(bid) = read_mac_bundle_identifier(p) {
                    push_unique_id(&mut bundle_ids, bid);
                }
            }
        }
        push_unique_id(&mut bundle_ids, "com.apple.Safari".into());
        push_unique_id(&mut bundle_ids, "com.apple.WebKit.Networking".into());
        push_unique_id(&mut bundle_ids, "com.apple.WebKit.WebContent".into());
    }
    bundle_ids
}

fn collect_mac_chromium_policy_ids(mode: RoutingMode, shielded_bundle_ids: &[String]) -> Vec<String> {
    const CHROMIUM_BUNDLE_IDS: &[&str] = &[
        "com.google.Chrome",
        "com.brave.Browser",
        "com.microsoft.edgemac",
        "com.vivaldi.Vivaldi",
        "com.operasoftware.Opera",
        "company.thebrowser.Browser",
        "org.chromium.Chromium",
    ];
    let mut out = Vec::new();
    for &bid in CHROMIUM_BUNDLE_IDS {
        let selected = shielded_bundle_ids.iter().any(|id| id == bid);
        if mode == RoutingMode::GlobalStrict || selected {
            out.push(bid.to_string());
        }
    }
    out
}

fn collect_bundle_and_helper_ids(bundle: &Path, depth: u8, out: &mut Vec<String>) {
    if let Some(bid) = read_mac_bundle_identifier(bundle) {
        if !out.iter().any(|x| x == &bid) {
            out.push(bid);
        }
    }
    if depth >= 4 {
        return;
    }
    for sub in ["Contents/Frameworks", "Contents/Helpers", "Contents/PlugIns"] {
        let dir = bundle.join(sub);
        if dir.is_dir() {
            collect_nested_bundles(&dir, depth + 1, out);
        }
    }
}

fn collect_nested_bundles(dir: &Path, depth: u8, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if p.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
            {
                collect_bundle_and_helper_ids(&p, depth, out);
            } else {
                collect_nested_bundles(&p, depth + 1, out);
            }
        }
    }
}

fn resolve_bundle_root_for_target(identifier: &str, home_dir: &Path) -> Option<PathBuf> {
    let raw = identifier.trim();
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(raw);
    if let Some(app_root) = path.ancestors().find(|p| {
        p.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    }) {
        if app_root.is_dir() {
            return Some(app_root.to_path_buf());
        }
    }
    let clean = raw.trim_end_matches(".app");
    for root in [
        PathBuf::from("/Applications"),
        home_dir.join("Applications"),
        PathBuf::from("/System/Applications"),
    ] {
        let cand = root.join(format!("{clean}.app"));
        if cand.is_dir() {
            return Some(cand);
        }
    }
    None
}

fn read_mac_bundle_identifier(bundle: &Path) -> Option<String> {
    let plist = bundle.join("Contents/Info.plist");
    if !plist.is_file() {
        return None;
    }
    // Fast-path XML plist parsing without spawning `/usr/bin/plutil`.
    if let Ok(xml) = fs::read_to_string(&plist) {
        if let Some(pos) = xml.find("<key>CFBundleIdentifier</key>") {
            let rest = &xml[pos + "<key>CFBundleIdentifier</key>".len()..];
            if let (Some(s), Some(e)) = (rest.find("<string>"), rest.find("</string>")) {
                if s < e {
                    let bid = rest[s + "<string>".len()..e].trim();
                    if !bid.is_empty() && !bid.contains('<') {
                        return Some(bid.to_string());
                    }
                }
            }
        }
    }
    let out = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-", &plist.to_string_lossy()])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json = parse_json(&String::from_utf8_lossy(&out.stdout)).ok()?;
    json.get("CFBundleIdentifier")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn collect_safe_cli_wrappers(apps: &[AppTarget]) -> Vec<String> {
    const FORBIDDEN: &[&str] = &[
        "sh", "bash", "zsh", "fish", "pwsh", "powershell", "cmd", "env", "cd", "export", "unset",
        "eval", "exec", "return", "exit", "rm", "sudo", "su", "command", "function",
    ];
    let mut out = Vec::new();
    for app in apps {
        let raw = app.identifier.trim();
        if raw.contains('/') || raw.contains('\\') || raw.to_ascii_lowercase().ends_with(".app") {
            continue;
        }
        let cmd_name = raw.strip_suffix(".exe").unwrap_or(raw).to_ascii_lowercase();
        let valid = !cmd_name.is_empty()
            && cmd_name.len() <= 40
            && cmd_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            && !FORBIDDEN.contains(&cmd_name.as_str());
        if valid && !out.iter().any(|x| x == &cmd_name) {
            out.push(cmd_name);
        }
    }
    out
}

fn serialize_backup(
    mode: RoutingMode,
    backup: &BTreeMap<String, Option<String>>,
    wrappers: &[String],
    bundle_locales: &BTreeMap<String, Option<String>>,
    browser_policies: &BTreeMap<String, Option<String>>,
) -> String {
    let mut env_pairs = Vec::new();
    for (k, v) in backup {
        env_pairs.push((
            k.as_str(),
            match v {
                Some(s) => JsonValue::Str(s.clone()),
                None => JsonValue::Null,
            },
        ));
    }
    let mut bundle_pairs = Vec::new();
    for (k, v) in bundle_locales {
        bundle_pairs.push((
            k.as_str(),
            match v {
                Some(s) => JsonValue::Str(s.clone()),
                None => JsonValue::Null,
            },
        ));
    }
    let mut policy_pairs = Vec::new();
    for (k, v) in browser_policies {
        policy_pairs.push((
            k.as_str(),
            match v {
                Some(s) => JsonValue::Str(s.clone()),
                None => JsonValue::Null,
            },
        ));
    }
    JsonValue::obj(vec![
        (
            "mode",
            JsonValue::Str(match mode {
                RoutingMode::SplitPerApp => "split".into(),
                RoutingMode::GlobalStrict => "global".into(),
            }),
        ),
        ("env", JsonValue::obj(env_pairs)),
        ("bundleLocales", JsonValue::obj(bundle_pairs)),
        ("browserPolicies", JsonValue::obj(policy_pairs)),
        (
            "wrappers",
            JsonValue::Array(wrappers.iter().cloned().map(JsonValue::Str).collect()),
        ),
    ])
    .to_pretty_string()
}

fn render_posix_active(
    env: &BTreeMap<String, String>,
    mode: RoutingMode,
    wrappers: &[String],
) -> String {
    let mut out = String::from("# Generated automatically by PerRoute Clean.\n");
    out.push_str("if [ -n \"${PERROUTE_DISABLE_SHIELD:-}\" ]; then return 0 2>/dev/null || exit 0; fi\n");
    match mode {
        RoutingMode::SplitPerApp => {
            // In SplitPerApp, expose a scoped helper and wrap only explicitly selected CLIs.
            out.push_str("perroute_shielded() {\n  env");
            for (k, v) in env {
                out.push_str(&format!(" {k}='{}'", escape_sh(v)));
            }
            out.push_str(" \"$@\"\n}\n");
            for cli in wrappers {
                out.push_str(&format!(
                    "{cli}() {{ perroute_shielded {cli} \"$@\"; }}\n"
                ));
            }
        }
        RoutingMode::GlobalStrict => {
            for (k, v) in env {
                out.push_str(&format!("export {k}='{}'\n", escape_sh(v)));
            }
            out.push_str("export _PERROUTE_SHIELD_ACTIVE=1\n");
        }
    }
    out
}

fn render_posix_restore(
    backup: &BTreeMap<String, Option<String>>,
    wrappers: &[String],
) -> String {
    let mut out = String::from("# Restored by PerRoute Clean.\n");
    for cli in wrappers {
        out.push_str(&format!("unset -f {cli} 2>/dev/null || true\n"));
    }
    out.push_str("if [ -n \"${_PERROUTE_SHIELD_ACTIVE:-}\" ]; then\n");
    let mut to_unset: Vec<String> = Vec::new();
    for (k, prev) in backup {
        if let Some(val) = prev {
            out.push_str(&format!("  export {k}='{}'\n", escape_sh(val)));
        } else {
            to_unset.push(k.clone());
        }
    }
    for key in PROXY_ENV_KEYS
        .iter()
        .chain(["TZ", "LC_TIME", "LC_ALL", "LANG", "LANGUAGE"].iter())
    {
        if !backup.contains_key(*key) && !to_unset.iter().any(|u| u == key) {
            to_unset.push((*key).to_string());
        }
    }
    if !to_unset.is_empty() {
        out.push_str(&format!("  unset {} 2>/dev/null || true\n", to_unset.join(" ")));
    }
    out.push_str("  unset _PERROUTE_SHIELD_ACTIVE 2>/dev/null || true\nfi\n");
    out
}

fn render_powershell_active(
    env: &BTreeMap<String, String>,
    mode: RoutingMode,
    wrappers: &[String],
) -> String {
    let mut out = String::from("# Generated automatically by PerRoute Clean.\n");
    out.push_str("if ($env:PERROUTE_DISABLE_SHIELD) { return }\n");
    match mode {
        RoutingMode::SplitPerApp => {
            for cli in wrappers {
                out.push_str(&format!(
                    "function global:{cli} {{\n  $__cmd = Get-Command '{cli}' -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1\n  if (-not $__cmd) {{ Write-Error '{cli} not found'; return }}\n  $__saved = @{{}}\n"
                ));
                for (k, v) in env {
                    out.push_str(&format!(
                        "  $__saved['{k}'] = $env:{k}; $env:{k} = '{}'\n",
                        escape_ps(v)
                    ));
                }
                out.push_str(
                    "  try { & $__cmd.Source @args } finally {\n\
                     \x20   foreach ($__kv in $__saved.GetEnumerator()) {\n\
                     \x20     if ($null -eq $__kv.Value) { Remove-Item -Path ('Env:\\' + $__kv.Key) -ErrorAction SilentlyContinue } else { Set-Item -Path ('Env:\\' + $__kv.Key) -Value $__kv.Value }\n\
                     \x20   }\n\
                     \x20 }\n}\n",
                );
            }
        }
        RoutingMode::GlobalStrict => {
            for (k, v) in env {
                out.push_str(&format!("$env:{k} = '{}'\n", escape_ps(v)));
            }
            out.push_str("$global:_PerRouteShieldActive = $true\n");
        }
    }
    out
}

fn render_powershell_restore(
    backup: &BTreeMap<String, Option<String>>,
    wrappers: &[String],
) -> String {
    let mut out = String::from("# Restored by PerRoute Clean.\n");
    for cli in wrappers {
        out.push_str(&format!(
            "Remove-Item -Path 'Function:\\{cli}' -ErrorAction SilentlyContinue\n"
        ));
    }
    out.push_str("if ($global:_PerRouteShieldActive) {\n");
    for (k, prev) in backup {
        if let Some(val) = prev {
            out.push_str(&format!("  $env:{k} = '{}'\n", escape_ps(val)));
        } else {
            out.push_str(&format!("  Remove-Item -Path 'Env:\\{k}' -ErrorAction SilentlyContinue\n"));
        }
    }
    out.push_str("  $global:_PerRouteShieldActive = $false\n}\n");
    out
}

fn posix_rc_block(script: &Path) -> String {
    let p = escape_sh(&script.to_string_lossy());
    format!(
        "{MARKER_START}\n\
_perroute_shield_sync() {{ [ -r '{p}' ] && . '{p}'; }}\n\
_perroute_shield_sync\n\
if [ -n \"${{ZSH_VERSION:-}}\" ]; then\n\
  case \" ${{precmd_functions[*]-}} \" in *\" _perroute_shield_sync \"*) ;; *) precmd_functions+=(_perroute_shield_sync) ;; esac\n\
elif [ -n \"${{BASH_VERSION:-}}\" ]; then\n\
  case \";${{PROMPT_COMMAND:-}};\" in *\";_perroute_shield_sync;\"*) ;; *) PROMPT_COMMAND=\"_perroute_shield_sync${{PROMPT_COMMAND:+;$PROMPT_COMMAND}}\" ;; esac\n\
fi\n\
{MARKER_END}\n"
    )
}

fn ps_rc_block(script: &Path) -> String {
    let p = escape_ps(&script.to_string_lossy());
    format!(
        "{MARKER_START}\n\
if (Test-Path '{p}') {{ . '{p}' }}\n\
{MARKER_END}\n"
    )
}

fn upsert_block(file: &Path, block: &str) -> Result<(), String> {
    let existing = if file.is_file() {
        fs::read_to_string(file).map_err(|e| format!("Read {} failed: {e}", file.display()))?
    } else {
        String::new()
    };
    let updated = if let (Some(start), Some(end)) = (existing.find(MARKER_START), existing.find(MARKER_END)) {
        if end >= start {
            let mut after = end + MARKER_END.len();
            if existing.as_bytes().get(after) == Some(&b'\r') {
                after += 1;
            }
            if existing.as_bytes().get(after) == Some(&b'\n') {
                after += 1;
            }
            format!("{}{}{}", &existing[..start], block, &existing[after..])
        } else {
            append_block(&existing, block)
        }
    } else {
        append_block(&existing, block)
    };
    if updated != existing {
        write_atomic(file, &updated)?;
    }
    Ok(())
}

fn append_block(existing: &str, block: &str) -> String {
    let mut out = existing.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(block);
    out
}

fn notify_windows_env(exec: &dyn ShieldCommandExecutor) {
    let cmd = "$sig='[DllImport(\"user32.dll\",CharSet=CharSet.Auto)] public static extern IntPtr SendMessageTimeout(IntPtr h,uint m,UIntPtr w,string l,uint f,uint t,out UIntPtr r);';Add-Type -MemberDefinition $sig -Name Env -Namespace PR -ErrorAction SilentlyContinue;$r=[UIntPtr]::Zero;[PR.Env]::SendMessageTimeout([IntPtr]0xffff,0x001A,[UIntPtr]::Zero,'Environment',2,1000,[ref]$r)|Out-Null";
    let _ = exec.exec("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", cmd]);
}

fn parse_reg_value(output: &str, key: &str) -> Option<String> {
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(key) {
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

fn escape_sh(s: &str) -> String {
    s.replace('\'', "'\"'\"'")
}

fn escape_ps(s: &str) -> String {
    s.replace('\'', "''")
}
