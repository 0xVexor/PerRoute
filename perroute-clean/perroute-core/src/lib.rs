pub mod config;
pub mod ffi;
pub mod geo;
pub mod json_mini;
pub mod leak_gate;
pub mod model;
pub mod parser;
pub mod shield;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::config::generate_config;
    use crate::geo::{parse_cloudflare_trace, resolve_geo, safe_timezone};
    use crate::leak_gate::{evaluate_leak_gate, LeakProbeInput};
    use crate::model::{AppTarget, Protocol, ProxyNode, RoutingMode, ShieldPolicy, TunnelEngine};
    use crate::parser::parse_share_links;
    use crate::shield::{build_environment_plan, requires_clean_relaunch, strip_proxy_environment};

    #[test]
    fn catalog_commands_do_not_capture_desktop_helpers() {
        for &(name, bin) in crate::model::CLI_TARGETS {
            let app = AppTarget {
                display_name: name.into(),
                identifier: bin.into(),
                server_id: None,
            };
            let cfg = crate::config::generate_split_killswitch_sing_box(&[app], 17890, 17891, true);
            assert!(cfg.contains("process_name"));
            assert!(!cfg.contains("process_path_regex") && !cfg.contains("domain_suffix"));
            assert!(!cfg.contains(" Helper"));
        }
    }

    #[test]
    fn split_only_captures_selected_apps_and_keeps_explicit_proxy_available() {
        let main = parse_share_links("vless://11111111-1111-1111-1111-111111111111@main.example.com:443").remove(0);
        let policy = ShieldPolicy {
            mode: RoutingMode::SplitPerApp, engine: TunnelEngine::SingBox,
            tun_enabled: true, ..ShieldPolicy::default()
        };
        let empty = generate_config(&main, &[], &[], &policy);
        assert!(!empty.contains("tun-in"));
        assert!(empty.contains("socks-in"));
        let app = AppTarget {
            display_name: "ChatGPT".into(), identifier: "ChatGPT".into(), server_id: None,
        };
        let selected = generate_config(&main, std::slice::from_ref(&app), &[], &policy);
        assert!(selected.contains("tun-in") && selected.contains("ChatGPT Helper"));
        let locked = crate::config::generate_split_killswitch_sing_box(&[app], 17890, 17891, true);
        for cfg in [&selected, &locked] {
            assert!(cfg.contains("ChatGPT"));
            assert!(!cfg.contains("Codex"));
            let parsed = crate::json_mini::parse_json(cfg).unwrap();
            let Some(crate::json_mini::JsonValue::Array(rules)) =
                parsed.get("route").and_then(|route| route.get("rules")) else { panic!() };
            let mut found = false;
            for rule in rules {
                let body = rule.to_pretty_string();
                if body.contains("nsurlsessiond") || body.contains("com.apple.WebKit.Networking") {
                    if let Some(host) = rule.get("override_address") {
                        assert_eq!(rule.get("domain"), Some(host));
                        assert_eq!(rule.get("protocol").and_then(|v| v.as_str()), Some("tls"));
                        assert_eq!(rule.get("ip_version").and_then(|v| v.as_i64()), Some(6));
                        assert_eq!(rule.get("outbound").and_then(|v| v.as_str()), Some("proxy-main"));
                        continue;
                    }
                    assert!(rule.get("domain_suffix").is_some() && body.contains("chatgpt.com"));
                    assert!(!body.contains("Chrome"));
                    found = true;
                }
            }
            assert!(found);
            assert!(cfg.contains(r#""final": "direct""#));
        }
        assert!(locked.find("ChatGPT").unwrap() < locked.find("hijack-dns").unwrap());
    }

    #[test]
    fn gemini_ipv6_auth_is_pinned_to_the_assigned_tunnel_and_never_unlocked() {
        let main = parse_share_links("vless://11111111-1111-1111-1111-111111111111@main.example.com:443").remove(0);
        let mut other = main.clone();
        other.id = "assigned".into();
        let apps = [AppTarget {
            display_name: "Gemini".into(), identifier: "Gemini".into(), server_id: Some(other.id.clone()),
        }];
        let mut policy = ShieldPolicy { tun_enabled: true, ..ShieldPolicy::default() };
        let build = |p: &ShieldPolicy| generate_config(&main, &apps, std::slice::from_ref(&other), p);
        let cfg = build(&policy);
        let parsed = crate::json_mini::parse_json(&cfg).unwrap();
        let Some(crate::json_mini::JsonValue::Array(rules)) =
            parsed.get("route").and_then(|r| r.get("rules")) else { panic!() };
        let mut auth = false;
        for rule in rules {
            if rule.to_pretty_string().contains("::/0") { break; }
            if rule.get("override_address").and_then(|v| v.as_str()) != Some("oauth2.googleapis.com") { continue; }
            assert_eq!(rule.get("domain"), rule.get("override_address"));
            assert_eq!(rule.get("port").and_then(|v| v.as_i64()), Some(443));
            assert_eq!(rule.get("inbound").and_then(|v| v.as_str()), Some("tun-in"));
            assert_eq!(rule.get("outbound").and_then(|v| v.as_str()), Some("proxy-assigned"));
            assert!(rule.to_pretty_string().contains("Gemini"));
            auth = true;
        }
        assert!(auth);
        policy.blackhole_ipv6 = false;
        assert!(!build(&policy).contains("override_address"));
        let lock = crate::config::generate_split_killswitch_sing_box(&apps, 17890, 17891, true);
        assert!(lock.contains("oauth2.googleapis.com") && !lock.contains("override_address"));
    }

    #[test]
    fn websocket_uses_tls_name_unless_host_is_explicit() {
        let mut node = ProxyNode {
            id: "test".into(), name: "edge".into(), protocol: Protocol::Vless,
            server: "192.0.2.5".into(), port: 443, secret: "test".into(),
            params: BTreeMap::from([
                ("type".into(), "ws".into()),
                ("security".into(), "tls".into()),
                ("sni".into(), "tls.example".into()),
            ]),
        };
        for engine in [TunnelEngine::Xray, TunnelEngine::SingBox] {
            let policy = ShieldPolicy { engine, ..ShieldPolicy::default() };
            node.params.remove("host");
            let cfg = generate_config(&node, &[], &[], &policy);
            assert!(cfg.contains(r#""Host": "tls.example""#));
            node.params.insert("host".into(), "ws.example".into());
            let cfg = generate_config(&node, &[], &[], &policy);
            assert!(cfg.contains(r#""Host": "ws.example""#));
        }
    }

    #[test]
    fn parses_vless_trojan_and_vmess_links() {
        let links = "\
vless://11111111-1111-1111-1111-111111111111@us.example.com:443?security=tls&sni=cdn.example.com#US%20West
trojan://secretpass@de.example.com:443?sni=de.example.com#Germany
vmess://eyJhZGQiOiJubC5leGFtcGxlLmNvbSIsInBvcnQiOiI0NDMiLCJpZCI6IjIyMjIyMjIyLTIyMjItMjIyMi0yMjIyLTIyMjIyMjIyMjIyMiIsInBzIjoiTkwifQ==
";
        let nodes = parse_share_links(links);
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].protocol, Protocol::Vless);
        assert_eq!(nodes[0].name, "US West");
        assert_eq!(nodes[1].protocol, Protocol::Trojan);
        assert_eq!(nodes[2].protocol, Protocol::Vmess);
        assert_eq!(nodes[2].server, "nl.example.com");
    }

    #[test]
    fn geo_maps_us_west_colo_and_rejects_unsafe_tz() {
        let trace = parse_cloudflare_trace("ip=198.51.100.10\nloc=US\ncolo=SJC\n").unwrap();
        let geo = resolve_geo(Some(&trace.country), Some(&trace.colo));
        assert_eq!(geo.timezone, "America/Los_Angeles");
        assert_eq!(geo.locale, "en-US");
        assert_eq!(safe_timezone("Europe/Berlin"), "Europe/Berlin");
        assert_eq!(safe_timezone("bad;tz"), "UTC");

        let pl = resolve_geo(Some("PL"), None);
        assert_eq!(pl.country, "PL");
        assert_eq!(pl.timezone, "Europe/Warsaw");
        assert_eq!(pl.locale, "pl-PL");

        let al = resolve_geo(Some("AL"), None);
        assert_eq!(al.country, "AL");
        assert_eq!(al.timezone, "Europe/Tirane");

        let br = resolve_geo(Some("BR"), None);
        assert_eq!(br.country, "BR");
        assert_eq!(br.timezone, "America/Sao_Paulo");
    }

    #[test]
    fn generates_zero_leak_sing_box_split_and_chain_config() {
        let main = ProxyNode {
            id: "vps".into(),
            name: "VPS".into(),
            protocol: Protocol::Vless,
            server: "vps.example.com".into(),
            port: 443,
            secret: "uuid-1".into(),
            params: BTreeMap::from([("security".into(), "tls".into())]),
        };
        let exit_hop = ProxyNode {
            id: "res".into(),
            name: "Clean Exit".into(),
            protocol: Protocol::Socks5,
            server: "exit.example.com".into(),
            port: 1080,
            secret: String::new(),
            params: BTreeMap::new(),
        };
        let apps = vec![
            AppTarget {
                display_name: "Claude".into(),
                identifier: "Claude".into(),
                server_id: None,
            },
            AppTarget {
                display_name: "Claude Path".into(),
                identifier: "/Applications/Claude.app/Contents/MacOS/Claude".into(),
                server_id: None,
            },
        ];
        let policy = ShieldPolicy {
            mode: RoutingMode::SplitPerApp,
            engine: TunnelEngine::SingBox,
            tun_enabled: true,
            chain_exit: Some(exit_hop),
            ..ShieldPolicy::default()
        };
        let cfg = generate_config(&main, &apps, &[], &policy);
        assert!(cfg.contains("\"proxy-chain-exit\""));
        assert!(cfg.contains("\"detour\": \"proxy-main\""));
        assert!(cfg.contains("\"::/0\""));
        assert!(cfg.contains("\"type\": \"tun\""));
        assert!(cfg.contains("\"process_name\""));
        assert!(cfg.contains("\"process_path\""));
        assert!(cfg.contains("\"final\": \"direct\""));
        assert!(cfg.contains("\"port\": 443"));
        // Split mode QUIC/IPv6 drops must be scoped (never blanket-rejecting direct browsers).
        let parsed_split = crate::json_mini::parse_json(&cfg).unwrap();
        let split_rules = parsed_split
            .get("route")
            .and_then(|r| r.get("rules"))
            .and_then(|v| match v {
                crate::json_mini::JsonValue::Array(arr) => Some(arr),
                _ => None,
            })
            .unwrap();
        for rule in split_rules {
            if rule.get("action").and_then(|v| v.as_str()) == Some("reject") {
                let scoped = rule.get("inbound").is_some()
                    || rule.get("process_name").is_some()
                    || rule.get("process_path").is_some()
                    || rule.get("process_path_regex").is_some();
                assert!(scoped, "Unscoped reject rule in SplitPerApp: {:?}", rule);
            }
        }

        let split_ks = crate::config::generate_split_killswitch_sing_box(&apps, 17890, 17891, false);
        assert!(split_ks.contains("\"type\": \"tun\""));
        assert!(split_ks.contains("\"action\": \"hijack-dns\""));
        assert!(split_ks.contains("\"detour\": \"direct\""));
        assert!(!split_ks.contains("\"type\": \"local\""));
        assert!(!split_ks.contains("\"com.apple.WebKit.Networking\""));
        assert!(split_ks.contains("\"action\": \"reject\""));
        assert!(split_ks.contains("\"process_name\""));
        assert!(split_ks.contains("\"process_path\""));
        assert!(split_ks.contains("\"final\": \"direct\""));
        assert!(!split_ks.contains("\"proxy-main\""));
        let rej_idx = split_ks.find("\"process_name\"").unwrap();
        let lan_idx = split_ks.find("\"ip_is_private\"").unwrap();
        assert!(rej_idx < lan_idx);

        let custom_dns_ks = crate::config::generate_split_killswitch_sing_box_with_dns(
            &apps,
            17890,
            17891,
            false,
            Some("192.168.1.1"),
        );
        assert!(custom_dns_ks.contains("\"server\": \"192.168.1.1\""));

        let wk_apps = vec![AppTarget {
            display_name: "Safari".into(),
            identifier: "/Applications/Safari.app".into(),
            server_id: None,
        }];
        let wk_ks = crate::config::generate_split_killswitch_sing_box(&wk_apps, 17890, 17891, true);
        assert!(wk_ks.contains("\"com.apple.WebKit.Networking\""));
    }

    #[test]
    fn generates_xray_config_with_asis_strategy() {
        let main = ProxyNode {
            id: "vps".into(),
            name: "VPS".into(),
            protocol: Protocol::Trojan,
            server: "uk.example.com".into(),
            port: 443,
            secret: "pass".into(),
            params: BTreeMap::new(),
        };
        let policy = ShieldPolicy {
            mode: RoutingMode::GlobalStrict,
            engine: TunnelEngine::Xray,
            ..ShieldPolicy::default()
        };
        let cfg = generate_config(&main, &[], &[], &policy);
        assert!(cfg.contains("\"domainStrategy\": \"AsIs\""));
        assert!(cfg.contains("\"routeOnly\": true"));
        assert!(cfg.contains("\"::/0\""));
    }

    #[test]
    fn environment_plan_isolates_split_mode_and_strips_child_core() {
        let geo = resolve_geo(Some("DE"), None);
        let split_plan = build_environment_plan(&geo, RoutingMode::SplitPerApp, 17890, 17891);
        assert!(split_plan.global_env.is_empty());
        assert_eq!(split_plan.scoped_env.get("TZ").map(String::as_str), Some("Europe/Berlin"));
        assert_eq!(split_plan.scoped_env.get("NODE_USE_ENV_PROXY").map(String::as_str), Some("1"));
        assert_eq!(
            split_plan.scoped_env.get("ALL_PROXY").map(String::as_str),
            Some("socks5h://127.0.0.1:17890")
        );

        let mut child_env = split_plan.scoped_env.clone();
        strip_proxy_environment(&mut child_env);
        assert!(!child_env.contains_key("HTTP_PROXY"));
        assert!(!child_env.contains_key("ALL_PROXY"));
        assert_eq!(child_env.get("PERROUTE_DISABLE_SHIELD").map(String::as_str), Some("1"));
        assert!(requires_clean_relaunch("Claude Desktop"));
        assert!(requires_clean_relaunch("Google Chrome"));
        assert!(!requires_clean_relaunch("CursorUIViewService"));
        assert!(!requires_clean_relaunch("com.apple.CodeSigningHelper"));
    }

    #[test]
    fn leak_gate_blocks_on_any_location_leak() {
        let geo = resolve_geo(Some("US"), Some("SJC"));
        let bad = LeakProbeInput {
            direct_ip: Some("203.0.113.5".into()),
            tunnel_ip: Some("203.0.113.5".into()),
            tunnel_country: Some("US".into()),
            dns_resolver_country: Some("IR".into()),
            ipv6_exposed: true,
            webrtc_leaks_local_or_isp: true,
            active_timezone: "Asia/Tehran".into(),
            pre_opened_unshielded_apps: vec!["Claude".into()],
        };
        let verdict = evaluate_leak_gate(&bad, &geo);
        assert!(!verdict.protected);
        assert_eq!(verdict.findings.len(), 6);

        let good = LeakProbeInput {
            direct_ip: Some("203.0.113.5".into()),
            tunnel_ip: Some("198.51.100.10".into()),
            tunnel_country: Some("US".into()),
            dns_resolver_country: Some("US".into()),
            ipv6_exposed: false,
            webrtc_leaks_local_or_isp: false,
            active_timezone: "America/Los_Angeles".into(),
            pre_opened_unshielded_apps: vec![],
        };
        let clean = evaluate_leak_gate(&good, &geo);
        assert!(clean.protected);
        assert!(clean.findings.is_empty());
    }

    #[test]
    fn parses_all_ss_variants_surrogates_clash_and_xhttp_configs() {
        let ss_links = "\
ss://YWVzLTI1Ni1nY206cGFzc3dvcmQ%3D@1.2.3.4:8388?plugin=v2ray-plugin&prefix=%16%03%01%00%A8%01%01#SS-SIP002-Escaped
ss://chacha20-ietf-poly1305:my:pass@5.6.7.8:9443#SS-Plain
ss://YWVzLTEyOC1nY206c2VjcmV0QDk5Ljk5Ljk5Ljk5OjEwNDQz#SS-Legacy
";
        let nodes = parse_share_links(ss_links);
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].protocol, Protocol::Shadowsocks);
        assert_eq!(nodes[0].param("method"), Some("aes-256-gcm"));
        assert_eq!(nodes[0].secret, "password");
        assert_eq!(nodes[0].param("plugin"), Some("v2ray-plugin"));
        assert_eq!(nodes[0].param("prefix_hex"), Some("16030100a80101"));
        assert_eq!(nodes[1].secret, "my:pass");
        assert_eq!(nodes[2].server, "99.99.99.99");
        assert_eq!(nodes[2].port, 10443);

        // UTF-16 surrogate pair in VMess remark (\ud83c\uddf5\ud83c\uddf1 -> 🇵🇱)
        let vmess_raw = r#"{"add":"pl.example.com","port":"443","id":"11111111-1111-1111-1111-111111111111","ps":"\ud83c\uddf5\ud83c\uddf1Poland","net":"ws"}"#;
        let parsed_vmess = crate::json_mini::parse_json(vmess_raw).unwrap();
        assert_eq!(parsed_vmess.get("ps").and_then(|v| v.as_str()), Some("🇵🇱Poland"));
        assert_eq!(parsed_vmess.get("port").and_then(|v| v.as_i64()), Some(443));

        // Clash YAML subscription
        let clash = "proxies:\n  - {name: ClashSS, type: ss, server: cl.example.com, port: 8388, cipher: aes-256-gcm, password: secret}\n";
        let clash_nodes = parse_share_links(clash);
        assert_eq!(clash_nodes.len(), 1);
        assert_eq!(clash_nodes[0].protocol, Protocol::Shadowsocks);
        assert_eq!(clash_nodes[0].name, "ClashSS");

        // Xray xhttp config generation
        let xhttp_node = parse_share_links(
            "vless://9658e6ef-1a00-4a47-9fec-c67375d40b49@nim.example.com:8010?type=xhttp&host=upload.example.com&path=%2F&mode=auto#XhttpNode",
        )
        .remove(0);
        let xcfg = generate_config(&xhttp_node, &[], &[], &ShieldPolicy { engine: TunnelEngine::Xray, ..ShieldPolicy::default() });
        assert!(xcfg.contains("\"xhttpSettings\""));
        assert!(xcfg.contains("\"host\": \"upload.example.com\""));

        // Xray JSON Array subscription format
        let xray_sub = r#"[{"remarks":"🇸🇮 TestNode","outbounds":[{"protocol":"vless","tag":"proxy","settings":{"vnext":[{"address":"nim.example.com","port":8010,"users":[{"id":"11111111-1111-1111-1111-111111111111","encryption":"none"}]}]},"streamSettings":{"network":"xhttp","xhttpSettings":{"mode":"auto","path":"/","host":"upload.example.com"}}},{"protocol":"freedom","tag":"DIRECT"}]}]"#;
        let xray_nodes = parse_share_links(xray_sub);
        assert_eq!(xray_nodes.len(), 1);
        assert_eq!(xray_nodes[0].name, "🇸🇮 TestNode");
        assert_eq!(xray_nodes[0].param("type"), Some("xhttp"));
        assert_eq!(xray_nodes[0].param("host"), Some("upload.example.com"));

        // Outline ssconf JSON + Estonia (EE) geo mapping
        let ssconf = r#"{"server":"192.0.2.10","server_port":9115,"password":"test-password","method":"aes-256-gcm","prefix":"\u0016\u0003\u0001\u0000\u00a8\u0001\u0001"}"#;
        let ssconf_nodes = parse_share_links(ssconf);
        assert_eq!(ssconf_nodes.len(), 1);
        assert_eq!(ssconf_nodes[0].protocol, Protocol::Shadowsocks);
        assert_eq!(ssconf_nodes[0].server, "192.0.2.10");
        assert_eq!(ssconf_nodes[0].port, 9115);
        assert_eq!(ssconf_nodes[0].param("prefix_hex"), Some("16030100a80101"));
        assert_eq!(crate::geo::resolve_geo(Some("EE"), Some("TLL")).timezone, "Europe/Tallinn");

        let cfg = crate::config::generate_xray_ping_batch_config(&[(&ssconf_nodes[0], 18100)]);
        assert!(cfg.contains("\"ping-in-0\""));
        assert!(cfg.contains("\"ping-out-0\""));
        assert!(cfg.contains("18100"));

        // Direct single Xray outbound JSON, SIP008 servers array JSON, raw VMess JSON, outline:// URI, and SS cipher normalization
        let single_xray = r#"{"protocol":"trojan","tag":"TrojanSingle","settings":{"servers":[{"address":"tr.example.com","port":"443","password":"pw"}]}}"#;
        let sx_nodes = parse_share_links(single_xray);
        assert_eq!(sx_nodes.len(), 1);
        assert_eq!(sx_nodes[0].protocol, Protocol::Trojan);
        assert_eq!(sx_nodes[0].port, 443);

        let sip008 = r#"{"servers":[{"remarks":"OutlineEU","server":"198.51.100.5","server_port":"8388","password":"sec","method":"chacha20-poly1305","prefix":"%16%03%01"}]}"#;
        let sip_nodes = parse_share_links(sip008);
        assert_eq!(sip_nodes.len(), 1);
        assert_eq!(sip_nodes[0].name, "OutlineEU");
        assert_eq!(sip_nodes[0].param("prefix_hex"), Some("160301"));
        let sip_cfg = generate_config(&sip_nodes[0], &[], &[], &ShieldPolicy { engine: TunnelEngine::Xray, ..ShieldPolicy::default() });
        assert!(sip_cfg.contains("chacha20-ietf-poly1305"));

        let outline_wrapped = parse_share_links("outline://ss://YWVzLTI1Ni1nY206cGFzcw==@94.101.186.97:9115/?outline=1#OutlineWrapped");
        assert_eq!(outline_wrapped.len(), 1);
        assert_eq!(outline_wrapped[0].protocol, Protocol::Shadowsocks);
        assert_eq!(outline_wrapped[0].name, "OutlineWrapped");

        let vmess_http_cfg = generate_config(
            &parse_share_links("vmess://eyJhZGQiOiJzdi5leGFtcGxlLmNvbSIsInBvcnQiOiI4MCIsImlkIjoiMTExMTExMTEtMTExMS0xMTExLTExMTEtMTExMTExMTExMTExIiwiYWlkIjoiMiIsIm5ldCI6InRjcCIsInR5cGUiOiJodHRwIiwiaG9zdCI6ImNkbi5leGFtcGxlLmNvbSIsInBhdGgiOiIvYXBpIiwicHMiOiJWTTIifQ==")[0],
            &[],
            &[],
            &ShieldPolicy { engine: TunnelEngine::Xray, ..ShieldPolicy::default() },
        );
        assert!(vmess_http_cfg.contains("\"alterId\": 2"));
        assert!(vmess_http_cfg.contains("\"tcpSettings\""));
        assert!(vmess_http_cfg.contains("cdn.example.com"));
    }

    #[test]
    fn multihop_isolates_hop2_dns_and_preserves_socks5_credentials() {
        let main = parse_share_links(
            "vless://11111111-1111-1111-1111-111111111111@vps.example.com:443?security=tls&sni=vps.example.com#Hop1",
        )
        .remove(0);
        let res_socks = parse_share_links(
            "socks5://alice:s3cr3t@res.uk.example.com:1080#ResUK",
        )
        .remove(0);

        let sb_cfg = generate_config(
            &main,
            &[],
            &[],
            &ShieldPolicy {
                mode: RoutingMode::GlobalStrict,
                engine: TunnelEngine::SingBox,
                chain_exit: Some(res_socks.clone()),
                ..ShieldPolicy::default()
            },
        );
        assert!(sb_cfg.contains("\"tag\": \"hop1-doh\""));
        assert!(sb_cfg.contains("\"detour\": \"proxy-main\""));
        assert!(sb_cfg.contains("\"domain_resolver\": \"hop1-doh\""));
        assert!(sb_cfg.contains("\"detour\": \"proxy-chain-exit\""));
        assert!(sb_cfg.contains("\"username\": \"alice\""));
        assert!(sb_cfg.contains("\"password\": \"s3cr3t\""));

        let xr_cfg = generate_config(
            &main,
            &[],
            &[],
            &ShieldPolicy {
                mode: RoutingMode::GlobalStrict,
                engine: TunnelEngine::Xray,
                chain_exit: Some(res_socks),
                ..ShieldPolicy::default()
            },
        );
        assert!(xr_cfg.contains("\"dialerProxy\": \"proxy-main\""));
        assert!(xr_cfg.contains("\"user\": \"alice\""));
        assert!(xr_cfg.contains("\"pass\": \"s3cr3t\""));
    }

    #[test]
    fn split_mode_isolates_per_app_dns_and_direct_domain_resolver() {
        let main = parse_share_links("vless://11111111-1111-1111-1111-111111111111@main.example.com:443#PL").remove(0);
        let tr = parse_share_links("vless://22222222-2222-2222-2222-222222222222@tr.example.com:443#TR").remove(0);
        let apps = vec![AppTarget {
            display_name: "Claude".into(),
            identifier: "Claude".into(),
            server_id: Some(tr.id.clone()),
        }];
        let cfg = generate_config(
            &main,
            &apps,
            &[tr.clone()],
            &ShieldPolicy {
                mode: RoutingMode::SplitPerApp,
                engine: TunnelEngine::SingBox,
                tun_enabled: true,
                ..ShieldPolicy::default()
            },
        );
        assert!(cfg.contains("\"domain_resolver\": \"local-dns\""));
        assert!(cfg.contains("\"Claude Helper (Plugin)\""));
        let doh_tag = format!("\"tag\": \"doh-{}\"", tr.id.replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
        assert!(cfg.contains(&doh_tag) || cfg.contains("\"doh-"));
    }
}
