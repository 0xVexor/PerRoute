use crate::json_mini::JsonValue;
use crate::model::{AppTarget, Protocol, ProxyNode, RoutingMode, ShieldPolicy, TunnelEngine};

/// Generates strict zero-leak configurations for `sing-box` or `xray-core` enforcing:
/// - `AsIs` domain strategy (no local DNS leak before routing)
/// - Remote DNS over proxy + optional FakeDNS
/// - IPv6 blackhole when exit lacks IPv6
/// - UDP/443 QUIC blocking (prevents browser HTTP/3 bypass)
/// - True per-app split-tunneling (`SplitPerApp`) vs full-system (`GlobalStrict`)
/// - Optional multi-hop chain exit (`detour` / `dialerProxy`)
pub fn generate_config(
    main_node: &ProxyNode,
    apps: &[AppTarget],
    extra_nodes: &[ProxyNode],
    policy: &ShieldPolicy,
) -> String {
    match policy.engine {
        TunnelEngine::SingBox => generate_sing_box(main_node, apps, extra_nodes, policy),
        TunnelEngine::Xray => generate_xray(main_node, apps, extra_nodes, policy),
    }
}

fn tun_inbound(strict: bool, capture_ipv6: bool) -> JsonValue {
    let mut addresses = vec![JsonValue::Str("172.19.0.1/30".into())];
    if capture_ipv6 {
        addresses.push(JsonValue::Str("fdfe:dcba:9876::1/126".into()));
    }
    // On macOS the mixed stack's host TCP path can stall behind another utun
    // even while SOCKS is healthy. Use the same stack during Split lockdown.
    let stack = if cfg!(target_os = "macos") { "gvisor" } else { "mixed" };
    JsonValue::obj(vec![
        ("type", JsonValue::Str("tun".into())),
        ("tag", JsonValue::Str("tun-in".into())),
        ("address", JsonValue::Array(addresses)),
        ("mtu", JsonValue::Number(1500)),
        ("auto_route", JsonValue::Bool(true)),
        ("strict_route", JsonValue::Bool(strict)),
        ("stack", JsonValue::Str(stack.into())),
        ("route_exclude_address", JsonValue::Array(vec![JsonValue::Str("127.0.0.0/8".into())])),
    ])
}

fn generate_sing_box(
    main_node: &ProxyNode,
    apps: &[AppTarget],
    extra_nodes: &[ProxyNode],
    policy: &ShieldPolicy,
) -> String {
    let mut outbounds = vec![
        sing_box_outbound(main_node, "proxy-main", None, "local-dns"),
        JsonValue::obj(vec![
            ("type", JsonValue::Str("direct".into())),
            ("tag", JsonValue::Str("direct".into())),
            ("domain_resolver", JsonValue::Str("local-dns".into())),
            ("tcp_keep_alive", JsonValue::Str("30s".into())),
            ("tcp_keep_alive_interval", JsonValue::Str("15s".into())),
        ]),
    ];

    for node in extra_nodes {
        let tag = format!("proxy-{}", sanitize_tag(&node.id));
        outbounds.push(sing_box_outbound(node, &tag, None, "local-dns"));
    }

    let final_main_tag = if let Some(chain_exit) = &policy.chain_exit {
        outbounds.push(sing_box_outbound(
            chain_exit,
            "proxy-chain-exit",
            Some("proxy-main"),
            "hop1-doh",
        ));
        "proxy-chain-exit".to_string()
    } else {
        "proxy-main".to_string()
    };

    let doh_host = policy
        .remote_dns
        .strip_prefix("https://")
        .or_else(|| policy.remote_dns.strip_prefix("http://"))
        .and_then(|s| s.split('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or("1.1.1.1");

    let mut dns_servers = vec![JsonValue::obj(vec![
        ("tag", JsonValue::Str("remote-doh".into())),
        ("type", JsonValue::Str("https".into())),
        ("server", JsonValue::Str(doh_host.into())),
        ("detour", JsonValue::Str(final_main_tag.clone())),
    ])];
    if policy.chain_exit.is_some() {
        // Resolve the 2nd hop's hostname through Hop 1 so ISP DNS never sees or poisons Hop 2.
        dns_servers.push(JsonValue::obj(vec![
            ("tag", JsonValue::Str("hop1-doh".into())),
            ("type", JsonValue::Str("https".into())),
            ("server", JsonValue::Str(doh_host.into())),
            ("detour", JsonValue::Str("proxy-main".into())),
        ]));
    }
    dns_servers.push(JsonValue::obj(vec![
        ("tag", JsonValue::Str("local-dns".into())),
        ("type", JsonValue::Str("local".into())),
    ]));

    let mut dns_rules: Vec<JsonValue> = Vec::new();
    if policy.mode == RoutingMode::SplitPerApp {
        let mut added_doh_tags = Vec::new();
        for app in apps {
            let Some(ref sid) = app.server_id else {
                continue;
            };
            let proxy_tag = format!("proxy-{}", sanitize_tag(sid));
            if !outbounds
                .iter()
                .any(|o| o.get("tag").and_then(|v| v.as_str()) == Some(proxy_tag.as_str()))
            {
                continue;
            }
            let doh_tag = format!("doh-{}", sanitize_tag(sid));
            if !added_doh_tags.contains(&doh_tag) {
                added_doh_tags.push(doh_tag.clone());
                dns_servers.push(JsonValue::obj(vec![
                    ("tag", JsonValue::Str(doh_tag.clone())),
                    ("type", JsonValue::Str("https".into())),
                    ("server", JsonValue::Str(doh_host.into())),
                    ("detour", JsonValue::Str(proxy_tag)),
                ]));
            }
            append_split_app_rules(
                std::slice::from_ref(app),
                policy.tun_enabled,
                false,
                |_| ("server", JsonValue::Str(doh_tag.clone())),
                &mut dns_rules,
            );
        }
    }

    let mut dns_fields = vec![
        ("servers", JsonValue::Array(dns_servers)),
        ("strategy", JsonValue::Str("ipv4_only".into())),
    ];
    if !dns_rules.is_empty() {
        dns_fields.push(("rules", JsonValue::Array(dns_rules)));
        dns_fields.push(("final", JsonValue::Str("remote-doh".into())));
    }
    let dns = JsonValue::obj(dns_fields);

    let mut inbound_list = vec![
        JsonValue::obj(vec![
            ("type", JsonValue::Str("socks".into())),
            ("tag", JsonValue::Str("socks-in".into())),
            ("listen", JsonValue::Str("127.0.0.1".into())),
            ("listen_port", JsonValue::Number(policy.socks_port as i64)),
        ]),
        JsonValue::obj(vec![
            ("type", JsonValue::Str("http".into())),
            ("tag", JsonValue::Str("http-in".into())),
            ("listen", JsonValue::Str("127.0.0.1".into())),
            ("listen_port", JsonValue::Number(policy.http_port as i64)),
        ]),
    ];
    if policy.tun_enabled && (policy.mode == RoutingMode::GlobalStrict || !apps.is_empty()) {
        inbound_list.push(tun_inbound(policy.mode == RoutingMode::GlobalStrict, policy.blackhole_ipv6));
    }
    let inbounds = JsonValue::Array(inbound_list);

    let mut rules = vec![
        JsonValue::obj(vec![
            ("action", JsonValue::Str("sniff".into())),
        ]),
        JsonValue::obj(vec![
            ("protocol", JsonValue::Str("dns".into())),
            ("action", JsonValue::Str("hijack-dns".into())),
        ]),
    ];

    let push_scoped_drop = |rules: &mut Vec<JsonValue>, extra_pairs: Vec<(&'static str, JsonValue)>| {
        if policy.mode == RoutingMode::GlobalStrict {
            rules.push(JsonValue::obj(extra_pairs));
            return;
        }
        let mut socks_http = vec![(
            "inbound",
            JsonValue::Array(vec![
                JsonValue::Str("socks-in".into()),
                JsonValue::Str("http-in".into()),
            ]),
        )];
        socks_http.extend(extra_pairs.clone());
        rules.push(JsonValue::obj(socks_http));
        if policy.tun_enabled && !apps.is_empty() {
            let mut proc_names = Vec::new();
            let mut proc_paths = Vec::new();
            let mut proc_regexes = Vec::new();
            for app in apps {
                if app.identifier.contains('/') || app.identifier.contains('\\') {
                    proc_paths.push(JsonValue::Str(app.identifier.clone()));
                    if let Some(rx) = app_bundle_root_regex(&app.identifier) {
                        proc_regexes.push(JsonValue::Str(rx));
                    }
                } else if app.is_catalog_command() {
                    proc_names.push(JsonValue::Str(app.identifier.clone()));
                } else {
                    for name in expanded_sing_box_process_names(&app.identifier) {
                        proc_names.push(JsonValue::Str(name));
                    }
                    if let Some(rx) = app_bundle_path_regex(&app.identifier) {
                        proc_regexes.push(JsonValue::Str(rx));
                    }
                }
            }
            if !proc_names.is_empty() {
                let mut r = vec![("process_name", JsonValue::Array(proc_names))];
                r.extend(extra_pairs.clone());
                rules.push(JsonValue::obj(r));
            }
            if !proc_paths.is_empty() {
                let mut r = vec![("process_path", JsonValue::Array(proc_paths))];
                r.extend(extra_pairs.clone());
                rules.push(JsonValue::obj(r));
            }
            if !proc_regexes.is_empty() {
                let mut r = vec![("process_path_regex", JsonValue::Array(proc_regexes))];
                r.extend(extra_pairs);
                rules.push(JsonValue::obj(r));
            }
        }
    };

    if policy.block_quic {
        push_scoped_drop(
            &mut rules,
            vec![
                ("network", JsonValue::Str("udp".into())),
                ("port", JsonValue::Number(443)),
                ("action", JsonValue::Str("reject".into())),
            ],
        );
    }

    append_tls_hostname_routes(&mut rules, apps, policy, &final_main_tag);

    if policy.blackhole_ipv6 {
        push_scoped_drop(
            &mut rules,
            vec![
                (
                    "ip_cidr",
                    JsonValue::Array(vec![JsonValue::Str("::/0".into())]),
                ),
                ("action", JsonValue::Str("reject".into())),
            ],
        );
    }

    // Shared networking helpers need the same transport restrictions as the
    // selected process, scoped to its service domains. Never match all WebKit.
    if policy.mode == RoutingMode::SplitPerApp && policy.tun_enabled {
        for app in apps {
            let domains = service_domains(app);
            if domains.is_empty() { continue; }
            if policy.block_quic {
                let mut fields = shared_service_match(domains);
                fields.extend([
                    ("network", JsonValue::Str("udp".into())),
                    ("port", JsonValue::Number(443)),
                    ("action", JsonValue::Str("reject".into())),
                ]);
                rules.push(JsonValue::obj(fields));
            }
            if policy.blackhole_ipv6 {
                let mut fields = shared_service_match(domains);
                fields.extend([
                    ("ip_version", JsonValue::Number(6)),
                    ("action", JsonValue::Str("reject".into())),
                ]);
                rules.push(JsonValue::obj(fields));
            }
        }
    }

    if policy.isolate_lan {
        push_scoped_drop(&mut rules, vec![
            ("ip_is_private", JsonValue::Bool(true)),
            ("action", JsonValue::Str("reject".into())),
        ]);
    }

    match policy.mode {
        RoutingMode::SplitPerApp => {
            append_split_app_rules(
                apps,
                policy.tun_enabled,
                true,
                |app| ("outbound", JsonValue::Str(app_outbound(app, &final_main_tag))),
                &mut rules,
            );
            // Explicit SOCKS/HTTP loopback clients (e.g. Claude Code CLI, Workspace browsers) go via tunnel.
            rules.push(JsonValue::obj(vec![
                (
                    "inbound",
                    JsonValue::Array(vec![
                        JsonValue::Str("socks-in".into()),
                        JsonValue::Str("http-in".into()),
                    ]),
                ),
                ("outbound", JsonValue::Str(final_main_tag.clone())),
            ]));
        }
        RoutingMode::GlobalStrict => {
            rules.push(JsonValue::obj(vec![
                ("outbound", JsonValue::Str(final_main_tag.clone())),
            ]));
        }
    }

    let final_outbound = match policy.mode {
        RoutingMode::SplitPerApp => "direct",
        RoutingMode::GlobalStrict => final_main_tag.as_str(),
    };

    let root = JsonValue::obj(vec![
        (
            "log",
            JsonValue::obj(vec![("level", JsonValue::Str("warn".into()))]),
        ),
        ("dns", dns),
        ("inbounds", inbounds),
        ("outbounds", JsonValue::Array(outbounds)),
        (
            "route",
            JsonValue::obj(vec![
                ("default_domain_resolver", JsonValue::Str("remote-doh".into())),
                ("rules", JsonValue::Array(rules)),
                ("final", JsonValue::Str(final_outbound.into())),
                ("auto_detect_interface", JsonValue::Bool(true)),
            ]),
        ),
    ]);

    root.to_pretty_string()
}

/// Builds a lightweight `sing-box` TUN config that isolates and blocks ONLY the selected `apps`
/// (even across app restarts) while allowing all other macOS apps to continue using direct internet.
pub fn generate_split_killswitch_sing_box(
    apps: &[AppTarget],
    socks_port: u16,
    http_port: u16,
    isolate_lan: bool,
) -> String {
    generate_split_killswitch_sing_box_with_dns(apps, socks_port, http_port, isolate_lan, None)
}

/// Same as `generate_split_killswitch_sing_box`, with an explicit direct UDP DNS server IP
/// (e.g., detected macOS router/ISP DNS) so DNS inside TUN never loops or depends on `1.1.1.1`.
pub fn generate_split_killswitch_sing_box_with_dns(
    apps: &[AppTarget],
    socks_port: u16,
    http_port: u16,
    isolate_lan: bool,
    direct_dns_ip: Option<&str>,
) -> String {
    let dns_ip = direct_dns_ip
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.parse::<std::net::IpAddr>().is_ok())
        .unwrap_or("1.1.1.1");
    let dns = JsonValue::obj(vec![
        (
            "servers",
            JsonValue::Array(vec![JsonValue::obj(vec![
                ("tag", JsonValue::Str("direct-dns".into())),
                ("type", JsonValue::Str("udp".into())),
                ("server", JsonValue::Str(dns_ip.into())),
                ("detour", JsonValue::Str("direct".into())),
            ])]),
        ),
        ("strategy", JsonValue::Str("ipv4_only".into())),
    ]);

    let inbounds = JsonValue::Array(vec![
        JsonValue::obj(vec![
            ("type", JsonValue::Str("socks".into())),
            ("tag", JsonValue::Str("socks-in".into())),
            ("listen", JsonValue::Str("127.0.0.1".into())),
            ("listen_port", JsonValue::Number(socks_port as i64)),
        ]),
        JsonValue::obj(vec![
            ("type", JsonValue::Str("http".into())),
            ("tag", JsonValue::Str("http-in".into())),
            ("listen", JsonValue::Str("127.0.0.1".into())),
            ("listen_port", JsonValue::Number(http_port as i64)),
        ]),
        tun_inbound(false, true),
    ]);

    let outbounds = JsonValue::Array(vec![JsonValue::obj(vec![
        ("type", JsonValue::Str("direct".into())),
        ("tag", JsonValue::Str("direct".into())),
        ("domain_resolver", JsonValue::Str("direct-dns".into())),
    ])]);

    let mut rules = vec![
        JsonValue::obj(vec![("action", JsonValue::Str("sniff".into()))]),
        JsonValue::obj(vec![
            (
                "inbound",
                JsonValue::Array(vec![
                    JsonValue::Str("socks-in".into()),
                    JsonValue::Str("http-in".into()),
                ]),
            ),
            ("action", JsonValue::Str("reject".into())),
        ]),
    ];

    append_split_app_rules(
        apps,
        true,
        true,
        |_| ("action", JsonValue::Str("reject".into())),
        &mut rules,
    );

    // Reject DNS from a locked app before forwarding other clients' DNS.
    rules.push(JsonValue::obj(vec![
        ("protocol", JsonValue::Str("dns".into())),
        ("action", JsonValue::Str("hijack-dns".into())),
    ]));

    if !isolate_lan {
        rules.push(JsonValue::obj(vec![
            ("ip_is_private", JsonValue::Bool(true)),
            ("outbound", JsonValue::Str("direct".into())),
        ]));
    }

    JsonValue::obj(vec![
        (
            "log",
            JsonValue::obj(vec![("level", JsonValue::Str("warn".into()))]),
        ),
        ("dns", dns),
        ("inbounds", inbounds),
        ("outbounds", outbounds),
        (
            "route",
            JsonValue::obj(vec![
                ("default_domain_resolver", JsonValue::Str("direct-dns".into())),
                ("rules", JsonValue::Array(rules)),
                ("final", JsonValue::Str("direct".into())),
                ("auto_detect_interface", JsonValue::Bool(true)),
            ]),
        ),
    ])
    .to_pretty_string()
}

const GEMINI_DOMAINS: &[&str] = &[
    "gemini.google.com", "bard.google.com", "accounts.google.com", "oauth2.googleapis.com",
    "generativelanguage.googleapis.com", "cloudaicompanion.googleapis.com",
    "alkalimakersuite-pa.clients6.google.com", "www.gstatic.com", "ssl.gstatic.com",
    "fonts.gstatic.com", "lh3.googleusercontent.com", "robinfrontend-pa.googleapis.com",
    "webchannel-robinfrontend-pa.googleapis.com", "apis.google.com", "www.googleapis.com",
    "fonts.googleapis.com", "content.googleapis.com", "accountlinking-pa.googleapis.com",
];
const CHATGPT_DOMAINS: &[&str] = &[
    "chatgpt.com", "openai.com", "oaistatic.com", "oaiusercontent.com",
    "auth.openai.com", "api.openai.com", "cdn.oaistatic.com", "ws.chatgpt.com",
];

fn service_domains(app: &AppTarget) -> &'static [&'static str] {
    if app.is_catalog_command() { return &[]; }
    let id = app.identifier.trim().to_ascii_lowercase();
    let bundle = id.split('/').find(|s| s.ends_with(".app")).unwrap_or(&id);
    match bundle.trim_end_matches(".app") {
        "chatgpt" => CHATGPT_DOMAINS,
        "gemini" => GEMINI_DOMAINS,
        _ => &[],
    }
}

fn shared_service_match(domains: &[&str]) -> Vec<(&'static str, JsonValue)> {
    vec![
        ("process_name", JsonValue::Array(
            ["com.apple.WebKit.Networking", "nsurlsessiond"]
                .into_iter().map(|name| JsonValue::Str(name.into())).collect(),
        )),
        ("domain_suffix", JsonValue::Array(
            domains.iter().map(|domain| JsonValue::Str((*domain).into())).collect(),
        )),
    ]
}

fn app_outbound(app: &AppTarget, main: &str) -> String {
    app.server_id.as_deref().map(|id| format!("proxy-{}", sanitize_tag(id)))
        .unwrap_or_else(|| main.to_owned())
}

// A TUN TCP connection may already have been accepted before the IPv6 reject.
// Some TLS clients then retry the same AAAA address forever. Hand the exact
// sniffed hostname to the proxy instead. Never dial the original IPv6 address.
fn append_tls_hostname_routes(
    rules: &mut Vec<JsonValue>, apps: &[AppTarget], policy: &ShieldPolicy, main: &str,
) {
    if !policy.tun_enabled || !policy.blackhole_ipv6 {
        return;
    }
    let mut add = |host: &str, outbound: &str, process: Option<(&str, JsonValue)>| {
        let mut fields = vec![
            ("inbound", JsonValue::Str("tun-in".into())),
            ("network", JsonValue::Str("tcp".into())),
            ("protocol", JsonValue::Str("tls".into())),
            ("port", JsonValue::Number(443)),
            ("ip_version", JsonValue::Number(6)),
            ("domain", JsonValue::Str(host.into())),
            ("action", JsonValue::Str("route".into())),
            ("override_address", JsonValue::Str(host.into())),
            ("outbound", JsonValue::Str(outbound.into())),
        ];
        if let Some(pair) = process { fields.push(pair); }
        rules.push(JsonValue::obj(fields));
    };
    if policy.mode == RoutingMode::GlobalStrict {
        for host in GEMINI_DOMAINS.iter().chain(CHATGPT_DOMAINS) {
            add(host, main, None);
        }
        return;
    }
    for app in apps {
        let domains = service_domains(app);
        if domains.is_empty() { continue; }
        let outbound = app_outbound(app, main);
        let mut names = vec!["com.apple.WebKit.Networking".to_owned(), "nsurlsessiond".to_owned()];
        let path = if app.identifier.contains('/') {
            app_bundle_root_regex(&app.identifier)
        } else {
            names.extend(expanded_sing_box_process_names(&app.identifier));
            app_bundle_path_regex(&app.identifier)
        };
        let names = JsonValue::Array(names.into_iter().map(JsonValue::Str).collect());
        for host in domains {
            add(host, &outbound, Some(("process_name", names.clone())));
            if let Some(ref pattern) = path {
                add(host, &outbound, Some(("process_path_regex", JsonValue::Str(pattern.clone()))));
            }
        }
    }
}

fn append_split_app_rules(
    apps: &[AppTarget],
    tun_enabled: bool,
    include_webkit_xpc: bool,
    mut action_for_app: impl FnMut(&AppTarget) -> (&'static str, JsonValue),
    rules: &mut Vec<JsonValue>,
) {
    // Shared macOS networking processes also serve unrelated apps. Match the
    // sniffed host as well, before Safari's generic WebKit fallback.
    if tun_enabled && include_webkit_xpc {
        for app in apps {
            let domains = service_domains(app);
            if domains.is_empty() {
                continue;
            }
            let mut fields = shared_service_match(domains);
            fields.push(action_for_app(app));
            rules.push(JsonValue::obj(fields));
        }
    }
    for app in apps {
        let (act_key, act_val) = action_for_app(app);
        if app.is_catalog_command() {
            rules.push(JsonValue::obj(vec![
                ("process_name", JsonValue::Array(vec![JsonValue::Str(app.identifier.clone())])),
                (act_key, act_val),
            ]));
            continue;
        }
        // Shared networking daemons cannot be attributed to an individual app.
        // Safari relies on WebKit XPC. Never proxy every URLSession for one app.
        let lower_id = app.identifier.to_ascii_lowercase();
        if lower_id.trim_end_matches(".app") == "safari" || lower_id.contains("/safari.app") {
            if tun_enabled && include_webkit_xpc {
                rules.push(JsonValue::obj(vec![
                    ("process_name", JsonValue::Array(vec![JsonValue::Str("com.apple.WebKit.Networking".into())])),
                    (act_key, act_val.clone()),
                ]));
            }
        }
        if app.identifier.contains('/') || app.identifier.contains('\\') {
            rules.push(JsonValue::obj(vec![
                (
                    "process_path",
                    JsonValue::Array(vec![JsonValue::Str(app.identifier.clone())]),
                ),
                (act_key, act_val.clone()),
            ]));
            if let Some(bundle_rx) = app_bundle_root_regex(&app.identifier) {
                rules.push(JsonValue::obj(vec![
                    (
                        "process_path_regex",
                        JsonValue::Array(vec![JsonValue::Str(bundle_rx)]),
                    ),
                    (act_key, act_val),
                ]));
            }
        } else {
            let proc_names = expanded_sing_box_process_names(&app.identifier);
            rules.push(JsonValue::obj(vec![
                (
                    "process_name",
                    JsonValue::Array(proc_names.into_iter().map(JsonValue::Str).collect()),
                ),
                (act_key, act_val.clone()),
            ]));
            if let Some(bundle_rx) = app_bundle_path_regex(&app.identifier) {
                rules.push(JsonValue::obj(vec![
                    (
                        "process_path_regex",
                        JsonValue::Array(vec![JsonValue::Str(bundle_rx)]),
                    ),
                    (act_key, act_val),
                ]));
            }
        }
    }

}

fn expanded_sing_box_process_names(id: &str) -> Vec<String> {
    let mut out = vec![id.to_string()];
    let lower = id.trim().to_ascii_lowercase();
    let extra: &[&str] = match lower.as_str() {
        "gemini" => &[
            "agy",
            "GeminiAppLauncher",
            "Gemini Helper",
            "Gemini Helper (Renderer)",
            "Gemini Helper (GPU)",
            "language_server_macos_arm",
            "language_server_macos_x64",
        ],
        "claude" => &[
            "Claude Helper",
            "Claude Helper (Renderer)",
            "Claude Helper (GPU)",
            "Claude Helper (Plugin)",
            "claude",
        ],
        "cursor" => &["Cursor Helper", "Cursor Helper (Renderer)", "cursor"],
        "windsurf" => &["Windsurf Helper", "Windsurf Helper (Renderer)", "windsurf"],
        "antigravity" => &["Antigravity Helper", "Antigravity Helper (Renderer)", "antigravity"],
        "chatgpt" => &["ChatGPT Helper", "ChatGPTHelper"],
        "codex" => &["Codex", "Codex (Aperitif)", "Codex Helper", "codex"],
        "telegram" => &["Telegram Lite"],
        "google chrome" => &["Google Chrome Helper", "Google Chrome Helper (Renderer)", "Google Chrome Helper (GPU)"],
        "brave browser" => &["Brave Browser Helper", "Brave Browser Helper (Renderer)", "Brave Browser Helper (GPU)"],
        "microsoft edge" => &["Microsoft Edge Helper", "Microsoft Edge Helper (Renderer)", "Microsoft Edge Helper (GPU)"],
        "arc" => &["Arc Helper", "Arc Helper (Renderer)", "Arc Helper (GPU)"],
        "vivaldi" => &["Vivaldi Helper", "Vivaldi Helper (Renderer)"],
        "opera" => &["Opera Helper", "Opera Helper (Renderer)"],
        "slack" => &["Slack Helper", "Slack Helper (Renderer)", "Slack Helper (GPU)"],
        "discord" => &["Discord Helper", "Discord Helper (Renderer)", "Discord Helper (GPU)"],
        "firefox" => &["plugin-container", "firefox-bin"],
        _ => &[],
    };
    for name in extra {
        if !out.iter().any(|x| x == name) {
            out.push((*name).to_string());
        }
    }
    out
}

fn escape_process_path(path: &str) -> String {
    let mut escaped = String::new();
    for ch in path.chars() {
        if r"\.[]{}()+*?^$|".contains(ch) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn app_bundle_root_regex(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let idx = lower.match_indices(".app").map(|(index, _)| index)
        .find(|index| matches!(path.as_bytes().get(index + 4), None | Some(b'/') | Some(b'\\')))?;
    let end = idx + 4;
    let root = &path[..end];
    let escaped = escape_process_path(root);
    // macOS can report the physical path (e.g. /private/var) even when
    // LaunchServices supplied a symlink. Keep both anchors for app updates.
    #[cfg(target_os = "macos")]
    if let Ok(real) = std::fs::canonicalize(root) {
        if let Some(real) = real.to_str().filter(|v| *v != root && v.ends_with(".app")) {
            return Some(format!("^({escaped}|{})/", escape_process_path(real)));
        }
    }
    Some(format!("^{escaped}/"))
}

fn app_bundle_path_regex(id: &str) -> Option<String> {
    let trimmed = id.trim().trim_end_matches(".app");
    if trimmed.is_empty() || trimmed.ends_with(".exe") {
        return None;
    }
    let escaped = escape_process_path(trimmed);
    Some(format!("/{escaped}\\.app/"))
}

fn generate_xray(
    main_node: &ProxyNode,
    apps: &[AppTarget],
    extra_nodes: &[ProxyNode],
    policy: &ShieldPolicy,
) -> String {
    let mut outbounds = vec![
        xray_outbound(main_node, "proxy-main", None),
        JsonValue::obj(vec![
            ("tag", JsonValue::Str("direct".into())),
            ("protocol", JsonValue::Str("freedom".into())),
            ("settings", JsonValue::obj(vec![])),
        ]),
        JsonValue::obj(vec![
            ("tag", JsonValue::Str("block".into())),
            ("protocol", JsonValue::Str("blackhole".into())),
            ("settings", JsonValue::obj(vec![])),
        ]),
    ];

    for node in extra_nodes {
        let tag = format!("proxy-{}", sanitize_tag(&node.id));
        outbounds.push(xray_outbound(node, &tag, None));
    }

    let final_main_tag = if let Some(chain_exit) = &policy.chain_exit {
        outbounds.push(xray_outbound(
            chain_exit,
            "proxy-chain-exit",
            Some("proxy-main"),
        ));
        "proxy-chain-exit".to_string()
    } else {
        "proxy-main".to_string()
    };

    let sniffing = JsonValue::obj(vec![
        ("enabled", JsonValue::Bool(true)),
        (
            "destOverride",
            JsonValue::Array(vec![
                JsonValue::Str("http".into()),
                JsonValue::Str("tls".into()),
                JsonValue::Str("quic".into()),
            ]),
        ),
        ("routeOnly", JsonValue::Bool(true)),
    ]);

    let inbounds = JsonValue::Array(vec![
        JsonValue::obj(vec![
            ("tag", JsonValue::Str("perroute-socks".into())),
            ("listen", JsonValue::Str("127.0.0.1".into())),
            ("port", JsonValue::Number(policy.socks_port as i64)),
            ("protocol", JsonValue::Str("socks".into())),
            ("settings", JsonValue::obj(vec![("udp", JsonValue::Bool(true))])),
            ("sniffing", sniffing.clone()),
        ]),
        JsonValue::obj(vec![
            ("tag", JsonValue::Str("perroute-http".into())),
            ("listen", JsonValue::Str("127.0.0.1".into())),
            ("port", JsonValue::Number(policy.http_port as i64)),
            ("protocol", JsonValue::Str("http".into())),
            ("settings", JsonValue::obj(vec![])),
            ("sniffing", sniffing),
        ]),
    ]);

    let mut rules = Vec::new();
    if policy.block_quic {
        rules.push(JsonValue::obj(vec![
            ("type", JsonValue::Str("field".into())),
            ("network", JsonValue::Str("udp".into())),
            ("port", JsonValue::Str("443".into())),
            ("outboundTag", JsonValue::Str("block".into())),
        ]));
    }
    if policy.blackhole_ipv6 {
        rules.push(JsonValue::obj(vec![
            ("type", JsonValue::Str("field".into())),
            ("ip", JsonValue::Array(vec![JsonValue::Str("::/0".into())])),
            ("outboundTag", JsonValue::Str("block".into())),
        ]));
    }
    if policy.isolate_lan {
        rules.push(JsonValue::obj(vec![
            ("type", JsonValue::Str("field".into())),
            (
                "ip",
                JsonValue::Array(vec![
                    JsonValue::Str("geoip:private".into()),
                    JsonValue::Str("127.0.0.0/8".into()),
                    JsonValue::Str("fc00::/7".into()),
                    JsonValue::Str("fe80::/10".into()),
                ]),
            ),
            ("outboundTag", JsonValue::Str("block".into())),
        ]));
    }

    if policy.mode == RoutingMode::SplitPerApp {
        for app in apps {
            let target_tag = app
                .server_id
                .as_deref()
                .map(|id| format!("proxy-{}", sanitize_tag(id)))
                .unwrap_or_else(|| final_main_tag.clone());
            rules.push(JsonValue::obj(vec![
                ("type", JsonValue::Str("field".into())),
                (
                    "process",
                    JsonValue::Array(vec![JsonValue::Str(app.identifier.clone())]),
                ),
                ("outboundTag", JsonValue::Str(target_tag)),
            ]));
        }
    }

    rules.push(JsonValue::obj(vec![
        ("type", JsonValue::Str("field".into())),
        (
            "inboundTag",
            JsonValue::Array(vec![
                JsonValue::Str("perroute-socks".into()),
                JsonValue::Str("perroute-http".into()),
            ]),
        ),
        ("outboundTag", JsonValue::Str(final_main_tag)),
    ]));

    let root = JsonValue::obj(vec![
        (
            "log",
            JsonValue::obj(vec![("loglevel", JsonValue::Str("warning".into()))]),
        ),
        ("inbounds", inbounds),
        ("outbounds", JsonValue::Array(outbounds)),
        (
            "routing",
            JsonValue::obj(vec![
                ("domainStrategy", JsonValue::Str("AsIs".into())),
                ("rules", JsonValue::Array(rules)),
            ]),
        ),
    ]);
    root.to_pretty_string()
}

/// Generates a multi-inbound Xray config so a batch of proxy nodes can be URL-tested
/// concurrently end-to-end (`socks-ping-<i>` -> `out-ping-<i>`).
pub fn generate_xray_ping_batch_config(nodes_with_ports: &[(&ProxyNode, u16)]) -> String {
    let mut inbounds = Vec::with_capacity(nodes_with_ports.len());
    let mut outbounds = Vec::with_capacity(nodes_with_ports.len() + 2);
    let mut rules = Vec::with_capacity(nodes_with_ports.len());

    for (idx, (node, port)) in nodes_with_ports.iter().enumerate() {
        let in_tag = format!("ping-in-{idx}");
        let out_tag = format!("ping-out-{idx}");
        inbounds.push(JsonValue::obj(vec![
            ("tag", JsonValue::Str(in_tag.clone())),
            ("listen", JsonValue::Str("127.0.0.1".into())),
            ("port", JsonValue::Number(*port as i64)),
            ("protocol", JsonValue::Str("socks".into())),
            ("settings", JsonValue::obj(vec![("udp", JsonValue::Bool(false))])),
        ]));
        outbounds.push(xray_outbound(node, &out_tag, None));
        rules.push(JsonValue::obj(vec![
            ("type", JsonValue::Str("field".into())),
            ("inboundTag", JsonValue::Array(vec![JsonValue::Str(in_tag)])),
            ("outboundTag", JsonValue::Str(out_tag)),
        ]));
    }

    outbounds.push(JsonValue::obj(vec![
        ("tag", JsonValue::Str("direct".into())),
        ("protocol", JsonValue::Str("freedom".into())),
        ("settings", JsonValue::obj(vec![])),
    ]));
    outbounds.push(JsonValue::obj(vec![
        ("tag", JsonValue::Str("block".into())),
        ("protocol", JsonValue::Str("blackhole".into())),
        ("settings", JsonValue::obj(vec![])),
    ]));

    JsonValue::obj(vec![
        ("log", JsonValue::obj(vec![("loglevel", JsonValue::Str("error".into()))])),
        ("inbounds", JsonValue::Array(inbounds)),
        ("outbounds", JsonValue::Array(outbounds)),
        (
            "routing",
            JsonValue::obj(vec![
                ("domainStrategy", JsonValue::Str("AsIs".into())),
                ("rules", JsonValue::Array(rules)),
            ]),
        ),
    ])
    .to_pretty_string()
}

fn socks_credentials(secret: &str, password_param: Option<&str>) -> Option<(String, String)> {
    if let Some(pw) = password_param.filter(|p| !p.is_empty()) {
        return Some((secret.to_string(), pw.to_string()));
    }
    if let Some((user, pass)) = secret.split_once(':') {
        return Some((user.to_string(), pass.to_string()));
    }
    if !secret.is_empty() {
        return Some((secret.to_string(), String::new()));
    }
    None
}

fn sing_box_outbound(
    node: &ProxyNode,
    tag: &str,
    detour: Option<&str>,
    domain_resolver: &str,
) -> JsonValue {
    let mut pairs = vec![
        ("tag", JsonValue::Str(tag.into())),
        ("server", JsonValue::Str(node.server.clone())),
        ("server_port", JsonValue::Number(node.port as i64)),
        ("domain_resolver", JsonValue::Str(domain_resolver.into())),
        ("tcp_keep_alive", JsonValue::Str("30s".into())),
        ("tcp_keep_alive_interval", JsonValue::Str("15s".into())),
    ];
    if let Some(hop) = detour {
        pairs.push(("detour", JsonValue::Str(hop.into())));
    }
    match node.protocol {
        Protocol::Vless => {
            pairs.push(("type", JsonValue::Str("vless".into())));
            if let Some(flow) = node.param("flow").filter(|v| !v.is_empty()) {
                pairs.push(("flow", JsonValue::Str(flow.into())));
            }
            pairs.push(("uuid", JsonValue::Str(node.secret.clone())));
        }
        Protocol::Vmess => {
            pairs.push(("type", JsonValue::Str("vmess".into())));
            pairs.push(("uuid", JsonValue::Str(node.secret.clone())));
        }
        Protocol::Trojan => {
            pairs.push(("type", JsonValue::Str("trojan".into())));
            pairs.push(("password", JsonValue::Str(node.secret.clone())));
        }
        Protocol::Shadowsocks => {
            pairs.push(("type", JsonValue::Str("shadowsocks".into())));
            pairs.push((
                "method",
                JsonValue::Str(normalize_ss_method(node.param("method").unwrap_or("aes-256-gcm")).into()),
            ));
            pairs.push(("password", JsonValue::Str(node.secret.clone())));
        }
        Protocol::Socks5 => {
            pairs.push(("type", JsonValue::Str("socks".into())));
            pairs.push(("version", JsonValue::Str("5".into())));
            if let Some((user, pass)) = socks_credentials(&node.secret, node.param("password")) {
                if !user.is_empty() {
                    pairs.push(("username", JsonValue::Str(user)));
                }
                if !pass.is_empty() {
                    pairs.push(("password", JsonValue::Str(pass)));
                }
            }
        }
    }
    if node.param("security") == Some("tls")
        || node.param("security") == Some("reality")
        || node.protocol == Protocol::Trojan
    {
        let sni = node.param("sni").or_else(|| node.param("host")).unwrap_or(&node.server);
        let mut tls_pairs = vec![
            ("enabled", JsonValue::Bool(true)),
            ("server_name", JsonValue::Str(sni.into())),
        ];
        if let Some(fp) = node.param("fp") {
            tls_pairs.push((
                "utls",
                JsonValue::obj(vec![
                    ("enabled", JsonValue::Bool(true)),
                    ("fingerprint", JsonValue::Str(fp.into())),
                ]),
            ));
        }
        if node.param("security") == Some("reality") {
            let mut reality_pairs = vec![("enabled", JsonValue::Bool(true))];
            if let Some(pbk) = node.param("pbk") {
                reality_pairs.push(("public_key", JsonValue::Str(pbk.into())));
            }
            if let Some(sid) = node.param("sid") {
                reality_pairs.push(("short_id", JsonValue::Str(sid.into())));
            }
            tls_pairs.push(("reality", JsonValue::obj(reality_pairs)));
        }
        pairs.push(("tls", JsonValue::obj(tls_pairs)));
    }
    if node.param("type") == Some("ws") {
        let mut ws_pairs = vec![("type", JsonValue::Str("ws".into()))];
        if let Some(path) = node.param("path") {
            ws_pairs.push(("path", JsonValue::Str(path.into())));
        }
        if let Some(host) = node.param("host").filter(|h| !h.is_empty()).or_else(|| node.param("sni")) {
            ws_pairs.push((
                "headers",
                JsonValue::obj(vec![("Host", JsonValue::Str(host.into()))]),
            ));
        }
        pairs.push(("transport", JsonValue::obj(ws_pairs)));
    } else if node.param("type") == Some("httpupgrade") {
        let mut hu_pairs = vec![
            ("type", JsonValue::Str("httpupgrade".into())),
            ("path", JsonValue::Str(node.param("path").unwrap_or("/").into())),
        ];
        if let Some(host) = node.param("host") {
            hu_pairs.push(("host", JsonValue::Str(host.into())));
        }
        pairs.push(("transport", JsonValue::obj(hu_pairs)));
    } else if node.param("type") == Some("grpc") {
        let mut grpc_pairs = vec![("type", JsonValue::Str("grpc".into()))];
        if let Some(sn) = node.param("serviceName") {
            grpc_pairs.push(("service_name", JsonValue::Str(sn.into())));
        }
        pairs.push(("transport", JsonValue::obj(grpc_pairs)));
    }
    JsonValue::obj(pairs)
}

fn xray_outbound(node: &ProxyNode, tag: &str, dialer_proxy: Option<&str>) -> JsonValue {
    let flow = node.param("flow");
    let (protocol, settings) = match node.protocol {
        Protocol::Vless => {
            let mut user_pairs = vec![
                ("id", JsonValue::Str(node.secret.clone())),
                ("encryption", JsonValue::Str(node.param("encryption").unwrap_or("none").into())),
            ];
            if let Some(f) = flow {
                user_pairs.push(("flow", JsonValue::Str(f.into())));
            }
            (
                "vless",
                JsonValue::obj(vec![(
                    "vnext",
                    JsonValue::Array(vec![JsonValue::obj(vec![
                        ("address", JsonValue::Str(node.server.clone())),
                        ("port", JsonValue::Number(node.port as i64)),
                        ("users", JsonValue::Array(vec![JsonValue::obj(user_pairs)])),
                    ])]),
                )]),
            )
        }
        Protocol::Vmess => {
            let mut user_pairs = vec![
                ("id", JsonValue::Str(node.secret.clone())),
                (
                    "security",
                    JsonValue::Str(node.param("encryption").unwrap_or("auto").into()),
                ),
            ];
            if let Some(aid) = node.param("aid").and_then(|s| s.parse::<i64>().ok()).filter(|&n| n > 0) {
                user_pairs.push(("alterId", JsonValue::Number(aid)));
            }
            (
                "vmess",
                JsonValue::obj(vec![(
                    "vnext",
                    JsonValue::Array(vec![JsonValue::obj(vec![
                        ("address", JsonValue::Str(node.server.clone())),
                        ("port", JsonValue::Number(node.port as i64)),
                        ("users", JsonValue::Array(vec![JsonValue::obj(user_pairs)])),
                    ])]),
                )]),
            )
        }
        Protocol::Trojan => (
            "trojan",
            JsonValue::obj(vec![(
                "servers",
                JsonValue::Array(vec![JsonValue::obj(vec![
                    ("address", JsonValue::Str(node.server.clone())),
                    ("port", JsonValue::Number(node.port as i64)),
                    ("password", JsonValue::Str(node.secret.clone())),
                ])]),
            )]),
        ),
        Protocol::Shadowsocks => (
            "shadowsocks",
            JsonValue::obj(vec![(
                "servers",
                JsonValue::Array(vec![JsonValue::obj(vec![
                    ("address", JsonValue::Str(node.server.clone())),
                    ("port", JsonValue::Number(node.port as i64)),
                    (
                        "method",
                        JsonValue::Str(normalize_ss_method(node.param("method").unwrap_or("aes-256-gcm")).into()),
                    ),
                    ("password", JsonValue::Str(node.secret.clone())),
                ])]),
            )]),
        ),
        Protocol::Socks5 => {
            let mut srv_pairs = vec![
                ("address", JsonValue::Str(node.server.clone())),
                ("port", JsonValue::Number(node.port as i64)),
            ];
            if let Some((user, pass)) = socks_credentials(&node.secret, node.param("password")) {
                if !user.is_empty() || !pass.is_empty() {
                    srv_pairs.push((
                        "users",
                        JsonValue::Array(vec![JsonValue::obj(vec![
                            ("user", JsonValue::Str(user)),
                            ("pass", JsonValue::Str(pass)),
                        ])]),
                    ));
                }
            }
            (
                "socks",
                JsonValue::obj(vec![(
                    "servers",
                    JsonValue::Array(vec![JsonValue::obj(srv_pairs)]),
                )]),
            )
        }
    };

    let mut pairs = vec![
        ("tag", JsonValue::Str(tag.into())),
        ("protocol", JsonValue::Str(protocol.into())),
        ("settings", settings),
    ];
    let mut stream_pairs = Vec::new();
    let net = node.param("type").unwrap_or("tcp");
    stream_pairs.push(("network", JsonValue::Str(net.into())));

    let sec = node.param("security").unwrap_or(if node.protocol == Protocol::Trojan { "tls" } else { "none" });
    if sec != "none" {
        stream_pairs.push(("security", JsonValue::Str(sec.into())));
        let sni = node.param("sni").or_else(|| node.param("host")).unwrap_or(&node.server);
        if sec == "reality" {
            let mut r_pairs = vec![
                ("serverName", JsonValue::Str(sni.into())),
                ("fingerprint", JsonValue::Str(node.param("fp").unwrap_or("chrome").into())),
            ];
            if let Some(pbk) = node.param("pbk") {
                r_pairs.push(("publicKey", JsonValue::Str(pbk.into())));
            }
            if let Some(sid) = node.param("sid") {
                r_pairs.push(("shortId", JsonValue::Str(sid.into())));
            }
            if let Some(spx) = node.param("spx") {
                r_pairs.push(("spiderX", JsonValue::Str(spx.into())));
            }
            stream_pairs.push(("realitySettings", JsonValue::obj(r_pairs)));
        } else {
            let mut t_pairs = vec![("serverName", JsonValue::Str(sni.into()))];
            if let Some(fp) = node.param("fp") {
                t_pairs.push(("fingerprint", JsonValue::Str(fp.into())));
            }
            stream_pairs.push(("tlsSettings", JsonValue::obj(t_pairs)));
        }
    }
    if net == "ws" {
        let mut ws_pairs = vec![("path", JsonValue::Str(node.param("path").unwrap_or("/").into()))];
        if let Some(host) = node.param("host").filter(|h| !h.is_empty()).or_else(|| node.param("sni")) {
            ws_pairs.push(("headers", JsonValue::obj(vec![("Host", JsonValue::Str(host.into()))])));
        }
        stream_pairs.push(("wsSettings", JsonValue::obj(ws_pairs)));
    } else if net == "xhttp" || net == "splithttp" {
        let mut xhttp_pairs = vec![("path", JsonValue::Str(node.param("path").unwrap_or("/").into()))];
        if let Some(host) = node.param("host") {
            xhttp_pairs.push(("host", JsonValue::Str(host.into())));
        }
        if let Some(mode) = node.param("mode") {
            xhttp_pairs.push(("mode", JsonValue::Str(mode.into())));
        }
        stream_pairs.push(("xhttpSettings", JsonValue::obj(xhttp_pairs)));
    } else if net == "httpupgrade" {
        let mut hu_pairs = vec![("path", JsonValue::Str(node.param("path").unwrap_or("/").into()))];
        if let Some(host) = node.param("host") {
            hu_pairs.push(("host", JsonValue::Str(host.into())));
        }
        stream_pairs.push(("httpupgradeSettings", JsonValue::obj(hu_pairs)));
    } else if net == "tcp" && node.param("headerType") == Some("http") {
        let mut req_headers = Vec::new();
        if let Some(host) = node.param("host") {
            req_headers.push((
                "Host",
                JsonValue::Array(vec![JsonValue::Str(host.into())]),
            ));
        }
        let mut req_obj = vec![
            ("path", JsonValue::Array(vec![JsonValue::Str(node.param("path").unwrap_or("/").into())])),
        ];
        if !req_headers.is_empty() {
            req_obj.push(("headers", JsonValue::obj(req_headers)));
        }
        stream_pairs.push((
            "tcpSettings",
            JsonValue::obj(vec![(
                "header",
                JsonValue::obj(vec![
                    ("type", JsonValue::Str("http".into())),
                    ("request", JsonValue::obj(req_obj)),
                ]),
            )]),
        ));
    } else if net == "grpc" {
        stream_pairs.push((
            "grpcSettings",
            JsonValue::obj(vec![("serviceName", JsonValue::Str(node.param("serviceName").unwrap_or("").into()))]),
        ));
    }
    if let Some(hop) = dialer_proxy {
        stream_pairs.push(("sockopt", JsonValue::obj(vec![("dialerProxy", JsonValue::Str(hop.into()))])));
    }
    if !stream_pairs.is_empty() {
        pairs.push(("streamSettings", JsonValue::obj(stream_pairs)));
    }
    JsonValue::obj(pairs)
}

fn normalize_ss_method(raw: &str) -> &str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chacha20-poly1305" | "aead_chacha20_poly1305" => "chacha20-ietf-poly1305",
        "aead_aes_256_gcm" => "aes-256-gcm",
        "aead_aes_128_gcm" => "aes-128-gcm",
        _ => raw.trim(),
    }
}

fn sanitize_tag(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}
