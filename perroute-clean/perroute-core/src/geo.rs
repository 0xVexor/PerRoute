#[derive(Debug, Clone, PartialEq)]
pub struct GeoProfile {
    pub country: String,
    pub timezone: String,
    pub locale: String,
    pub accept_language: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl Default for GeoProfile {
    fn default() -> Self {
        Self {
            country: "US".to_string(),
            timezone: "America/New_York".to_string(),
            locale: "en-US".to_string(),
            accept_language: "en-US,en;q=0.9".to_string(),
            latitude: 40.7128,
            longitude: -74.0060,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudflareTrace {
    pub ip: String,
    pub country: String,
    pub colo: String,
}

pub fn parse_cloudflare_trace(body: &str) -> Option<CloudflareTrace> {
    let mut ip = String::new();
    let mut country = String::new();
    let mut colo = String::new();
    for line in body.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "ip" => ip = v.trim().to_string(),
                "loc" => country = v.trim().to_ascii_uppercase(),
                "colo" => colo = v.trim().to_ascii_uppercase(),
                _ => {}
            }
        }
    }
    if ip.is_empty() {
        None
    } else {
        Some(CloudflareTrace { ip, country, colo })
    }
}

/// Resolves exit country + airport colo into a coherent timezone, locale, HTTP Accept-Language,
/// and city coordinates so network, OS, and browser fingerprints match each other.
pub fn resolve_geo(country: Option<&str>, colo: Option<&str>) -> GeoProfile {
    let cc = country.unwrap_or("").trim().to_ascii_uppercase();
    let iata = colo.unwrap_or("").trim().to_ascii_uppercase();

    if cc == "US" {
        return match iata.as_str() {
            "SJC" | "LAX" | "SEA" | "SFO" | "PDX" | "SAN" | "LAS" => GeoProfile {
                country: "US".into(),
                timezone: "America/Los_Angeles".into(),
                locale: "en-US".into(),
                accept_language: "en-US,en;q=0.9".into(),
                latitude: 37.3382,
                longitude: -121.8863,
            },
            "ORD" | "DFW" | "IAH" | "MCI" | "MSP" | "STL" => GeoProfile {
                country: "US".into(),
                timezone: "America/Chicago".into(),
                locale: "en-US".into(),
                accept_language: "en-US,en;q=0.9".into(),
                latitude: 41.8781,
                longitude: -87.6298,
            },
            "DEN" | "PHX" | "SLC" => GeoProfile {
                country: "US".into(),
                timezone: "America/Denver".into(),
                locale: "en-US".into(),
                accept_language: "en-US,en;q=0.9".into(),
                latitude: 39.7392,
                longitude: -104.9903,
            },
            _ => GeoProfile::default(),
        };
    }

    let lookup_cc = if cc == "UK" { "GB" } else { cc.as_str() };
    if lookup_cc == "CA" && iata == "YVR" {
        return GeoProfile {
            country: "CA".into(),
            timezone: "America/Vancouver".into(),
            locale: "en-CA".into(),
            accept_language: "en-CA,en;q=0.9".into(),
            latitude: 49.2827,
            longitude: -123.1207,
        };
    }
    lookup_global_geo(lookup_cc).unwrap_or_default()
}

const GLOBAL_COUNTRY_GEO: &[(&str, &str, &str, f64, f64)] = &[
    ("US", "America/New_York", "en-US", 40.71, -74.01),
    ("DE", "Europe/Berlin", "de-DE", 52.50, 13.37),
    ("NL", "Europe/Amsterdam", "nl-NL", 52.37, 4.90),
    ("GB", "Europe/London", "en-GB", 51.51, -0.13),
    ("FR", "Europe/Paris", "fr-FR", 48.87, 2.33),
    ("FI", "Europe/Helsinki", "fi-FI", 60.17, 24.97),
    ("SE", "Europe/Stockholm", "sv-SE", 59.33, 18.05),
    ("CH", "Europe/Zurich", "de-CH", 47.38, 8.53),
    ("CA", "America/Toronto", "en-CA", 43.65, -79.38),
    ("JP", "Asia/Tokyo", "ja-JP", 35.65, 139.74),
    ("SG", "Asia/Singapore", "en-SG", 1.28, 103.85),
    ("TR", "Europe/Istanbul", "tr-TR", 41.02, 28.97),
    ("AE", "Asia/Dubai", "ar-AE", 25.30, 55.30),
    ("AF", "Asia/Kabul", "fa-AF", 34.52, 69.20),
    ("AX", "Europe/Mariehamn", "sv-AX", 60.10, 19.95),
    ("AL", "Europe/Tirane", "sq-AL", 41.33, 19.83),
    ("DZ", "Africa/Algiers", "ar-DZ", 36.78, 3.05),
    ("AD", "Europe/Andorra", "ca-AD", 42.50, 1.52),
    ("AO", "Africa/Luanda", "pt-AO", -8.80, 13.23),
    ("AI", "America/Anguilla", "en-AI", 18.20, -63.07),
    ("AQ", "Antarctica/McMurdo", "en-AQ", -77.83, 166.60),
    ("AG", "America/Antigua", "en-AG", 17.05, -61.80),
    ("AR", "America/Argentina/Buenos_Aires", "es-AR", -34.60, -58.45),
    ("AM", "Asia/Yerevan", "hy-AM", 40.18, 44.50),
    ("AW", "America/Aruba", "nl-AW", 12.50, -69.97),
    ("AU", "Australia/Sydney", "en-AU", -33.87, 151.22),
    ("AT", "Europe/Vienna", "de-AT", 48.22, 16.33),
    ("AZ", "Asia/Baku", "az-AZ", 40.38, 49.85),
    ("BS", "America/Nassau", "en-BS", 25.08, -77.35),
    ("BH", "Asia/Bahrain", "ar-BH", 26.38, 50.58),
    ("BD", "Asia/Dhaka", "bn-BD", 23.72, 90.42),
    ("BB", "America/Barbados", "en-BB", 13.10, -59.62),
    ("BY", "Europe/Minsk", "ru-BY", 53.90, 27.57),
    ("BE", "Europe/Brussels", "nl-BE", 50.83, 4.33),
    ("BZ", "America/Belize", "en-BZ", 17.50, -88.20),
    ("BJ", "Africa/Porto-Novo", "fr-BJ", 6.48, 2.62),
    ("BM", "Atlantic/Bermuda", "en-BM", 32.28, -64.77),
    ("BT", "Asia/Thimphu", "dz-BT", 27.47, 89.65),
    ("BO", "America/La_Paz", "es-BO", -16.50, -68.15),
    ("BA", "Europe/Sarajevo", "bs-BA", 43.87, 18.42),
    ("BW", "Africa/Gaborone", "en-BW", -24.65, 25.92),
    ("BR", "America/Sao_Paulo", "pt-BR", -23.53, -46.62),
    ("IO", "Indian/Chagos", "en-IO", -7.33, 72.42),
    ("BN", "Asia/Brunei", "ms-BN", 4.93, 114.92),
    ("BG", "Europe/Sofia", "bg-BG", 42.68, 23.32),
    ("BF", "Africa/Ouagadougou", "fr-BF", 12.37, -1.52),
    ("BI", "Africa/Bujumbura", "rn-BI", -3.38, 29.37),
    ("KH", "Asia/Phnom_Penh", "km-KH", 11.55, 104.92),
    ("CM", "Africa/Douala", "fr-CM", 4.05, 9.70),
    ("CV", "Atlantic/Cape_Verde", "pt-CV", 14.92, -23.52),
    ("BQ", "America/Kralendijk", "pap-BQ", 12.15, -68.28),
    ("KY", "America/Cayman", "en-KY", 19.30, -81.38),
    ("CF", "Africa/Bangui", "sg-CF", 4.37, 18.58),
    ("TD", "Africa/Ndjamena", "ar-TD", 12.12, 15.05),
    ("CL", "America/Santiago", "es-CL", -33.45, -70.67),
    ("CN", "Asia/Shanghai", "zh-CN", 31.23, 121.47),
    ("CX", "Indian/Christmas", "en-CX", -10.42, 105.72),
    ("CC", "Indian/Cocos", "ms-CC", -12.17, 96.92),
    ("CO", "America/Bogota", "es-CO", 4.60, -74.08),
    ("KM", "Indian/Comoro", "ar-KM", -11.68, 43.27),
    ("CD", "Africa/Kinshasa", "fr-CD", -4.30, 15.30),
    ("CG", "Africa/Brazzaville", "fr-CG", -4.27, 15.28),
    ("CK", "Pacific/Rarotonga", "en-CK", -21.23, -159.77),
    ("CR", "America/Costa_Rica", "es-CR", 9.93, -84.08),
    ("CI", "Africa/Abidjan", "fr-CI", 5.32, -4.03),
    ("HR", "Europe/Zagreb", "hr-HR", 45.80, 15.97),
    ("CU", "America/Havana", "es-CU", 23.13, -82.37),
    ("CW", "America/Curacao", "pap-CW", 12.18, -69.00),
    ("CY", "Asia/Nicosia", "el-CY", 35.17, 33.37),
    ("CZ", "Europe/Prague", "cs-CZ", 50.08, 14.43),
    ("DK", "Europe/Copenhagen", "da-DK", 55.67, 12.58),
    ("DJ", "Africa/Djibouti", "fr-DJ", 11.60, 43.15),
    ("DM", "America/Dominica", "en-DM", 15.30, -61.40),
    ("DO", "America/Santo_Domingo", "es-DO", 18.47, -69.90),
    ("TL", "Asia/Dili", "pt-TL", -8.55, 125.58),
    ("EC", "America/Guayaquil", "es-EC", -2.17, -79.83),
    ("EG", "Africa/Cairo", "ar-EG", 30.05, 31.25),
    ("SV", "America/El_Salvador", "es-SV", 13.70, -89.20),
    ("GQ", "Africa/Malabo", "es-GQ", 3.75, 8.78),
    ("ER", "Africa/Asmara", "ti-ER", 15.33, 38.88),
    ("EE", "Europe/Tallinn", "et-EE", 59.42, 24.75),
    ("SZ", "Africa/Mbabane", "en-SZ", -26.30, 31.10),
    ("ET", "Africa/Addis_Ababa", "am-ET", 9.03, 38.70),
    ("FK", "Atlantic/Stanley", "en-FK", -51.70, -57.85),
    ("FO", "Atlantic/Faroe", "fo-FO", 62.02, -6.77),
    ("FJ", "Pacific/Fiji", "en-FJ", -18.13, 178.42),
    ("GF", "America/Cayenne", "fr-GF", 4.93, -52.33),
    ("PF", "Pacific/Tahiti", "fr-PF", -17.53, -149.57),
    ("TF", "Indian/Kerguelen", "fr-TF", -49.35, 70.22),
    ("GA", "Africa/Libreville", "fr-GA", 0.38, 9.45),
    ("GM", "Africa/Banjul", "en-GM", 13.47, -16.65),
    ("GE", "Asia/Tbilisi", "ka-GE", 41.72, 44.82),
    ("GH", "Africa/Accra", "ak-GH", 5.55, -0.22),
    ("GI", "Europe/Gibraltar", "en-GI", 36.13, -5.35),
    ("GR", "Europe/Athens", "el-GR", 37.97, 23.72),
    ("GL", "America/Nuuk", "kl-GL", 64.18, -51.73),
    ("GD", "America/Grenada", "en-GD", 12.05, -61.75),
    ("GP", "America/Guadeloupe", "fr-GP", 16.23, -61.53),
    ("GU", "Pacific/Guam", "en-GU", 13.47, 144.75),
    ("GT", "America/Guatemala", "es-GT", 14.63, -90.52),
    ("GG", "Europe/Guernsey", "en-GG", 49.45, -2.54),
    ("GN", "Africa/Conakry", "fr-GN", 9.52, -13.72),
    ("GW", "Africa/Bissau", "pt-GW", 11.85, -15.58),
    ("GY", "America/Guyana", "en-GY", 6.80, -58.17),
    ("HT", "America/Port-au-Prince", "ht-HT", 18.53, -72.33),
    ("HN", "America/Tegucigalpa", "es-HN", 14.10, -87.22),
    ("HK", "Asia/Hong_Kong", "zh-HK", 22.28, 114.15),
    ("HU", "Europe/Budapest", "hu-HU", 47.50, 19.08),
    ("IS", "Atlantic/Reykjavik", "is-IS", 64.15, -21.85),
    ("IN", "Asia/Kolkata", "en-IN", 22.53, 88.37),
    ("ID", "Asia/Jakarta", "id-ID", -6.17, 106.80),
    ("IR", "Asia/Tehran", "fa-IR", 35.67, 51.43),
    ("IQ", "Asia/Baghdad", "ar-IQ", 33.35, 44.42),
    ("IE", "Europe/Dublin", "en-IE", 53.33, -6.25),
    ("IM", "Europe/Isle_of_Man", "en-IM", 54.15, -4.47),
    ("IL", "Asia/Jerusalem", "he-IL", 31.78, 35.22),
    ("IT", "Europe/Rome", "it-IT", 41.90, 12.48),
    ("JM", "America/Jamaica", "en-JM", 17.97, -76.79),
    ("JE", "Europe/Jersey", "en-JE", 49.18, -2.11),
    ("JO", "Asia/Amman", "ar-JO", 31.95, 35.93),
    ("KZ", "Asia/Almaty", "ru-KZ", 43.25, 76.95),
    ("KE", "Africa/Nairobi", "sw-KE", -1.28, 36.82),
    ("KI", "Pacific/Tarawa", "en-KI", 1.42, 173.00),
    ("KP", "Asia/Pyongyang", "ko-KP", 39.02, 125.75),
    ("KR", "Asia/Seoul", "ko-KR", 37.55, 126.97),
    ("KW", "Asia/Kuwait", "ar-KW", 29.33, 47.98),
    ("KG", "Asia/Bishkek", "ky-KG", 42.90, 74.60),
    ("LA", "Asia/Vientiane", "lo-LA", 17.97, 102.60),
    ("LV", "Europe/Riga", "lv-LV", 56.95, 24.10),
    ("LB", "Asia/Beirut", "ar-LB", 33.88, 35.50),
    ("LS", "Africa/Maseru", "st-LS", -29.47, 27.50),
    ("LR", "Africa/Monrovia", "en-LR", 6.30, -10.78),
    ("LY", "Africa/Tripoli", "ar-LY", 32.90, 13.18),
    ("LI", "Europe/Vaduz", "de-LI", 47.15, 9.52),
    ("LT", "Europe/Vilnius", "lt-LT", 54.68, 25.32),
    ("LU", "Europe/Luxembourg", "fr-LU", 49.60, 6.15),
    ("MO", "Asia/Macau", "zh-MO", 22.20, 113.54),
    ("MG", "Indian/Antananarivo", "mg-MG", -18.92, 47.52),
    ("MW", "Africa/Blantyre", "en-MW", -15.78, 35.00),
    ("MY", "Asia/Kuala_Lumpur", "ms-MY", 3.17, 101.70),
    ("MV", "Indian/Maldives", "dv-MV", 4.17, 73.50),
    ("ML", "Africa/Bamako", "bm-ML", 12.65, -8.00),
    ("MT", "Europe/Malta", "mt-MT", 35.90, 14.52),
    ("MH", "Pacific/Majuro", "en-MH", 7.15, 171.20),
    ("MQ", "America/Martinique", "fr-MQ", 14.60, -61.08),
    ("MR", "Africa/Nouakchott", "ar-MR", 18.10, -15.95),
    ("MU", "Indian/Mauritius", "fr-MU", -20.17, 57.50),
    ("YT", "Indian/Mayotte", "fr-YT", -12.78, 45.23),
    ("MX", "America/Mexico_City", "es-MX", 19.40, -99.15),
    ("FM", "Pacific/Chuuk", "en-FM", 7.42, 151.78),
    ("MD", "Europe/Chisinau", "ro-MD", 47.00, 28.83),
    ("MC", "Europe/Monaco", "fr-MC", 43.70, 7.38),
    ("MN", "Asia/Ulaanbaatar", "mn-MN", 47.92, 106.88),
    ("ME", "Europe/Podgorica", "sr-ME", 42.43, 19.27),
    ("MS", "America/Montserrat", "en-MS", 16.72, -62.22),
    ("MA", "Africa/Casablanca", "ar-MA", 33.65, -7.58),
    ("MZ", "Africa/Maputo", "pt-MZ", -25.97, 32.58),
    ("MM", "Asia/Yangon", "my-MM", 16.78, 96.17),
    ("NA", "Africa/Windhoek", "af-NA", -22.57, 17.10),
    ("NR", "Pacific/Nauru", "en-NR", -0.52, 166.92),
    ("NP", "Asia/Kathmandu", "ne-NP", 27.72, 85.32),
    ("NC", "Pacific/Noumea", "fr-NC", -22.27, 166.45),
    ("NZ", "Pacific/Auckland", "en-NZ", -36.87, 174.77),
    ("NI", "America/Managua", "es-NI", 12.15, -86.28),
    ("NE", "Africa/Niamey", "ha-NE", 13.52, 2.12),
    ("NG", "Africa/Lagos", "en-NG", 6.45, 3.40),
    ("NU", "Pacific/Niue", "en-NU", -19.02, -169.92),
    ("NF", "Pacific/Norfolk", "en-NF", -29.05, 167.97),
    ("MK", "Europe/Skopje", "mk-MK", 41.98, 21.43),
    ("MP", "Pacific/Saipan", "en-MP", 15.20, 145.75),
    ("NO", "Europe/Oslo", "nb-NO", 59.92, 10.75),
    ("OM", "Asia/Muscat", "ar-OM", 23.60, 58.58),
    ("PK", "Asia/Karachi", "ur-PK", 24.87, 67.05),
    ("PW", "Pacific/Palau", "pau-PW", 7.33, 134.48),
    ("PS", "Asia/Gaza", "ar-PS", 31.50, 34.47),
    ("PA", "America/Panama", "es-PA", 8.97, -79.53),
    ("PG", "Pacific/Port_Moresby", "tpi-PG", -9.50, 147.17),
    ("PY", "America/Asuncion", "gn-PY", -25.27, -57.67),
    ("PE", "America/Lima", "es-PE", -12.05, -77.05),
    ("PH", "Asia/Manila", "fil-PH", 14.59, 120.97),
    ("PN", "Pacific/Pitcairn", "en-PN", -25.07, -130.08),
    ("PL", "Europe/Warsaw", "pl-PL", 52.25, 21.00),
    ("PT", "Europe/Lisbon", "pt-PT", 38.72, -9.13),
    ("PR", "America/Puerto_Rico", "es-PR", 18.47, -66.11),
    ("QA", "Asia/Qatar", "ar-QA", 25.28, 51.53),
    ("RE", "Indian/Reunion", "fr-RE", -20.87, 55.47),
    ("RO", "Europe/Bucharest", "ro-RO", 44.43, 26.10),
    ("RU", "Europe/Moscow", "ru-RU", 55.76, 37.62),
    ("RW", "Africa/Kigali", "rw-RW", -1.95, 30.07),
    ("AS", "Pacific/Pago_Pago", "sm-AS", -14.27, -170.70),
    ("WS", "Pacific/Apia", "sm-WS", -13.83, -171.73),
    ("SM", "Europe/San_Marino", "it-SM", 43.92, 12.47),
    ("ST", "Africa/Sao_Tome", "pt-ST", 0.33, 6.73),
    ("SA", "Asia/Riyadh", "ar-SA", 24.63, 46.72),
    ("SN", "Africa/Dakar", "wo-SN", 14.67, -17.43),
    ("RS", "Europe/Belgrade", "sr-RS", 44.83, 20.50),
    ("SC", "Indian/Mahe", "fr-SC", -4.67, 55.47),
    ("SL", "Africa/Freetown", "en-SL", 8.50, -13.25),
    ("SK", "Europe/Bratislava", "sk-SK", 48.15, 17.12),
    ("SI", "Europe/Ljubljana", "sl-SI", 46.05, 14.52),
    ("SB", "Pacific/Guadalcanal", "en-SB", -9.53, 160.20),
    ("SO", "Africa/Mogadishu", "so-SO", 2.07, 45.37),
    ("ZA", "Africa/Johannesburg", "en-ZA", -26.25, 28.00),
    ("GS", "Atlantic/South_Georgia", "en-GS", -54.27, -36.53),
    ("SS", "Africa/Juba", "ar-SS", 4.85, 31.62),
    ("ES", "Europe/Madrid", "es-ES", 40.40, -3.68),
    ("LK", "Asia/Colombo", "si-LK", 6.93, 79.85),
    ("BL", "America/St_Barthelemy", "fr-BL", 17.88, -62.85),
    ("SH", "Atlantic/St_Helena", "en-SH", -15.92, -5.70),
    ("KN", "America/St_Kitts", "en-KN", 17.30, -62.72),
    ("LC", "America/St_Lucia", "en-LC", 14.02, -61.00),
    ("SX", "America/Lower_Princes", "en-SX", 18.05, -63.05),
    ("MF", "America/Marigot", "fr-MF", 18.07, -63.08),
    ("PM", "America/Miquelon", "fr-PM", 47.05, -56.33),
    ("VC", "America/St_Vincent", "en-VC", 13.15, -61.23),
    ("SD", "Africa/Khartoum", "ar-SD", 15.60, 32.53),
    ("SR", "America/Paramaribo", "nl-SR", 5.83, -55.17),
    ("SJ", "Arctic/Longyearbyen", "nb-SJ", 78.00, 16.00),
    ("SY", "Asia/Damascus", "ar-SY", 33.50, 36.30),
    ("TW", "Asia/Taipei", "zh-TW", 25.05, 121.50),
    ("TJ", "Asia/Dushanbe", "tg-TJ", 38.58, 68.80),
    ("TZ", "Africa/Dar_es_Salaam", "sw-TZ", -6.80, 39.28),
    ("TH", "Asia/Bangkok", "th-TH", 13.75, 100.52),
    ("TG", "Africa/Lome", "fr-TG", 6.13, 1.22),
    ("TK", "Pacific/Fakaofo", "tkl-TK", -9.37, -171.23),
    ("TO", "Pacific/Tongatapu", "to-TO", -21.13, -175.20),
    ("TT", "America/Port_of_Spain", "en-TT", 10.65, -61.52),
    ("TN", "Africa/Tunis", "ar-TN", 36.80, 10.18),
    ("TM", "Asia/Ashgabat", "tk-TM", 37.95, 58.38),
    ("TC", "America/Grand_Turk", "en-TC", 21.47, -71.13),
    ("TV", "Pacific/Funafuti", "tvl-TV", -8.52, 179.22),
    ("UG", "Africa/Kampala", "sw-UG", 0.32, 32.42),
    ("UA", "Europe/Kyiv", "uk-UA", 50.43, 30.52),
    ("UY", "America/Montevideo", "es-UY", -34.91, -56.21),
    ("UM", "Pacific/Midway", "en-UM", 28.22, -177.37),
    ("UZ", "Asia/Samarkand", "uz-UZ", 39.67, 66.80),
    ("VU", "Pacific/Efate", "bi-VU", -17.67, 168.42),
    ("VA", "Europe/Vatican", "it-VA", 41.90, 12.45),
    ("VE", "America/Caracas", "es-VE", 10.50, -66.93),
    ("VN", "Asia/Ho_Chi_Minh", "vi-VN", 10.75, 106.67),
    ("VG", "America/Tortola", "en-VG", 18.45, -64.62),
    ("VI", "America/St_Thomas", "en-VI", 18.35, -64.93),
    ("WF", "Pacific/Wallis", "fr-WF", -13.30, -176.17),
    ("EH", "Africa/El_Aaiun", "ar-EH", 27.15, -13.20),
    ("YE", "Asia/Aden", "ar-YE", 12.75, 45.20),
    ("ZM", "Africa/Lusaka", "en-ZM", -15.42, 28.28),
    ("ZW", "Africa/Harare", "sn-ZW", -17.83, 31.05),
];

fn lookup_global_geo(cc: &str) -> Option<GeoProfile> {
    let &(code, tz, loc, lat, lon) = GLOBAL_COUNTRY_GEO.iter().find(|&&(c, _, _, _, _)| c == cc)?;
    let lang = loc.split('-').next().unwrap_or("en");
    let accept_language = if lang.eq_ignore_ascii_case("en") {
        format!("{loc},en;q=0.9")
    } else {
        format!("{loc},{lang};q=0.9,en-US;q=0.8,en;q=0.7")
    };
    Some(GeoProfile {
        country: code.to_string(),
        timezone: tz.to_string(),
        locale: loc.to_string(),
        accept_language,
        latitude: lat,
        longitude: lon,
    })
}

pub fn safe_timezone(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'/' || b == b'_' || b == b'-' || b == b'+')
    {
        "UTC".to_string()
    } else {
        trimmed.to_string()
    }
}
