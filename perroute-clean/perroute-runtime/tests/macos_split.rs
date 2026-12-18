//! Run with cargo test -p perroute-runtime --test macos_split -- --ignored
//! Uses the installed app inventory and packaged engine, without opening apps,
//! reading saved servers, installing routes or requiring an elevated helper.
#![cfg(target_os = "macos")]

use perroute_core::config::{generate_config, generate_split_killswitch_sing_box};
use perroute_core::json_mini::{parse_json, JsonValue};
use perroute_core::model::{AppTarget, Protocol, ProxyNode, ShieldPolicy};
use perroute_runtime::apps::discover_installed_apps;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn check_config(config: &str) {
    let binary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/sing-box/sing-box");
    let mut child = Command::new(binary)
        .args(["check", "-c", "stdin"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(config.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
#[ignore = "requires bundled macOS sing-box and local app inventory"]
fn all_discovered_apps_have_scoped_routes_and_matching_lock_rules() {
    let home = std::env::var_os("HOME").unwrap();
    let apps: Vec<_> = discover_installed_apps(&[], Path::new(&home))
        .into_iter()
        .map(|app| AppTarget {
            display_name: app.display_name,
            identifier: app.identifier,
            server_id: None,
        })
        .collect();
    assert!(!apps.is_empty());
    let node = ProxyNode {
        id: "mock".into(),
        name: "mock".into(),
        protocol: Protocol::Socks5,
        server: "127.0.0.1".into(),
        port: 1234,
        secret: String::new(),
        params: Default::default(),
    };
    let policy = ShieldPolicy {
        tun_enabled: true,
        ..Default::default()
    };
    let active = generate_config(&node, &apps, &[], &policy);
    let locked = generate_split_killswitch_sing_box(&apps, 17890, 17891, true);
    for (config, key, value) in [
        (&active, "outbound", "proxy-main"),
        (&locked, "action", "reject"),
    ] {
        check_config(config);
        let root = parse_json(config).unwrap();
        let JsonValue::Array(inbounds) = root.get("inbounds").unwrap() else {
            panic!()
        };
        assert!(inbounds
            .iter()
            .any(|x| x.get("stack").and_then(JsonValue::as_str) == Some("gvisor")));
        let route = root.get("route").unwrap();
        assert_eq!(
            route.get("final").and_then(JsonValue::as_str),
            Some("direct")
        );
        let JsonValue::Array(rules) = route.get("rules").unwrap() else {
            panic!()
        };
        for (index, app) in apps.iter().enumerate() {
            assert!(
                rules.iter().any(|rule| {
                    rule.get(key).and_then(JsonValue::as_str) == Some(value)
                        && matches!(rule.get(if app.identifier.contains('/') { "process_path" } else { "process_name" }),
                            Some(JsonValue::Array(names)) if names.iter().any(|n| n.as_str() == Some(app.identifier.as_str())))
                }),
                "missing rule for item {index}"
            );
        }
    }
}

#[test]
fn same_name_bundles_and_helpers_stay_separate() {
    use std::os::unix::fs::symlink;
    let home = std::env::temp_dir().join(format!("egress-routing-{}", std::process::id()));
    let root = home.join("Applications");
    let other = root.join("Other/Example + Tool.app");
    let real = home.join("Physical/Example + Tool.app");
    let selected = root.join("Example + Tool.app");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    symlink(&real, &selected).unwrap();
    let app = AppTarget {
        identifier: selected.to_string_lossy().into_owned(),
        display_name: "Example + Tool".into(),
        server_id: None,
    };
    let inventory = discover_installed_apps(std::slice::from_ref(&app), &home);
    let matches: Vec<_> = inventory
        .iter()
        .filter(|a| a.display_name == app.display_name)
        .collect();
    assert_eq!(matches.len(), 2);
    assert_eq!(matches.iter().filter(|a| a.selected).count(), 1);
    assert!(matches
        .iter()
        .any(|a| a.identifier == app.identifier && a.selected));
    let config = generate_split_killswitch_sing_box(&[app], 17890, 17891, true);
    let json = parse_json(&config).unwrap();
    let Some(JsonValue::Array(rules)) = json.get("route").and_then(|r| r.get("rules")) else {
        panic!()
    };
    assert!(rules.iter().any(|rule| {
        let Some(JsonValue::Array(patterns)) = rule.get("process_path_regex") else {
            return false;
        };
        patterns.iter().filter_map(JsonValue::as_str).any(|s| {
            s.starts_with('^')
                && s.ends_with('/')
                && s.contains("/Physical/")
                && s.contains(r"Example \+ Tool\.app")
                && !s.contains("/Other/")
        })
    }));
    assert!(!config.contains("process_name"));
    std::fs::remove_dir_all(home).unwrap();
}
