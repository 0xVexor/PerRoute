use std::ffi::{CStr, CString};
use std::os::raw::c_char;

use crate::geo::resolve_geo;
use crate::json_mini::JsonValue;

#[no_mangle]
pub extern "C" fn perroute_core_version() -> *mut c_char {
    into_c_string(env!("CARGO_PKG_VERSION"))
}

/// Resolves exit `(country, colo)` into a JSON GeoProfile string. Caller must free with `perroute_free_string`.
#[no_mangle]
pub extern "C" fn perroute_resolve_geo_json(
    country: *const c_char,
    colo: *const c_char,
) -> *mut c_char {
    let cc = from_c_str(country);
    let iata = from_c_str(colo);
    let geo = resolve_geo(cc.as_deref(), iata.as_deref());
    let json = JsonValue::obj(vec![
        ("country", JsonValue::Str(geo.country)),
        ("timezone", JsonValue::Str(geo.timezone)),
        ("locale", JsonValue::Str(geo.locale)),
        ("acceptLanguage", JsonValue::Str(geo.accept_language)),
        ("latitude", JsonValue::Float(geo.latitude)),
        ("longitude", JsonValue::Float(geo.longitude)),
    ]);
    into_c_string(&json.to_pretty_string())
}

#[no_mangle]
pub extern "C" fn perroute_free_string(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let _ = CString::from_raw(ptr);
    }
}

fn from_c_str(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr).to_str().ok().map(|s| s.to_string()) }
}

fn into_c_string(text: &str) -> *mut c_char {
    CString::new(text)
        .unwrap_or_else(|_| CString::new("").unwrap())
        .into_raw()
}
