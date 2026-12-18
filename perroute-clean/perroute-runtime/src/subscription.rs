use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use perroute_core::model::ProxyNode;
use perroute_core::parser::parse_share_links;

use crate::engine::hide_console_window;

static HDR_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Default)]
pub struct SubscriptionHeaders {
    pub title: Option<String>,
    pub upload_bytes: Option<u64>,
    pub download_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_at: Option<u64>,
    pub update_interval_hours: Option<u32>,
    pub support_url: Option<String>,
    pub web_page_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FetchedSubscription {
    pub nodes: Vec<ProxyNode>,
    pub headers: SubscriptionHeaders,
    pub fetched_at: u64,
}

/// Fetches and parses a subscription or Outline `ssconf://` URL over HTTPS (with optional tunnel proxy routing).
pub fn fetch_subscription(url: &str, via_socks_port: Option<u16>) -> Result<Vec<ProxyNode>, String> {
    fetch_subscription_with_meta_timeout(url, via_socks_port, 15).map(|f| f.nodes)
}

pub fn fetch_subscription_with_timeout(
    url: &str,
    via_socks_port: Option<u16>,
    max_time_secs: u64,
) -> Result<Vec<ProxyNode>, String> {
    fetch_subscription_with_meta_timeout(url, via_socks_port, max_time_secs).map(|f| f.nodes)
}

pub fn fetch_subscription_with_meta(url: &str, via_socks_port: Option<u16>) -> Result<FetchedSubscription, String> {
    fetch_subscription_with_meta_timeout(url, via_socks_port, 15)
}

fn fetch_subscription_with_meta_timeout(
    url: &str,
    via_socks_port: Option<u16>,
    max_time_secs: u64,
) -> Result<FetchedSubscription, String> {
    let raw_trimmed = url.trim();
    let (without_frag, frag_name) = match raw_trimmed.split_once('#') {
        Some((head, frag)) => (head.trim(), frag.trim()),
        None => (raw_trimmed, ""),
    };
    let fetch_url = if let Some(rest) = without_frag.strip_prefix("ssconf://") {
        format!("https://{rest}")
    } else {
        without_frag.to_string()
    };

    if !fetch_url.starts_with("https://")
        && !fetch_url.starts_with("http://127.0.0.1")
        && !fetch_url.starts_with("http://localhost")
    {
        return Err("Subscription URL must use https:// or ssconf://".into());
    }

    let max_time_str = max_time_secs.clamp(2, 30).to_string();
    let seq = HDR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let hdr_path = std::env::temp_dir().join(format!("perroute-sub-hdr-{}-{seq}.txt", std::process::id()));
    let hdr_arg = hdr_path.to_string_lossy().into_owned();

    let run_curl = |force_ipv4: bool| -> Result<std::process::Output, String> {
        let mut cmd = Command::new("curl");
        cmd.args([
            "-fsSL",
            "--compressed",
            "-A",
            "v2rayN/7.0",
            "--connect-timeout",
            "3",
            "--max-time",
            &max_time_str,
            "--max-filesize",
            "4194304",
            "-D",
            &hdr_arg,
        ]);
        if force_ipv4 {
            cmd.arg("-4");
        }
        if let Some(port) = via_socks_port {
            cmd.args(["--proxy", &format!("socks5h://127.0.0.1:{port}")]);
        } else {
            cmd.args(["--noproxy", "*"]);
        }
        cmd.arg(&fetch_url);
        hide_console_window(&mut cmd);
        cmd.output()
            .map_err(|e| format!("Failed to invoke curl for subscription: {e}"))
    };

    let mut output = run_curl(false);
    if via_socks_port.is_none() && output.as_ref().is_ok_and(|o| !o.status.success()) {
        output = run_curl(true);
    }
    let hdr_raw = fs::read_to_string(&hdr_path).unwrap_or_default();
    let _ = fs::remove_file(&hdr_path);

    let output = output?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Subscription download failed: {}", err.trim()));
    }
    let body = String::from_utf8_lossy(&output.stdout);
    let mut nodes = parse_share_links(&body);
    let is_ssconf = without_frag.starts_with("ssconf://");
    for n in &mut nodes {
        if !frag_name.is_empty() && n.name == format!("{}:{}", n.server, n.port) {
            n.name = frag_name.to_string();
        }
        if is_ssconf {
            n.params.insert("ssconf_url".to_string(), raw_trimmed.to_string());
        }
        n.params.insert("sub_url".to_string(), raw_trimmed.to_string());
    }
    if nodes.is_empty() {
        let trimmed_body = body.trim();
        if trimmed_body.starts_with('<') {
            return Err("Subscription URL returned an HTML page instead of proxy links".into());
        }
        return Err("No valid proxy links were found in the subscription response".into());
    }
    let mut headers = parse_subscription_headers(&hdr_raw);
    if headers.title.is_none() && !frag_name.is_empty() {
        headers.title = Some(frag_name.to_string());
    }
    let fetched_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(FetchedSubscription {
        nodes,
        headers,
        fetched_at,
    })
}

fn parse_subscription_headers(raw: &str) -> SubscriptionHeaders {
    let mut out = SubscriptionHeaders::default();
    let last_block = raw
        .rsplit("\r\n\r\n")
        .chain(raw.rsplit("\n\n"))
        .find(|b| b.lines().any(|l| l.contains(':')))
        .unwrap_or(raw);

    for line in last_block.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "subscription-userinfo" => {
                for part in val.split(';') {
                    let Some((pk, pv)) = part.split_once('=') else {
                        continue;
                    };
                    let num = pv.trim().parse::<u64>().ok();
                    match pk.trim().to_ascii_lowercase().as_str() {
                        "upload" => out.upload_bytes = num,
                        "download" => out.download_bytes = num,
                        "total" => out.total_bytes = num,
                        "expire" => out.expire_at = num.filter(|&n| n > 0),
                        _ => {}
                    }
                }
            }
            "profile-title" => {
                let decoded = if let Some(b64) = val.strip_prefix("base64:") {
                    decode_b64_utf8(b64.trim()).unwrap_or_else(|| val.to_string())
                } else {
                    val.to_string()
                };
                if !decoded.trim().is_empty() {
                    out.title = Some(decoded.trim().to_string());
                }
            }
            "profile-update-interval" => {
                out.update_interval_hours = val.parse::<u32>().ok().filter(|&h| h > 0);
            }
            "support-url" => {
                if val.starts_with("https://") || val.starts_with("http://") {
                    out.support_url = Some(val.to_string());
                }
            }
            "profile-web-page-url" => {
                if val.starts_with("https://") || val.starts_with("http://") {
                    out.web_page_url = Some(val.to_string());
                }
            }
            _ => {}
        }
    }
    out
}

fn decode_b64_utf8(input: &str) -> Option<String> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut acc: u32 = 0;
    let mut bits: u8 = 0;
    for b in clean {
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    String::from_utf8(out).ok()
}
