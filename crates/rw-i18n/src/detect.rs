//! Browser language detection, mirroring scratch-gui's `src/lib/detect-locale.js`.
//!
//! TurboWarp reads the language from `localStorage` first, then the browser
//! language, then a `?locale=` / `?lang=` query parameter. `detect-locale.js`
//! uses `navigator.language`; we also walk `navigator.languages` so that a
//! browser whose preferred language is unsupported but whose second choice is
//! supported still gets a sensible editor language.

use crate::Locale;

/// Key used by TurboWarp to persist the language menu selection
/// (`LANGUAGE_KEY` in scratch-gui).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) const LANGUAGE_KEY: &str = "tw:language";

#[cfg(target_arch = "wasm32")]
pub(crate) fn detect() -> Option<Locale> {
    let window = web_sys::window()?;

    // 1. Explicit URL parameter (?locale= / ?lang=) takes highest priority
    //    and does NOT pollute localStorage['tw:language'].
    let search = window.location().search().unwrap_or_default();
    for key in ["locale", "lang"] {
        if let Some(value) = query_param(&search, key) {
            if let Some(locale) = match_browser_locale(&value) {
                return Some(locale);
            }
        }
    }

    // 2. Stored user selection in localStorage['tw:language'].
    if let Ok(Some(storage)) = window.local_storage() {
        if let Ok(Some(stored)) = storage.get_item(LANGUAGE_KEY) {
            if let Some(locale) = Locale::from_code(&stored) {
                return Some(locale);
            }
        }
    }

    // 3. Browser preferred languages.
    let navigator = window.navigator();
    let languages = navigator.languages();
    let mut candidates: Vec<String> = languages
        .iter()
        .filter_map(|value| value.as_string())
        .collect();
    if candidates.is_empty() {
        if let Some(language) = navigator.language() {
            candidates.push(language);
        }
    }
    for candidate in &candidates {
        if let Some(locale) = match_browser_locale(candidate) {
            return Some(locale);
        }
    }

    None
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn detect() -> Option<Locale> {
    None
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn store(locale: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    if let Ok(Some(storage)) = window.local_storage() {
        let _ = storage.set_item(LANGUAGE_KEY, locale);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn store(_locale: &str) {}

/// Exact locale match first, then the base language, exactly like
/// `detect-locale.js` (`pt-br` → `pt`, `ja-JP` → `ja`).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn match_browser_locale(candidate: &str) -> Option<Locale> {
    let candidate = candidate.trim().replace('_', "-");
    if let Some(locale) = Locale::from_code(&candidate) {
        return Some(locale);
    }
    let base = candidate.split('-').next().unwrap_or(&candidate);
    Locale::from_code(base)
}

/// Reads one query-string parameter, accepting both `?a=b` and `a=b` input.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn query_param(search: &str, key: &str) -> Option<String> {
    let search = search.strip_prefix('?').unwrap_or(search);
    for pair in search.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if name == key {
            let value = percent_decode(value);
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = |byte: u8| (byte as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(high), Some(low)) => {
                        out.push((high * 16 + low) as u8);
                        i += 3;
                    }
                    _ => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_query_parameters() {
        assert_eq!(query_param("?locale=ja", "locale").as_deref(), Some("ja"));
        assert_eq!(
            query_param("lang=zh-cn&locale=de", "lang").as_deref(),
            Some("zh-cn")
        );
        assert_eq!(query_param("?locale=", "locale"), None);
        assert_eq!(query_param("?other=1", "locale"), None);
        assert_eq!(
            query_param("?locale=pt%2Dbr", "locale").as_deref(),
            Some("pt-br")
        );
    }

    #[test]
    fn browser_locale_uses_exact_then_base() {
        assert_eq!(
            match_browser_locale("pt-BR").map(Locale::code),
            Some("pt-br")
        );
        assert_eq!(match_browser_locale("ja-JP").map(Locale::code), Some("ja"));
        assert_eq!(match_browser_locale("de_AT").map(Locale::code), Some("de"));
        assert_eq!(match_browser_locale("xx-YY"), None);
    }
}
