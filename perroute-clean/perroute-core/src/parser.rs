use std::collections::BTreeMap;

use crate::json_mini::{parse_json, JsonValue};
use crate::model::{Protocol, ProxyNode};

pub fn parse_share_links(raw: &str) -> Vec<ProxyNode> {
    let text = raw.trim().trim_start_matches('\u{FEFF}');
    if text.is_empty() {
        return Vec::new();
    }

    if text.starts_with('{') || text.starts_with('[') {
        let json_nodes = parse_json_configs(text);
        if !json_nodes.is_empty() {
            return json_nodes;
        }
    }

    let decoded_block = if !text.contains("://") && !looks_like_clash_yaml(text) {
        decode_base64_utf8(text).unwrap_or_else(|| text.to_string())
    } else {
        text.to_string()
    };

    if looks_like_clash_yaml(&decoded_block) && !decoded_block.contains("://") {
        let clash_nodes = parse_clash_yaml_proxies(&decoded_block);
        if !clash_nodes.is_empty() {
            return clash_nodes;
        }
    }

    let mut nodes: Vec<ProxyNode> = decoded_block
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| parse_single_link(line).ok())
        .collect();

    if nodes.is_empty() && looks_like_clash_yaml(&decoded_block) {
        nodes = parse_clash_yaml_proxies(&decoded_block);
    }
    nodes
}

pub fn parse_single_link(uri: &str) -> Result<ProxyNode, String> {
    let raw_trimmed = uri.trim();
    let trimmed = if let Some(inner) = raw_trimmed.strip_prefix("outline://") {
        let lower = inner.to_ascii_lowercase();
        if lower.starts_with("ss://") || lower.starts_with("ssconf://") || lower.starts_with("https://") {
            inner
        } else {
            raw_trimmed
        }
    } else {
        raw_trimmed
    };
    if let Some(rest) = trimmed.strip_prefix("vless://") {
        return parse_url_style(Protocol::Vless, rest);
    }
    if let Some(rest) = trimmed.strip_prefix("trojan://") {
        return parse_url_style(Protocol::Trojan, rest);
    }
    if let Some(rest) = trimmed.strip_prefix("socks5://").or_else(|| trimmed.strip_prefix("socks://")) {
        return parse_url_style(Protocol::Socks5, rest);
    }
    if let Some(rest) = trimmed.strip_prefix("vmess://") {
        return parse_vmess(rest);
    }
    if let Some(rest) = trimmed.strip_prefix("ss://") {
        return parse_shadowsocks(rest);
    }
    Err("Unsupported share link scheme".to_string())
}

fn parse_url_style(protocol: Protocol, rest: &str) -> Result<ProxyNode, String> {
    let (without_frag, name) = match rest.split_once('#') {
        Some((head, frag)) => (head, percent_decode(frag)),
        None => (rest, String::new()),
    };
    let (authority_part, query_part) = match without_frag.split_once('?') {
        Some((a, q)) => (a, q),
        None => (without_frag, ""),
    };
    let (secret, host_port) = match authority_part.rsplit_once('@') {
        Some((u, hp)) => (percent_decode(u), hp),
        None if protocol == Protocol::Socks5 => (String::new(), authority_part),
        None => return Err("Missing user/secret in share link".to_string()),
    };
    let (server, port) = split_host_port(host_port)?;
    let params = parse_query(query_part);
    let label = if name.is_empty() {
        format!("{server}:{port}")
    } else {
        name
    };
    Ok(build_proxy_node(
        protocol,
        label,
        server,
        port,
        secret,
        params,
    ))
}

fn build_proxy_node(
    protocol: Protocol,
    name: String,
    server: String,
    port: u16,
    secret: String,
    params: BTreeMap<String, String>,
) -> ProxyNode {
    let mut hash: u32 = 0x811c9dc5;
    for s in [
        name.as_str(),
        secret.as_str(),
        params.get("path").map(String::as_str).unwrap_or(""),
        params.get("host").map(String::as_str).unwrap_or(""),
        params.get("sni").map(String::as_str).unwrap_or(""),
    ] {
        for &b in s.as_bytes() {
            hash ^= b as u32;
            hash = hash.wrapping_mul(0x01000193);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x01000193);
    }
    ProxyNode {
        id: format!("{:?}:{server}:{port}:{hash:08x}", protocol),
        name,
        protocol,
        server,
        port,
        secret,
        params,
    }
}

fn parse_vmess(rest: &str) -> Result<ProxyNode, String> {
    let payload = decode_base64_utf8(rest.trim())
        .ok_or_else(|| "Invalid base64 payload in vmess link".to_string())?;
    let json = parse_json(&payload)?;
    parse_vmess_json_obj(&json)
}

fn parse_vmess_json_obj(json: &JsonValue) -> Result<ProxyNode, String> {
    let server = json
        .get("add")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing server address in vmess".to_string())?
        .to_string();
    let port_i64 = json
        .get("port")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| "Missing port in vmess".to_string())?;
    let port = u16::try_from(port_i64).map_err(|_| "Invalid vmess port".to_string())?;
    let secret = json
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing id in vmess".to_string())?
        .to_string();
    let name = json
        .get("ps")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{server}:{port}"));

    let mut params = BTreeMap::new();
    for (k_src, k_dst) in [
        ("net", "type"),
        ("tls", "security"),
        ("sni", "sni"),
        ("host", "host"),
        ("path", "path"),
        ("scy", "encryption"),
        ("fp", "fp"),
        ("alpn", "alpn"),
    ] {
        if let Some(val) = json.get(k_src).and_then(|v| v.as_str()) {
            if !val.is_empty() {
                params.insert(k_dst.to_string(), val.to_string());
            }
        }
    }
    if let Some(aid) = json.get("aid").and_then(|v| v.as_i64()).filter(|&n| n > 0) {
        params.insert("aid".to_string(), aid.to_string());
    }
    if let Some(ht) = json
        .get("type")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
    {
        params.insert("headerType".to_string(), ht.to_string());
    }

    Ok(build_proxy_node(
        Protocol::Vmess,
        name,
        server,
        port,
        secret,
        params,
    ))
}

fn parse_shadowsocks(rest: &str) -> Result<ProxyNode, String> {
    let (without_frag, outer_name) = match rest.split_once('#') {
        Some((head, frag)) => (head, percent_decode(frag)),
        None => (rest, String::new()),
    };
    let (authority_part, query_part) = without_frag.split_once('?').unwrap_or((without_frag, ""));
    let mut params = parse_query(query_part);
    let mut inner_name = String::new();

    let (method, password, server, port) = if let Some((userinfo, host_port)) = authority_part.rsplit_once('@') {
        let userinfo_unescaped = percent_decode(userinfo);
        let decoded = decode_base64_utf8(userinfo)
            .or_else(|| decode_base64_utf8(&userinfo_unescaped))
            .filter(|s| s.contains(':'))
            .unwrap_or(userinfo_unescaped);
        let (m, p) = decoded
            .split_once(':')
            .ok_or_else(|| "Invalid Shadowsocks userinfo".to_string())?;
        let (s, port) = split_host_port(host_port)?;
        (m.trim().to_string(), p.to_string(), s, port)
    } else {
        let unescaped = percent_decode(authority_part);
        let decoded = decode_base64_utf8(authority_part)
            .or_else(|| decode_base64_utf8(&unescaped))
            .ok_or_else(|| "Invalid legacy Shadowsocks payload".to_string())?;
        let (dec_head, dec_frag) = match decoded.split_once('#') {
            Some((h, f)) => (h, percent_decode(f)),
            None => (decoded.as_str(), String::new()),
        };
        inner_name = dec_frag;
        let (dec_auth, dec_query) = dec_head.split_once('?').unwrap_or((dec_head, ""));
        if !dec_query.is_empty() && query_part.is_empty() {
            params = parse_query(dec_query);
        }
        let (userinfo, host_port) = dec_auth
            .rsplit_once('@')
            .ok_or_else(|| "Missing '@' in Shadowsocks payload".to_string())?;
        let (m, p) = userinfo
            .split_once(':')
            .ok_or_else(|| "Invalid Shadowsocks method:password".to_string())?;
        let (s, port) = split_host_port(host_port)?;
        (m.trim().to_string(), p.to_string(), s, port)
    };

    params.insert("method".to_string(), method);
    let label = if !outer_name.is_empty() {
        outer_name
    } else if !inner_name.is_empty() {
        inner_name
    } else {
        format!("{server}:{port}")
    };
    Ok(build_proxy_node(
        Protocol::Shadowsocks,
        label,
        server,
        port,
        password,
        params,
    ))
}

fn split_host_port(raw: &str) -> Result<(String, u16), String> {
    let clean = raw.trim().trim_end_matches('/');
    if clean.starts_with('[') {
        let close = clean.find(']').ok_or_else(|| "Unclosed IPv6 host".to_string())?;
        let host = &clean[1..close];
        let port_str = clean[close + 1..]
            .strip_prefix(':')
            .ok_or_else(|| "Missing port after IPv6 host".to_string())?;
        let port = port_str.parse::<u16>().map_err(|_| "Invalid port".to_string())?;
        return Ok((host.to_string(), port));
    }
    let (host, port_str) = clean
        .rsplit_once(':')
        .ok_or_else(|| "Missing host:port".to_string())?;
    if host.is_empty() {
        return Err("Empty host".to_string());
    }
    let port = port_str.parse::<u16>().map_err(|_| "Invalid port".to_string())?;
    Ok((host.to_string(), port))
}

fn parse_query(query: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode(k);
        if key == "prefix" && !v.is_empty() {
            let raw = percent_decode_raw_bytes(v);
            let mut hex = String::with_capacity(raw.len() * 2);
            for b in &raw {
                hex.push_str(&format!("{b:02x}"));
            }
            map.insert("prefix_hex".into(), hex);
        }
        map.insert(key, percent_decode(v));
    }
    map
}

fn percent_decode_raw_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn decode_base64_utf8(input: &str) -> Option<String> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| match b {
            b'-' => b'+',
            b'_' => b'/',
            _ => b,
        })
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(cleaned.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in cleaned {
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    String::from_utf8(out).ok()
}

fn parse_json_configs(text: &str) -> Vec<ProxyNode> {
    let Ok(root) = parse_json(text) else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    match &root {
        JsonValue::Object(_) => extract_nodes_from_config_obj(&root, &mut nodes),
        JsonValue::Array(arr) => {
            for cfg in arr {
                extract_nodes_from_config_obj(cfg, &mut nodes);
            }
        }
        _ => {}
    }
    nodes
}

fn extract_outline_or_sip008_ss(root: &JsonValue, cfg_remarks: Option<&str>) -> Option<ProxyNode> {
    let server = root
        .get("server")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let port_i64 = root.get("server_port").and_then(|v| v.as_i64())?;
    let port = u16::try_from(port_i64).ok()?;
    let password = root.get("password").and_then(|v| v.as_str())?;
    let method = root
        .get("method")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("aes-256-gcm");
    let mut params = BTreeMap::new();
    params.insert("method".into(), method.to_string());
    if let Some(prefix) = root.get("prefix").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        let raw_bytes: Vec<u8> = if prefix.contains('%') {
            percent_decode_raw_bytes(prefix)
        } else {
            prefix
                .chars()
                .map(|ch| if (ch as u32) <= 0xFF { ch as u8 } else { 0xA8 })
                .collect()
        };
        let mut hex = String::with_capacity(raw_bytes.len() * 2);
        for b in raw_bytes {
            hex.push_str(&format!("{b:02x}"));
        }
        params.insert("prefix".into(), prefix.to_string());
        params.insert("prefix_hex".into(), hex);
    }
    let name = cfg_remarks
        .map(str::to_string)
        .or_else(|| {
            root.get("remarks")
                .or_else(|| root.get("name"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| format!("{server}:{port}"));
    Some(build_proxy_node(
        Protocol::Shadowsocks,
        name,
        server.to_string(),
        port,
        password.to_string(),
        params,
    ))
}

fn extract_nodes_from_config_obj(root: &JsonValue, nodes: &mut Vec<ProxyNode>) {
    let cfg_remarks = root
        .get("remarks")
        .or_else(|| root.get("ps"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // 1. Standard Xray / Sing-box `{ "outbounds": [...] }`
    if let Some(JsonValue::Array(items)) = root.get("outbounds") {
        for item in items {
            if item.get("protocol").is_some() {
                if let Some(node) = parse_xray_outbound_json(item, cfg_remarks.as_deref()) {
                    nodes.push(node);
                }
                continue;
            }
            if let Some(node) = parse_sing_box_outbound_json(item, cfg_remarks.as_deref()) {
                nodes.push(node);
            }
        }
        return;
    }

    // 2. SIP008 / Shadowrocket `{ "servers": [...] }` or `{ "configs": [...] }`
    for list_key in ["servers", "configs"] {
        if let Some(JsonValue::Array(items)) = root.get(list_key) {
            for item in items {
                extract_nodes_from_config_obj(item, nodes);
            }
            return;
        }
    }

    // 3. Direct single Xray outbound `{ "protocol": "vless", "settings": ... }`
    if root.get("protocol").is_some() {
        if let Some(node) = parse_xray_outbound_json(root, cfg_remarks.as_deref()) {
            nodes.push(node);
            return;
        }
    }

    // 4. Direct single Sing-box outbound `{ "type": "vless"|"shadowsocks"|..., "server": ... }`
    if root.get("type").is_some() && root.get("server").is_some() {
        if let Some(node) = parse_sing_box_outbound_json(root, cfg_remarks.as_deref()) {
            nodes.push(node);
            return;
        }
    }

    // 5. Raw VMess JSON (`{ "add": "...", "port": 443, "id": "..." }`)
    if root.get("add").is_some() && root.get("id").is_some() {
        if let Ok(node) = parse_vmess_json_obj(root) {
            nodes.push(node);
            return;
        }
    }

    // 6. Outline ssconf / SIP008 JSON (`{ "server": "...", "server_port": 9115, "password": "...", "prefix": "..." }`)
    if let Some(node) = extract_outline_or_sip008_ss(root, cfg_remarks.as_deref()) {
        nodes.push(node);
    }
}

fn parse_sing_box_outbound_json(item: &JsonValue, cfg_remarks: Option<&str>) -> Option<ProxyNode> {
    let kind = item.get("type").and_then(|v| v.as_str())?;
    let protocol = match kind {
        "vless" => Protocol::Vless,
        "vmess" => Protocol::Vmess,
        "trojan" => Protocol::Trojan,
        "shadowsocks" => Protocol::Shadowsocks,
        "socks" | "socks5" => Protocol::Socks5,
        _ => return None,
    };
    let server = item.get("server").and_then(|v| v.as_str()).filter(|s| !s.is_empty())?;
    let port = item
        .get("server_port")
        .and_then(|v| v.as_i64())
        .and_then(|n| u16::try_from(n).ok())?;
    let name = cfg_remarks
        .or_else(|| item.get("tag").and_then(|v| v.as_str()).filter(|s| !s.is_empty()))
        .unwrap_or(server)
        .to_string();
    let secret = item
        .get("uuid")
        .or_else(|| item.get("password"))
        .or_else(|| item.get("username"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut params = BTreeMap::new();
    if let Some(m) = item.get("method").and_then(|v| v.as_str()) {
        params.insert("method".into(), m.into());
    }
    if let Some(tls) = item.get("tls") {
        if matches!(tls.get("enabled"), Some(JsonValue::Bool(true))) {
            if tls.get("reality").is_some_and(|r| matches!(r.get("enabled"), Some(JsonValue::Bool(true)))) {
                params.insert("security".into(), "reality".into());
                if let Some(pk) = tls.get("reality").and_then(|r| r.get("public_key")).and_then(|v| v.as_str()) {
                    params.insert("pbk".into(), pk.into());
                }
                if let Some(sid) = tls.get("reality").and_then(|r| r.get("short_id")).and_then(|v| v.as_str()) {
                    params.insert("sid".into(), sid.into());
                }
            } else {
                params.insert("security".into(), "tls".into());
            }
            if let Some(sni) = tls.get("server_name").and_then(|v| v.as_str()) {
                params.insert("sni".into(), sni.into());
            }
        }
    }
    if let Some(tr) = item.get("transport") {
        if let Some(ttype) = tr.get("type").and_then(|v| v.as_str()) {
            params.insert("type".into(), ttype.into());
        }
        if let Some(p) = tr.get("path").and_then(|v| v.as_str()) {
            params.insert("path".into(), p.into());
        }
        if let Some(h) = tr.get("headers").and_then(|h| h.get("Host")).and_then(|v| v.as_str()) {
            params.insert("host".into(), h.into());
        }
    }
    Some(build_proxy_node(
        protocol,
        name,
        server.to_string(),
        port,
        secret,
        params,
    ))
}

fn parse_xray_outbound_json(item: &JsonValue, cfg_remarks: Option<&str>) -> Option<ProxyNode> {
    let proto_str = item.get("protocol").and_then(|v| v.as_str())?;
    let protocol = match proto_str {
        "vless" => Protocol::Vless,
        "vmess" => Protocol::Vmess,
        "trojan" => Protocol::Trojan,
        "shadowsocks" => Protocol::Shadowsocks,
        "socks" => Protocol::Socks5,
        _ => return None,
    };

    let settings = item.get("settings")?;
    let mut params = BTreeMap::new();
    let (server, port, secret) = match protocol {
        Protocol::Vless | Protocol::Vmess => {
            let vnext = match settings.get("vnext") {
                Some(JsonValue::Array(arr)) => arr.first()?,
                _ => return None,
            };
            let addr = vnext.get("address").and_then(|v| v.as_str())?.to_string();
            let port = u16::try_from(vnext.get("port").and_then(|v| v.as_i64())?).ok()?;
            let user = match vnext.get("users") {
                Some(JsonValue::Array(arr)) => arr.first(),
                _ => None,
            };
            let id = user.and_then(|u| u.get("id")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            if let Some(enc) = user.and_then(|u| u.get("encryption")).and_then(|v| v.as_str()) {
                if !enc.is_empty() {
                    params.insert("encryption".into(), enc.into());
                }
            }
            if let Some(flow) = user.and_then(|u| u.get("flow")).and_then(|v| v.as_str()) {
                if !flow.is_empty() {
                    params.insert("flow".into(), flow.into());
                }
            }
            (addr, port, id)
        }
        Protocol::Trojan | Protocol::Shadowsocks | Protocol::Socks5 => {
            let srv = match settings.get("servers") {
                Some(JsonValue::Array(arr)) => arr.first()?,
                _ => return None,
            };
            let addr = srv.get("address").and_then(|v| v.as_str())?.to_string();
            let port = u16::try_from(srv.get("port").and_then(|v| v.as_i64())?).ok()?;
            if let Some(method) = srv.get("method").and_then(|v| v.as_str()) {
                params.insert("method".into(), method.into());
            }
            let secret = srv
                .get("password")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            (addr, port, secret)
        }
    };

    if let Some(stream) = item.get("streamSettings") {
        if let Some(net) = stream.get("network").and_then(|v| v.as_str()) {
            params.insert("type".into(), net.into());
        }
        if let Some(sec) = stream.get("security").and_then(|v| v.as_str()) {
            params.insert("security".into(), sec.into());
        }
        if let Some(tls) = stream.get("tlsSettings") {
            if let Some(sni) = tls.get("serverName").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                params.insert("sni".into(), sni.into());
            }
            if let Some(fp) = tls.get("fingerprint").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                params.insert("fp".into(), fp.into());
            }
        }
        if let Some(rel) = stream.get("realitySettings") {
            if let Some(sni) = rel.get("serverName").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                params.insert("sni".into(), sni.into());
            }
            if let Some(pk) = rel.get("publicKey").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                params.insert("pbk".into(), pk.into());
            }
            if let Some(sid) = rel.get("shortId").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                params.insert("sid".into(), sid.into());
            }
            if let Some(fp) = rel.get("fingerprint").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                params.insert("fp".into(), fp.into());
            }
        }
        if let Some(ws) = stream.get("wsSettings") {
            if let Some(p) = ws.get("path").and_then(|v| v.as_str()) {
                params.insert("path".into(), p.into());
            }
            if let Some(h) = ws.get("headers").and_then(|h| h.get("Host")).and_then(|v| v.as_str()) {
                params.insert("host".into(), h.into());
            }
        }
        if let Some(xh) = stream.get("xhttpSettings") {
            if let Some(p) = xh.get("path").and_then(|v| v.as_str()) {
                params.insert("path".into(), p.into());
            }
            if let Some(h) = xh.get("host").and_then(|v| v.as_str()) {
                params.insert("host".into(), h.into());
            }
            if let Some(m) = xh.get("mode").and_then(|v| v.as_str()) {
                params.insert("mode".into(), m.into());
            }
        }
        if let Some(gr) = stream.get("grpcSettings") {
            if let Some(sn) = gr.get("serviceName").and_then(|v| v.as_str()) {
                params.insert("serviceName".into(), sn.into());
            }
        }
    }

    let name = cfg_remarks
        .or_else(|| item.get("tag").and_then(|v| v.as_str()).filter(|s| !s.is_empty() && *s != "proxy"))
        .unwrap_or(&server)
        .to_string();

    Some(build_proxy_node(
        protocol,
        name,
        server,
        port,
        secret,
        params,
    ))
}

fn looks_like_clash_yaml(text: &str) -> bool {
    text.lines().any(|l| {
        let t = l.trim();
        t == "proxies:" || t.starts_with("proxies:") || (t.starts_with("- name:") || t.starts_with("- {name:"))
    })
}

fn parse_clash_yaml_proxies(text: &str) -> Vec<ProxyNode> {
    let mut nodes = Vec::new();
    let mut cur: Option<BTreeMap<String, String>> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line == "proxies:" {
            continue;
        }
        if let Some(inline) = line.strip_prefix("- {") {
            if let Some(prev) = cur.take() {
                if let Some(n) = clash_map_to_node(&prev) {
                    nodes.push(n);
                }
            }
            let inner = inline.trim_end_matches('}');
            let mut map = BTreeMap::new();
            for part in inner.split(',') {
                if let Some((k, v)) = part.split_once(':') {
                    map.insert(
                        k.trim().to_ascii_lowercase(),
                        v.trim().trim_matches('"').trim_matches('\'').to_string(),
                    );
                }
            }
            if let Some(n) = clash_map_to_node(&map) {
                nodes.push(n);
            }
            continue;
        }
        if let Some(first_kv) = line.strip_prefix("- ") {
            if let Some(prev) = cur.take() {
                if let Some(n) = clash_map_to_node(&prev) {
                    nodes.push(n);
                }
            }
            let mut map = BTreeMap::new();
            if let Some((k, v)) = first_kv.split_once(':') {
                map.insert(
                    k.trim().to_ascii_lowercase(),
                    v.trim().trim_matches('"').trim_matches('\'').to_string(),
                );
            }
            cur = Some(map);
        } else if let Some(map) = cur.as_mut() {
            if let Some((k, v)) = line.split_once(':') {
                map.insert(
                    k.trim().to_ascii_lowercase(),
                    v.trim().trim_matches('"').trim_matches('\'').to_string(),
                );
            }
        }
    }
    if let Some(last) = cur.take() {
        if let Some(n) = clash_map_to_node(&last) {
            nodes.push(n);
        }
    }
    nodes
}

fn clash_map_to_node(map: &BTreeMap<String, String>) -> Option<ProxyNode> {
    let kind = map.get("type")?.as_str();
    let protocol = match kind {
        "ss" | "shadowsocks" => Protocol::Shadowsocks,
        "vmess" => Protocol::Vmess,
        "vless" => Protocol::Vless,
        "trojan" => Protocol::Trojan,
        "socks5" => Protocol::Socks5,
        _ => return None,
    };
    let server = map.get("server")?.trim().to_string();
    let port = map.get("port")?.trim().parse::<u16>().ok()?;
    let name = map
        .get("name")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("{server}:{port}"));
    let secret = map
        .get("uuid")
        .or_else(|| map.get("password"))
        .or_else(|| map.get("username"))
        .cloned()
        .unwrap_or_default();
    let mut params = BTreeMap::new();
    if let Some(cipher) = map.get("cipher") {
        params.insert("method".into(), cipher.clone());
    }
    if map.get("tls").is_some_and(|v| v == "true") {
        params.insert("security".into(), "tls".into());
    }
    if let Some(sni) = map.get("servername").or_else(|| map.get("sni")) {
        params.insert("sni".into(), sni.clone());
    }
    if let Some(net) = map.get("network") {
        params.insert("type".into(), net.clone());
    }
    Some(build_proxy_node(
        protocol,
        name,
        server,
        port,
        secret,
        params,
    ))
}
