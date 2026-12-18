const INDEX_HTML: &str = include_str!("../../desktop-app/ui/index.html");
const APP_CSS: &str = include_str!("../../desktop-app/ui/app.css");
const APP_JS: &str = include_str!("../../desktop-app/ui/app.js");
const TZ_DATA_JS: &str = include_str!("../../desktop-app/ui/tz-data.js");
const WORLD_MAP_JS: &str = include_str!("../../desktop-app/ui/world-map.js");
const ICON_48_PNG: &[u8] = include_bytes!("../../desktop-app/ui/icon-48.png");
const FONT_400: &[u8] = include_bytes!("../../desktop-app/ui/fonts/geist-sans-400.woff2");
const FONT_600: &[u8] = include_bytes!("../../desktop-app/ui/fonts/geist-sans-600.woff2");

pub struct StaticUiAsset {
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

pub fn resolve_ui_asset(
    path_with_query: &str,
    control_port: u16,
    expected_token: &str,
) -> Option<Result<StaticUiAsset, (u16, &'static str)>> {
    let (clean_path, query) = match path_with_query.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path_with_query, None),
    };

    if clean_path == "/ui" || clean_path == "/ui/" || clean_path == "/ui/index.html" {
        let supplied = query.and_then(|q| {
            q.split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(k, _)| *k == "token")
                .map(|(_, v)| v)
        });
        if supplied != Some(expected_token) {
            return Some(Err((401, "Missing or invalid ?token= for /ui/ desktop bootstrap")));
        }
        let escaped_tok = expected_token
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let boot_script = format!(
            "<script>window.__PERROUTE_BOOT__={{port:{control_port},token:\"{escaped_tok}\"}};</script>"
        );
        let html = INDEX_HTML.replace("<!-- __PERROUTE_BOOT__ -->", &boot_script);
        return Some(Ok(StaticUiAsset {
            content_type: "text/html; charset=utf-8",
            body: html.into_bytes(),
        }));
    }

    let asset = match clean_path {
        "/ui/app.css" => ("text/css; charset=utf-8", APP_CSS.as_bytes().to_vec()),
        "/ui/app.js" => ("application/javascript; charset=utf-8", APP_JS.as_bytes().to_vec()),
        "/ui/tz-data.js" => ("application/javascript; charset=utf-8", TZ_DATA_JS.as_bytes().to_vec()),
        "/ui/world-map.js" => ("application/javascript; charset=utf-8", WORLD_MAP_JS.as_bytes().to_vec()),
        "/ui/icon-48.png" => ("image/png", ICON_48_PNG.to_vec()),
        "/ui/fonts/geist-sans-400.woff2" => ("font/woff2", FONT_400.to_vec()),
        "/ui/fonts/geist-sans-600.woff2" => ("font/woff2", FONT_600.to_vec()),
        _ => return None,
    };

    Some(Ok(StaticUiAsset {
        content_type: asset.0,
        body: asset.1,
    }))
}
