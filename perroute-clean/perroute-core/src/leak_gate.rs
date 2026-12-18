use crate::geo::GeoProfile;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeakProbeInput {
    pub direct_ip: Option<String>,
    pub tunnel_ip: Option<String>,
    pub tunnel_country: Option<String>,
    pub dns_resolver_country: Option<String>,
    pub ipv6_exposed: bool,
    pub webrtc_leaks_local_or_isp: bool,
    pub active_timezone: String,
    pub pre_opened_unshielded_apps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeakFinding {
    pub code: &'static str,
    pub severity: LeakSeverity,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeakSeverity {
    Blocker,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeakGateReport {
    pub protected: bool,
    pub findings: Vec<LeakFinding>,
}

/// Pre-flight anti-leak gate: refuses to report `protected = true` whenever any network, DNS,
/// IPv6, WebRTC, or timezone mismatch could reveal the user's real location.
pub fn evaluate_leak_gate(input: &LeakProbeInput, expected_geo: &GeoProfile) -> LeakGateReport {
    let mut findings = Vec::new();

    match (&input.direct_ip, &input.tunnel_ip) {
        (_, None) => findings.push(LeakFinding {
            code: "NO_TUNNEL_EXIT",
            severity: LeakSeverity::Blocker,
            message: "Tunnel did not return a reachable exit IP address.".into(),
        }),
        (Some(direct), Some(tunnel)) if !direct.is_empty() && direct == tunnel => {
            findings.push(LeakFinding {
                code: "IP_LEAK_SAME_AS_DIRECT",
                severity: LeakSeverity::Blocker,
                message: format!("Exit IP ({tunnel}) matches direct ISP IP ({direct})."),
            });
        }
        _ => {}
    }

    if input.ipv6_exposed {
        findings.push(LeakFinding {
            code: "IPV6_EXPOSED",
            severity: LeakSeverity::Blocker,
            message: "Public IPv6 is reachable outside the IPv4 tunnel and can expose ISP prefix.".into(),
        });
    }

    if let (Some(exit_cc), Some(dns_cc)) = (&input.tunnel_country, &input.dns_resolver_country) {
        let e = exit_cc.trim().to_ascii_uppercase();
        let d = dns_cc.trim().to_ascii_uppercase();
        if !e.is_empty() && !d.is_empty() && e != d {
            findings.push(LeakFinding {
                code: "DNS_COUNTRY_MISMATCH",
                severity: LeakSeverity::Blocker,
                message: format!("DNS resolver country ({d}) does not match exit country ({e})."),
            });
        }
    }

    if input.webrtc_leaks_local_or_isp {
        findings.push(LeakFinding {
            code: "WEBRTC_LEAK",
            severity: LeakSeverity::Blocker,
            message: "WebRTC ICE exposes non-proxied UDP or local host candidates.".into(),
        });
    }

    if input.active_timezone.trim() != expected_geo.timezone {
        findings.push(LeakFinding {
            code: "TIMEZONE_MISMATCH",
            severity: LeakSeverity::Blocker,
            message: format!(
                "Active TZ ({}) differs from exit timezone ({}).",
                input.active_timezone.trim(),
                expected_geo.timezone
            ),
        });
    }

    if !input.pre_opened_unshielded_apps.is_empty() {
        findings.push(LeakFinding {
            code: "PRE_OPENED_APPS_NEED_RELAUNCH",
            severity: LeakSeverity::Warning,
            message: format!(
                "Already-open apps cached startup TZ/DNS and should be relaunched: {}",
                input.pre_opened_unshielded_apps.join(", ")
            ),
        });
    }

    let has_blocker = findings
        .iter()
        .any(|f| f.severity == LeakSeverity::Blocker);

    LeakGateReport {
        protected: !has_blocker,
        findings,
    }
}
