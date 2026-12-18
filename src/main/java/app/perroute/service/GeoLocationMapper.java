package app.perroute.service;

import java.util.Locale;
import java.util.Map;
import java.util.regex.Pattern;

/** Maps exit ISO country and Cloudflare POP codes to a consistent IANA timezone and locale profile. */
public final class GeoLocationMapper {
    public record Profile(String timezone, String locale, String acceptLanguage) {}

    public static final Profile DEFAULT = new Profile("UTC", "en-US", "en-US,en;q=0.9");
    private static final Pattern SAFE_TZ = Pattern.compile("^[A-Za-z0-9_/+-]{1,64}$");

    private static final Map<String, String> COLO_TIMEZONES = Map.ofEntries(
            Map.entry("IAD", "America/New_York"), Map.entry("EWR", "America/New_York"), Map.entry("JFK", "America/New_York"),
            Map.entry("LGA", "America/New_York"), Map.entry("BOS", "America/New_York"), Map.entry("PHL", "America/New_York"),
            Map.entry("PIT", "America/New_York"), Map.entry("ATL", "America/New_York"), Map.entry("MIA", "America/New_York"),
            Map.entry("FLL", "America/New_York"), Map.entry("TPA", "America/New_York"), Map.entry("MCO", "America/New_York"),
            Map.entry("CLT", "America/New_York"), Map.entry("RDU", "America/New_York"), Map.entry("DTW", "America/New_York"),
            Map.entry("ORD", "America/Chicago"), Map.entry("MDW", "America/Chicago"), Map.entry("DFW", "America/Chicago"),
            Map.entry("IAH", "America/Chicago"), Map.entry("AUS", "America/Chicago"), Map.entry("MSP", "America/Chicago"),
            Map.entry("STL", "America/Chicago"), Map.entry("DEN", "America/Denver"), Map.entry("SLC", "America/Denver"),
            Map.entry("PHX", "America/Phoenix"),
            Map.entry("LAX", "America/Los_Angeles"), Map.entry("SJC", "America/Los_Angeles"), Map.entry("SFO", "America/Los_Angeles"),
            Map.entry("SEA", "America/Los_Angeles"), Map.entry("PDX", "America/Los_Angeles"), Map.entry("SAN", "America/Los_Angeles"),
            Map.entry("LAS", "America/Los_Angeles"), Map.entry("ANC", "America/Anchorage"), Map.entry("HNL", "Pacific/Honolulu"),
            Map.entry("YYZ", "America/Toronto"), Map.entry("YUL", "America/Toronto"), Map.entry("YOW", "America/Toronto"),
            Map.entry("YWG", "America/Winnipeg"), Map.entry("YYC", "America/Edmonton"), Map.entry("YEG", "America/Edmonton"),
            Map.entry("YVR", "America/Vancouver"),
            Map.entry("SYD", "Australia/Sydney"), Map.entry("MEL", "Australia/Melbourne"), Map.entry("BNE", "Australia/Brisbane"),
            Map.entry("ADL", "Australia/Adelaide"), Map.entry("PER", "Australia/Perth"),
            Map.entry("GRU", "America/Sao_Paulo"), Map.entry("GIG", "America/Sao_Paulo"), Map.entry("FOR", "America/Fortaleza"),
            Map.entry("DME", "Europe/Moscow"), Map.entry("SVO", "Europe/Moscow"), Map.entry("LED", "Europe/Moscow"),
            Map.entry("OVB", "Asia/Novosibirsk"), Map.entry("VVO", "Asia/Vladivostok")
    );

    private static final Map<String, String> COUNTRY_TIMEZONES = Map.ofEntries(
            Map.entry("US", "America/New_York"), Map.entry("CA", "America/Toronto"), Map.entry("GB", "Europe/London"),
            Map.entry("UK", "Europe/London"), Map.entry("IE", "Europe/Dublin"), Map.entry("DE", "Europe/Berlin"),
            Map.entry("NL", "Europe/Amsterdam"), Map.entry("FR", "Europe/Paris"), Map.entry("BE", "Europe/Brussels"),
            Map.entry("LU", "Europe/Luxembourg"), Map.entry("CH", "Europe/Zurich"), Map.entry("AT", "Europe/Vienna"),
            Map.entry("IT", "Europe/Rome"), Map.entry("ES", "Europe/Madrid"), Map.entry("PT", "Europe/Lisbon"),
            Map.entry("PL", "Europe/Warsaw"), Map.entry("CZ", "Europe/Prague"), Map.entry("SK", "Europe/Bratislava"),
            Map.entry("HU", "Europe/Budapest"), Map.entry("RO", "Europe/Bucharest"), Map.entry("BG", "Europe/Sofia"),
            Map.entry("GR", "Europe/Athens"), Map.entry("SE", "Europe/Stockholm"), Map.entry("NO", "Europe/Oslo"),
            Map.entry("DK", "Europe/Copenhagen"), Map.entry("FI", "Europe/Helsinki"), Map.entry("EE", "Europe/Tallinn"),
            Map.entry("LV", "Europe/Riga"), Map.entry("LT", "Europe/Vilnius"), Map.entry("UA", "Europe/Kyiv"),
            Map.entry("MD", "Europe/Chisinau"), Map.entry("RS", "Europe/Belgrade"), Map.entry("HR", "Europe/Zagreb"),
            Map.entry("TR", "Europe/Istanbul"), Map.entry("RU", "Europe/Moscow"), Map.entry("IL", "Asia/Jerusalem"),
            Map.entry("AE", "Asia/Dubai"), Map.entry("SA", "Asia/Riyadh"), Map.entry("QA", "Asia/Qatar"),
            Map.entry("BH", "Asia/Bahrain"), Map.entry("OM", "Asia/Muscat"), Map.entry("AM", "Asia/Yerevan"),
            Map.entry("GE", "Asia/Tbilisi"), Map.entry("AZ", "Asia/Baku"), Map.entry("KZ", "Asia/Almaty"),
            Map.entry("IN", "Asia/Kolkata"), Map.entry("SG", "Asia/Singapore"), Map.entry("MY", "Asia/Kuala_Lumpur"),
            Map.entry("TH", "Asia/Bangkok"), Map.entry("VN", "Asia/Ho_Chi_Minh"), Map.entry("ID", "Asia/Jakarta"),
            Map.entry("PH", "Asia/Manila"), Map.entry("HK", "Asia/Hong_Kong"), Map.entry("TW", "Asia/Taipei"),
            Map.entry("JP", "Asia/Tokyo"), Map.entry("KR", "Asia/Seoul"), Map.entry("AU", "Australia/Sydney"),
            Map.entry("NZ", "Pacific/Auckland"), Map.entry("BR", "America/Sao_Paulo"),
            Map.entry("AR", "America/Argentina/Buenos_Aires"), Map.entry("CL", "America/Santiago"),
            Map.entry("CO", "America/Bogota"), Map.entry("MX", "America/Mexico_City"),
            Map.entry("ZA", "Africa/Johannesburg")
    );

    private GeoLocationMapper() {}

    public static Profile resolve(String country, String colo) {
        String cc = country == null ? "" : country.trim().toUpperCase(Locale.ROOT);
        String pop = colo == null ? "" : colo.trim().toUpperCase(Locale.ROOT);
        String timezone = COLO_TIMEZONES.getOrDefault(pop, COUNTRY_TIMEZONES.getOrDefault(cc, DEFAULT.timezone()));
        String locale;
        String acceptLanguage;
        switch (cc) {
            case "GB", "UK" -> { locale = "en-GB"; acceptLanguage = "en-GB,en-US;q=0.9,en;q=0.8"; }
            case "CA" -> { locale = "en-CA"; acceptLanguage = "en-CA,en-US;q=0.9,en;q=0.8"; }
            case "AU" -> { locale = "en-AU"; acceptLanguage = "en-AU,en-US;q=0.9,en;q=0.8"; }
            case "NZ" -> { locale = "en-NZ"; acceptLanguage = "en-NZ,en-US;q=0.9,en;q=0.8"; }
            case "IE" -> { locale = "en-IE"; acceptLanguage = "en-IE,en-GB;q=0.9,en;q=0.8"; }
            default -> { locale = DEFAULT.locale(); acceptLanguage = DEFAULT.acceptLanguage(); }
        }
        return new Profile(safeTimezone(timezone), locale, acceptLanguage);
    }

    public static String safeTimezone(String raw) {
        if (raw == null) return "UTC";
        String s = raw.trim();
        if (s.isEmpty() || s.startsWith("/") || s.endsWith("/") || s.contains("..") || !SAFE_TZ.matcher(s).matches()) {
            return "UTC";
        }
        return s;
    }
}
