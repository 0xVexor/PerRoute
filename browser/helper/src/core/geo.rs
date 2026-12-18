//! Maps exit country / Cloudflare POP codes to a consistent IANA timezone, BCP-47 locale,
//! and HTTP `Accept-Language` header so browsers can match the exit location without extra lookups.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeoProfile {
    pub timezone: &'static str,
    pub language: &'static str,
    pub accept_language: &'static str,
}

const DEFAULT_PROFILE: GeoProfile = GeoProfile {
    timezone: "UTC",
    language: "en-US",
    accept_language: "en-US,en;q=0.9",
};

/// Resolves an accurate timezone and language profile from `(country, colo)` where `country` is
/// an ISO 3166-1 alpha-2 code (e.g. `DE`, `US`) and `colo` is an IATA airport code (e.g. `LAX`, `JFK`).
pub fn resolve(country: &str, colo: &str) -> GeoProfile {
    let cc = country.trim().to_ascii_uppercase();
    let pop = colo.trim().to_ascii_uppercase();
    let tz = colo_timezone(&pop).or_else(|| country_timezone(&cc)).unwrap_or("UTC");
    let (language, accept_language) = country_language(&cc);
    GeoProfile { timezone: tz, language, accept_language }
}

/// Validates a user-chosen timezone setting: either `"auto"` or a canonical IANA-like identifier.
pub fn valid_timezone_setting(raw: &str) -> bool {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("auto") || s.eq_ignore_ascii_case("UTC") {
        return true;
    }
    if s.is_empty() || s.len() > 64 || s.starts_with('/') || s.ends_with('/') || s.contains("..") {
        return false;
    }
    s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
}

fn country_language(cc: &str) -> (&'static str, &'static str) {
    match cc {
        "GB" | "UK" => ("en-GB", "en-GB,en-US;q=0.9,en;q=0.8"),
        "CA" => ("en-CA", "en-CA,en-US;q=0.9,en;q=0.8"),
        "AU" => ("en-AU", "en-AU,en-US;q=0.9,en;q=0.8"),
        "NZ" => ("en-NZ", "en-NZ,en-US;q=0.9,en;q=0.8"),
        "IE" => ("en-IE", "en-IE,en-GB;q=0.9,en;q=0.8"),
        _ => (DEFAULT_PROFILE.language, DEFAULT_PROFILE.accept_language),
    }
}

fn colo_timezone(colo: &str) -> Option<&'static str> {
    Some(match colo {
        // United States — East / Central / Mountain / Pacific / Alaska / Hawaii
        "IAD" | "EWR" | "JFK" | "LGA" | "BOS" | "PHL" | "PIT" | "ATL" | "MIA" | "FLL"
        | "TPA" | "MCO" | "CLT" | "RDU" | "DTW" | "CMH" | "CLE" | "BUF" | "JAX" | "RIC"
        | "ORF" | "BNA" => "America/New_York",
        "ORD" | "MDW" | "DFW" | "IAH" | "AUS" | "SAT" | "MSP" | "MCI" | "STL" | "OMA"
        | "MEM" | "MSY" | "OKC" | "TUL" | "IND" => "America/Chicago",
        "DEN" | "SLC" | "ABQ" => "America/Denver",
        "PHX" => "America/Phoenix",
        "LAX" | "SJC" | "SFO" | "OAK" | "SEA" | "PDX" | "SAN" | "LAS" | "SMF" => "America/Los_Angeles",
        "ANC" => "America/Anchorage",
        "HNL" => "Pacific/Honolulu",
        // Canada
        "YYZ" | "YUL" | "YOW" | "YHZ" => "America/Toronto",
        "YWG" => "America/Winnipeg",
        "YYC" | "YEG" | "YXE" => "America/Edmonton",
        "YVR" => "America/Vancouver",
        // Australia
        "SYD" | "CBR" => "Australia/Sydney",
        "MEL" | "HBA" => "Australia/Melbourne",
        "BNE" => "Australia/Brisbane",
        "ADL" => "Australia/Adelaide",
        "PER" => "Australia/Perth",
        // Brazil
        "GRU" | "GIG" | "CNF" | "CWB" | "POA" | "BSB" => "America/Sao_Paulo",
        "FOR" | "REC" | "SSA" => "America/Fortaleza",
        // Russia
        "DME" | "SVO" | "VKO" | "LED" => "Europe/Moscow",
        "KJA" | "OVB" => "Asia/Novosibirsk",
        "VVO" | "KHV" => "Asia/Vladivostok",
        _ => return None,
    })
}

fn country_timezone(cc: &str) -> Option<&'static str> {
    Some(match cc {
        "US" => "America/New_York",
        "CA" => "America/Toronto",
        "GB" | "UK" => "Europe/London",
        "IE" => "Europe/Dublin",
        "DE" => "Europe/Berlin",
        "NL" => "Europe/Amsterdam",
        "FR" => "Europe/Paris",
        "BE" => "Europe/Brussels",
        "LU" => "Europe/Luxembourg",
        "CH" => "Europe/Zurich",
        "AT" => "Europe/Vienna",
        "IT" => "Europe/Rome",
        "ES" => "Europe/Madrid",
        "PT" => "Europe/Lisbon",
        "PL" => "Europe/Warsaw",
        "CZ" => "Europe/Prague",
        "SK" => "Europe/Bratislava",
        "HU" => "Europe/Budapest",
        "RO" => "Europe/Bucharest",
        "BG" => "Europe/Sofia",
        "GR" => "Europe/Athens",
        "SE" => "Europe/Stockholm",
        "NO" => "Europe/Oslo",
        "DK" => "Europe/Copenhagen",
        "FI" => "Europe/Helsinki",
        "EE" => "Europe/Tallinn",
        "LV" => "Europe/Riga",
        "LT" => "Europe/Vilnius",
        "UA" => "Europe/Kyiv",
        "MD" => "Europe/Chisinau",
        "RS" => "Europe/Belgrade",
        "HR" => "Europe/Zagreb",
        "TR" => "Europe/Istanbul",
        "RU" => "Europe/Moscow",
        "IL" => "Asia/Jerusalem",
        "AE" => "Asia/Dubai",
        "SA" => "Asia/Riyadh",
        "QA" => "Asia/Qatar",
        "BH" => "Asia/Bahrain",
        "OM" => "Asia/Muscat",
        "AM" => "Asia/Yerevan",
        "GE" => "Asia/Tbilisi",
        "AZ" => "Asia/Baku",
        "KZ" => "Asia/Almaty",
        "IN" => "Asia/Kolkata",
        "SG" => "Asia/Singapore",
        "MY" => "Asia/Kuala_Lumpur",
        "TH" => "Asia/Bangkok",
        "VN" => "Asia/Ho_Chi_Minh",
        "ID" => "Asia/Jakarta",
        "PH" => "Asia/Manila",
        "HK" => "Asia/Hong_Kong",
        "TW" => "Asia/Taipei",
        "JP" => "Asia/Tokyo",
        "KR" => "Asia/Seoul",
        "AU" => "Australia/Sydney",
        "NZ" => "Pacific/Auckland",
        "BR" => "America/Sao_Paulo",
        "AR" => "America/Argentina/Buenos_Aires",
        "CL" => "America/Santiago",
        "CO" => "America/Bogota",
        "MX" => "America/Mexico_City",
        "ZA" => "Africa/Johannesburg",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_country_and_colo() {
        let de = resolve("DE", "FRA");
        assert_eq!(de.timezone, "Europe/Berlin");
        assert_eq!(de.language, "en-US");

        let us_west = resolve("US", "LAX");
        assert_eq!(us_west.timezone, "America/Los_Angeles");

        let uk = resolve("gb", "LHR");
        assert_eq!(uk.timezone, "Europe/London");
        assert_eq!(uk.language, "en-GB");

        let unknown = resolve("", "");
        assert_eq!(unknown, DEFAULT_PROFILE);
    }

    #[test]
    fn validates_timezone_settings() {
        assert!(valid_timezone_setting("auto"));
        assert!(valid_timezone_setting("UTC"));
        assert!(valid_timezone_setting("America/Los_Angeles"));
        assert!(!valid_timezone_setting(""));
        assert!(!valid_timezone_setting("Europe/Berlin;injected"));
        assert!(!valid_timezone_setting("../Etc/UTC"));
    }
}
