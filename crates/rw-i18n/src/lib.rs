//! TurboWarp / scratch-l10n translations.
//!
//! Message ids are the same ones scratch-gui passes to react-intl
//! (`gui.menuBar.file`, `gui.gui.codeTab`, …), so ported components can keep
//! using the upstream ids:
//!
//! ```ignore
//! let label = rw_i18n::t("gui.menuBar.file", "File");
//! let count = rw_i18n::t_args("gui.some.count", "{count} items", &[("count", "3")]);
//! ```
//!
//! Block labels and addon strings use their own namespaces and id spaces:
//! [`block_msg`] takes scratch-blocks ids (`MOTION_MOVESTEPS`), [`addon_msg`]
//! takes Scratch Addons ids (`find-bar/@name`, `editor-devtools/copy-block`).
//!
//! The translations are generated offline by `tools/gen.mjs` from
//! `@turbowarp/scratch-l10n`, `scratch-l10n`, `scratch-blocks` and the bundled
//! addons, and embedded as compact little-endian tables (see `tools/gen.mjs`
//! for the format). They are stored uncompressed: wasm data segments are
//! compressed by the web server anyway, and avoiding a decompressor keeps the
//! crate dependency-free and lets every lookup return `&'static str` without
//! allocating. Only the locale/namespace tables that are actually used are
//! parsed, once, on first access.

mod data;
mod detect;
mod icu;
mod table;

use std::fmt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use table::Namespace;

/// A locale supported by TurboWarp, identified by its scratch-l10n code
/// (`"ja"`, `"zh-cn"`, `"pt-br"`, …). Values can only be obtained from
/// [`Locale::from_code`] or [`available_locales`], so the inner index is always
/// valid.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Locale(u8);

impl Locale {
    /// English, the fallback locale.
    pub const ENGLISH: Self = Locale(data::EN_INDEX as u8);

    /// Looks up a locale by scratch-l10n code. Matching is ASCII
    /// case-insensitive and accepts `_` instead of `-`, so `"pt-BR"` and
    /// `"zh_cn"` resolve like `"pt-br"` and `"zh-cn"`.
    pub fn from_code(code: &str) -> Option<Self> {
        let normalized = code.trim().replace('_', "-");
        data::LOCALES
            .iter()
            .position(|meta| meta.code.eq_ignore_ascii_case(&normalized))
            .and_then(|index| u8::try_from(index).ok())
            .map(Locale)
    }

    /// The scratch-l10n code, e.g. `"ja"` or `"pt-br"`.
    pub fn code(self) -> &'static str {
        data::LOCALES[self.0 as usize].code
    }

    /// The language name written in that language, as shown in the language
    /// menu (`"日本語"`, `"Português Brasileiro"`, …).
    pub fn native_name(self) -> &'static str {
        data::LOCALES[self.0 as usize].name
    }

    /// Whether TurboWarp lays this locale out right-to-left.
    pub fn is_rtl(self) -> bool {
        data::LOCALES[self.0 as usize].rtl
    }
}

impl fmt::Debug for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Locale").field(&self.code()).finish()
    }
}

impl Default for Locale {
    fn default() -> Self {
        Self::ENGLISH
    }
}

static CURRENT: AtomicUsize = AtomicUsize::new(data::EN_INDEX);
static ALL_LOCALES: OnceLock<Vec<Locale>> = OnceLock::new();
/// Monotonic revision of the current locale and its translation tables.
///
/// The locale code alone is not enough to describe the strings the editor can
/// display: on wasm the non-English tables are fetched after the locale
/// changes, so `locale()` may already be `ja` while `block_msg` still falls
/// back to English. UI caches that bake translated strings (the block
/// workspace layout, flyout labels, dropdown options) compare this revision so
/// they rebuild when the pack finally arrives.
static REVISION: AtomicUsize = AtomicUsize::new(0);

/// Every locale TurboWarp supports, in scratch-l10n's language-menu order.
pub fn available_locales() -> &'static [Locale] {
    ALL_LOCALES.get_or_init(|| {
        (0..data::LOCALES.len())
            .filter_map(|index| u8::try_from(index).ok().map(Locale))
            .collect()
    })
}

fn current_index() -> usize {
    let index = CURRENT.load(Ordering::Relaxed);
    if index < data::LOCALES.len() {
        index
    } else {
        data::EN_INDEX
    }
}

/// The locale the editor is currently displaying.
pub fn locale() -> Locale {
    Locale(current_index() as u8)
}

/// The current locale's scratch-l10n code.
pub fn locale_code() -> &'static str {
    locale().code()
}

/// Monotonic revision of the current locale and the loaded translation tables.
///
/// Bumped by [`init_locale`], [`set_locale`] and [`install_locale_pack`].
/// Caches that store translated text should include this value in their key:
/// a lazily fetched locale pack can land while the locale code is unchanged.
pub fn revision() -> usize {
    REVISION.load(Ordering::Relaxed)
}

fn bump_revision() {
    REVISION.fetch_add(1, Ordering::Relaxed);
}

/// Whether the current locale is right-to-left.
pub fn is_rtl() -> bool {
    locale().is_rtl()
}

static FORCE_ENGLISH: AtomicBool = AtomicBool::new(false);

/// Fixes the editor language to English from now on, whatever language the
/// caller asks for afterwards (including the browser's preferred language).
/// 1zengine's UI text is English only, so its entry points call this once at
/// startup. Library tests keep using the plain setters through `test_util`.
pub fn force_english() {
    FORCE_ENGLISH.store(true, Ordering::Relaxed);
    init_locale(Locale::ENGLISH);
}

fn effective_locale(locale: Locale) -> Locale {
    if FORCE_ENGLISH.load(Ordering::Relaxed) {
        Locale::ENGLISH
    } else {
        locale
    }
}

fn store_locale_unchecked(locale: Locale) {
    CURRENT.store(locale.0 as usize, Ordering::Relaxed);
    bump_revision();
    sync_document_lang_dir(locale);
    notify_locale_needed(locale);
}

/// Initializes the editor language at startup (updates `<html lang dir>`)
/// WITHOUT writing to `localStorage['tw:language']`.
pub fn init_locale(locale: Locale) {
    store_locale_unchecked(effective_locale(locale));
}

/// Switches the editor language and remembers it (`tw:language` in
/// `localStorage` on wasm), like TurboWarp's language menu.
pub fn set_locale(locale: Locale) {
    let locale = effective_locale(locale);
    store_locale_unchecked(locale);
    detect::store(locale.code());
}

/// Maps a normalized locale code (such as `"ja"`, `"zh-cn"`, `"ja-Hira"`) to the
/// filename stem in `crates/rw-i18n/data/{gui,blocks,addons}/<slug>.bin`.
pub fn locale_file_slug(lang: &str) -> Option<&'static str> {
    Locale::from_code(lang).map(|locale| data::LOCALES[locale.0 as usize].file)
}

/// Installs dynamically loaded `gui`, `blocks`, and `addons` binary tables for
/// `lang` (used on `wasm32` where non-English tables are externalized out of `.wasm`).
pub fn install_locale_pack(lang: &str, gui: Vec<u8>, blocks: Vec<u8>, addons: Vec<u8>) {
    let Some(locale) = Locale::from_code(lang) else {
        return;
    };
    if locale == Locale::ENGLISH {
        return;
    }
    let idx = locale.0 as usize;
    let was_missing = !GUI.has_dynamic(idx) || !BLOCKS.has_dynamic(idx) || !ADDONS.has_dynamic(idx);
    GUI.install_dynamic(idx, gui);
    BLOCKS.install_dynamic(idx, blocks);
    ADDONS.install_dynamic(idx, addons);
    let installed = GUI.has_dynamic(idx) || BLOCKS.has_dynamic(idx) || ADDONS.has_dynamic(idx);
    if was_missing && installed {
        bump_revision();
    }
}

/// Returns `true` if translation tables for `lang` are available in memory.
/// Always `true` for English and for any supported locale on native builds.
pub fn has_locale_pack(lang: &str) -> bool {
    let Some(locale) = Locale::from_code(lang) else {
        return false;
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = locale;
        true
    }
    #[cfg(target_arch = "wasm32")]
    {
        if locale == Locale::ENGLISH {
            return true;
        }
        let idx = locale.0 as usize;
        GUI.has_dynamic(idx) && BLOCKS.has_dynamic(idx) && ADDONS.has_dynamic(idx)
    }
}

#[cfg(target_arch = "wasm32")]
fn notify_locale_needed(locale: Locale) {
    use wasm_bindgen::{JsCast, JsValue};
    if has_locale_pack(locale.code()) {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(assets) = js_sys::Reflect::get(&window, &JsValue::from_str("rustwarpExternalAssets"))
    else {
        return;
    };
    if assets.is_undefined() || assets.is_null() {
        return;
    }
    if let Ok(func) = js_sys::Reflect::get(&assets, &JsValue::from_str("onLocaleRequested"))
        && let Some(func) = func.dyn_ref::<js_sys::Function>()
    {
        let _ = func.call1(&assets, &JsValue::from_str(locale.code()));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn notify_locale_needed(_locale: Locale) {}

/// Syncs `<html lang="..." dir="...">` on wasm32.
pub fn sync_document_lang_dir(locale: Locale) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(root) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        {
            let _ = root.set_attribute("lang", locale.code());
            let _ = root.set_attribute("dir", if locale.is_rtl() { "rtl" } else { "ltr" });
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = locale;
    }
}

/// Serializes the GUI messages for `locale` as a JSON object string suitable
/// for `vm.setLocale(code, messages)`.
pub fn vm_locale_messages_json(locale: Locale) -> String {
    let idx = locale.0 as usize;
    let entries = GUI.all_messages(idx);
    if entries.is_empty() {
        return "{}".to_owned();
    }
    let mut out = String::with_capacity(entries.len() * 40);
    out.push('{');
    let mut first = true;
    for (k, v) in entries {
        if !first {
            out.push(',');
        }
        first = false;
        push_json_string(&mut out, k);
        out.push(':');
        push_json_string(&mut out, v);
    }
    out.push('}');
    out
}

fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Regional parent fallback before falling back to English.
fn regional_fallback_index(locale_index: usize) -> Option<usize> {
    let code = data::LOCALES.get(locale_index)?.code;
    let parent_code = match code {
        "zh-tw" => "zh-cn",
        "ja-Hira" => "ja",
        "nn" => "nb",
        "pt-br" => "pt",
        "es-419" => "es",
        _ => return None,
    };
    Locale::from_code(parent_code).map(|l| l.0 as usize)
}

/// Switches the editor language by scratch-l10n code. Returns `false` (and
/// leaves the current locale unchanged) when the code is not supported.
pub fn set_locale_code(code: &str) -> bool {
    match Locale::from_code(code) {
        Some(locale) => {
            set_locale(locale);
            true
        }
        None => false,
    }
}

/// Switches the editor language by scratch-l10n code without writing to `localStorage`.
pub fn init_locale_code(code: &str) -> bool {
    match Locale::from_code(code) {
        Some(locale) => {
            init_locale(locale);
            true
        }
        None => false,
    }
}

/// Picks the initial locale the way TurboWarp does: `?locale=`/`?lang=`, then
/// a stored `tw:language` choice, then the browser's preferred languages.
/// On native builds this is always English, and once [`force_english`] has
/// been called it is always English on every target.
pub fn detect_locale() -> Locale {
    if FORCE_ENGLISH.load(Ordering::Relaxed) {
        return Locale::ENGLISH;
    }
    detect::detect().unwrap_or(Locale::ENGLISH)
}

static GUI: Namespace = Namespace::new(data::GUI_KEYS, data::GUI_EN, data::GUI_BLOBS);
static BLOCKS: Namespace = Namespace::new(data::BLOCKS_KEYS, data::BLOCKS_EN, data::BLOCKS_BLOBS);
static ADDONS: Namespace = Namespace::new(data::ADDONS_KEYS, data::ADDONS_EN, data::ADDONS_BLOBS);

/// The product name every `{APP_NAME}` placeholder expands to.
///
/// TurboWarp's translations say `{APP_NAME}` wherever they name the editor, and
/// `tools/gen.mjs` rewrites the literal "TurboWarp" occurrences to "RustWarp"
/// (except for "TurboWarp Packager" and the "not affiliated with TurboWarp"
/// disclaimers). This constant is what a placeholder becomes at lookup time.
pub const APP_NAME: &str = "RustWarp";

/// The gui translation for the current locale. English uses the call-site
/// default (the English source string), exactly like react-intl's
/// `defaultMessage`.
fn gui_message(id: &str) -> Option<&'static str> {
    let index = current_index();
    if index == data::EN_INDEX {
        return None;
    }
    GUI.message_with_fallback(index, regional_fallback_index(index), id)
}

/// Translates a scratch-gui message id (`gui.menuBar.file`) and falls back to
/// `default` (the English string from the JSX) when the id is unknown or the
/// current locale has no translation.
///
/// `default` is not required to be `'static` because the wasm host passes the
/// literal from the JS call site (`web/monitors.js` and friends).
pub fn t(id: &str, default: &str) -> String {
    // `gui_message` is `&'static str`; the `match` (rather than `unwrap_or`) lets
    // it coerce to the shorter lifetime of `default`.
    let message = match gui_message(id) {
        Some(message) => message,
        None => default,
    };
    if message.contains("{APP_NAME}") {
        message.replace("{APP_NAME}", APP_NAME)
    } else {
        message.to_string()
    }
}

/// Like [`t`], but also expands ICU placeholders:
/// `{name}`, `{name, number}`, `{name, plural, …}` and `{name, select, …}`.
///
/// `default` is not required to be `'static` for the same reason as [`t`].
pub fn t_args(id: &str, default: &str, args: &[(&str, &str)]) -> String {
    let message = match gui_message(id) {
        Some(message) => message,
        None => default,
    };
    if !args.iter().any(|(k, _)| *k == "APP_NAME") && message.contains("{APP_NAME}") {
        let mut with_app = Vec::with_capacity(args.len() + 1);
        with_app.extend_from_slice(args);
        with_app.push(("APP_NAME", APP_NAME));
        icu::format(message, &with_app, locale_code())
    } else {
        icu::format(message, args, locale_code())
    }
}

/// Translates a scratch-blocks label id (`MOTION_MOVESTEPS`). Falls back to
/// English, then to `""` for unknown ids; use [`block_msg_or`] when a default
/// should be visible instead.
pub fn block_msg(id: &str) -> &'static str {
    block_msg_or(id, "")
}

/// Translates a scratch-blocks label id, returning `default` for unknown ids.
pub fn block_msg_or<'a>(id: &str, default: &'a str) -> &'a str {
    let index = current_index();
    match BLOCKS.message_with_fallback(index, regional_fallback_index(index), id) {
        Some(message) => message,
        None => default,
    }
}

/// Translates a Scratch Addons message id (`find-bar/@name`,
/// `editor-devtools/copy-block`). Falls back to English, then to `""`.
pub fn addon_msg(id: &str) -> &'static str {
    addon_msg_or(id, "")
}

/// Translates a Scratch Addons message id, returning `default` for unknown ids.
pub fn addon_msg_or<'a>(id: &str, default: &'a str) -> &'a str {
    let index = current_index();
    match ADDONS.message_with_fallback(index, regional_fallback_index(index), id) {
        Some(message) => message,
        None => default,
    }
}

/// Like [`addon_msg`], but expands ICU placeholders (addon strings use
/// `{count, plural, …}` in a few places).
pub fn addon_msg_args(id: &str, args: &[(&str, &str)]) -> String {
    let message = addon_msg_or(id, "");
    if !args.iter().any(|(k, _)| *k == "APP_NAME") && message.contains("{APP_NAME}") {
        let mut with_app = Vec::with_capacity(args.len() + 1);
        with_app.extend_from_slice(args);
        with_app.push(("APP_NAME", APP_NAME));
        icu::format(message, &with_app, locale_code())
    } else {
        icu::format(message, args, locale_code())
    }
}

/// All GUI and built-in extension messages for the current locale, suitable for
/// passing to `scratch-vm`'s `vm.setLocale(locale, messages)`.
pub fn extension_messages() -> Vec<(&'static str, &'static str)> {
    GUI.all_messages(current_index())
}

/// Helpers for tests that observe or change the process-wide locale.
#[cfg(any(test, feature = "test-util"))]
pub mod test_util {
    use super::{Locale, locale, store_locale_unchecked};
    use std::sync::{Mutex, MutexGuard};

    static LOCALE_LOCK: Mutex<()> = Mutex::new(());

    #[must_use = "keep the guard alive while using the test locale"]
    pub struct LocaleGuard {
        _lock: MutexGuard<'static, ()>,
        previous: Locale,
    }

    impl Drop for LocaleGuard {
        fn drop(&mut self) {
            store_locale_unchecked(self.previous);
        }
    }

    /// Sets the locale until the guard drops, including if the test panics.
    pub fn locale_guard(code: &str) -> LocaleGuard {
        let target = Locale::from_code(code).unwrap_or_else(|| panic!("unknown locale {code}"));
        let lock = LOCALE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let guard = LocaleGuard {
            _lock: lock,
            previous: locale(),
        };
        // Tests exercise the translation tables directly, so bypass
        // `force_english` here even though the app never switches away.
        store_locale_unchecked(target);
        guard
    }

    pub fn with_locale(code: &str, f: impl FnOnce()) {
        let _locale = locale_guard(code);
        f();
    }
}

/// Formats `message` with `args` for `locale`, bypassing the current locale.
///
/// `icu::format` is crate-private because every real call goes through [`t_args`]
/// or [`addon_msg_args`]; property tests need the formatter itself.
#[doc(hidden)]
pub fn format_for_test(message: &str, args: &[(&str, &str)], locale: &str) -> String {
    icu::format(message, args, locale)
}

/// Resolves a browser language tag the way [`detect_locale`] does: an exact
/// locale match first, then the base language.
#[doc(hidden)]
pub fn match_for_test(candidate: &str) -> Option<Locale> {
    detect::match_browser_locale(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_util::with_locale;

    #[test]
    fn english_keeps_call_site_defaults() {
        with_locale("en", || {
            assert_eq!(t("gui.menuBar.file", "File"), "File");
            assert_eq!(t("gui.gui.codeTab", "Code"), "Code");
        });
    }

    #[test]
    fn japanese_known_ids() {
        with_locale("ja", || {
            assert_eq!(t("gui.menuBar.file", "File"), "ファイル");
            assert_eq!(t("gui.menuBar.edit", "Edit"), "編集");
            assert_eq!(t("gui.menuBar.language", "Language"), "言語");
            assert_eq!(t("gui.gui.codeTab", "Code"), "コード");
            assert_eq!(t("gui.gui.costumesTab", "Costumes"), "コスチューム");
        });
    }

    #[test]
    fn german_known_ids() {
        with_locale("de", || {
            assert_eq!(t("gui.menuBar.file", "File"), "Datei");
            assert_eq!(t("gui.gui.codeTab", "Code"), "Skripte");
            assert_eq!(t("gui.gui.soundsTab", "Sounds"), "Klänge");
        });
    }

    #[test]
    fn substitutes_placeholders() {
        with_locale("ja", || {
            assert_eq!(
                t_args(
                    "gui.connection.updatePeripheral.microBitConnect",
                    "Connect your {extensionName} to this device using a USB cable.",
                    &[("extensionName", "micro:bit")]
                ),
                "micro:bitをUSBケーブルで接続してください"
            );
            assert_eq!(
                t_args(
                    "gui.connection.updatePeripheral.progress",
                    "Updating {progressPercentage}%",
                    &[("progressPercentage", "42")]
                ),
                " 42% 更新中"
            );
        });
        with_locale("de", || {
            assert_eq!(
                t_args(
                    "gui.crashMessage.errorNumber",
                    "Your error was logged with id {errorId}",
                    &[("errorId", "abc")]
                ),
                "Der Fehler wurde unter der ID abc gespeichert."
            );
        });
    }

    #[test]
    fn unknown_ids_fall_back_to_default() {
        with_locale("ja", || {
            assert_eq!(t("gui.this.id.does.not.exist", "Fallback"), "Fallback");
            assert_eq!(
                t_args(
                    "gui.this.id.does.not.exist",
                    "Hello {name}",
                    &[("name", "World")]
                ),
                "Hello World"
            );
        });
    }

    #[test]
    fn block_labels() {
        with_locale("ja", || {
            assert_eq!(block_msg("MOTION_MOVESTEPS"), "%1 歩動かす");
            assert_eq!(block_msg("LOOKS_SAY"), "%1 と言う");
            assert_eq!(block_msg("PROCEDURES_DEFINITION"), "定義 %1");
            assert_eq!(block_msg("PROCEDURES_RETURN"), "%1を返す");
            assert_eq!(block_msg("PROCEDURES_DOCS"), "～を返すの使い方");
            assert_eq!(block_msg("PROCEDURES_TO_REPORTER"), "リポーターへ変更");
            assert_eq!(block_msg("PROCEDURES_TO_STATEMENT"), "ステートメントへ変更");
            assert_eq!(block_msg("DATA_ITEMOFLIST"), "%2 の %1 番目");
            assert_eq!(block_msg("CATEGORY_MOTION"), "動き");
            assert_eq!(block_msg("CATEGORY_LOOKS"), "見た目");
            assert_eq!(block_msg("CATEGORY_VARIABLES"), "変数");
            assert_eq!(block_msg("CATEGORY_MYBLOCKS"), "ブロック定義");
            assert_eq!(block_msg("NEW_VARIABLE"), "変数を作る");
            assert_eq!(block_msg("NEW_LIST"), "リストを作る");
            assert_eq!(block_msg("NEW_PROCEDURE"), "ブロックを作る");
            assert_eq!(block_msg("MOTION_GOTO_RANDOM"), "どこかの場所");
            assert_eq!(block_msg("MOTION_GOTO_POINTER"), "マウスのポインター");
            assert_eq!(block_msg("CONTROL_STOP_ALL"), "すべてを止める");
            assert_eq!(block_msg("CONTROL_STOP_THIS"), "このスクリプトを止める");
            assert_eq!(block_msg("EVENT_WHENKEYPRESSED_SPACE"), "スペース");
            assert_eq!(block_msg("EVENT_WHENKEYPRESSED_UP"), "上向き矢印");
            assert_eq!(block_msg("LOOKS_EFFECT_COLOR"), "色");
            assert_eq!(
                block_msg("MOTION_STAGE_SELECTED"),
                "ステージに動きブロックはありません"
            );
            assert_eq!(block_msg("LOOKS_HELLO"), "こんにちは!");
            assert_eq!(block_msg("NOT_A_REAL_BLOCK"), "");
            assert_eq!(block_msg_or("NOT_A_REAL_BLOCK", "fallback"), "fallback");
        });
        with_locale("ar", || {
            assert_eq!(block_msg("MOTION_MOVESTEPS"), "تحرك %1 خطوة");
            assert_eq!(block_msg("PROCEDURES_DEFINITION"), "عر\u{0651}\u{0650}ف %1");
            assert_eq!(block_msg("CATEGORY_MOTION"), "الحركة");
            assert_eq!(block_msg("NEW_VARIABLE"), "إنشاء متغير");
            assert_eq!(block_msg("PROCEDURES_RETURN"), "return %1");
        });
        with_locale("es-419", || {
            assert_eq!(block_msg("PROCEDURES_RETURN"), "devolver %1");
            assert_eq!(block_msg("PROCEDURES_DOCS"), "Cómo usar devolver");
        });
        with_locale("de", || {
            assert_eq!(block_msg("MOTION_MOVESTEPS"), "gehe %1 er Schritt");
            assert_eq!(block_msg("PROCEDURES_RETURN"), "gebe %1 aus ");
        });
        with_locale("en", || {
            assert_eq!(block_msg("PROCEDURES_RETURN"), "return %1");
            assert_eq!(block_msg("PROCEDURES_DOCS"), "How to use return");
            assert_eq!(block_msg("PROCEDURES_TO_REPORTER"), "Change To Reporter");
            assert_eq!(block_msg("PROCEDURES_TO_STATEMENT"), "Change To Statement");
        });
    }

    #[test]
    fn addon_labels_and_plurals() {
        with_locale("ja", || {
            assert_eq!(addon_msg("find-bar/@name"), "エディター検索バー");
            assert_eq!(
                addon_msg_args("editor-devtools/orphaned", &[("count", "3")]),
                "開発者ツール: 未使用の値ブロックを 3 個見つけました。削除しますか?"
            );
            // Asset / block context menus used to hard-code these English labels; they must
            // resolve through the addon tables (bug: Japanese showed the English menu entries).
            assert_eq!(addon_msg("move-to-top-bottom/top"), "一番上に移動");
            assert_eq!(addon_msg("move-to-top-bottom/bottom"), "一番下に移動");
            assert_eq!(addon_msg("editor-devtools/paste"), "貼り付け");
            assert_eq!(addon_msg("editor-devtools/clean-plus"), "きれいにする +");
            assert_eq!(addon_msg("editor-devtools/make-space"), "スペースを確保");
        });
        with_locale("en", || {
            assert_eq!(addon_msg("find-bar/@name"), "Editor find bar");
            assert_eq!(addon_msg("move-to-top-bottom/top"), "move to top");
            assert_eq!(addon_msg("move-to-top-bottom/bottom"), "move to bottom");
            assert_eq!(addon_msg("editor-devtools/paste"), "Paste");
            assert_eq!(addon_msg("editor-devtools/clean-plus"), "Clean up Blocks +");
            assert_eq!(
                addon_msg_args("editor-devtools/orphaned", &[("count", "1")]),
                "Developer tools: Delete 1 orphaned reporter block?"
            );
            assert_eq!(
                addon_msg_args("editor-devtools/orphaned", &[("count", "4")]).trim_end(),
                "Developer tools: Delete 4 orphaned reporter blocks?"
            );
        });
        with_locale("ja", || {
            // Clone counter: `clones/clones` carries the count and localizes the label and font.
            assert_eq!(
                addon_msg_args("clones/clones", &[("cloneCount", "6")]),
                "クローン: 6"
            );
        });
    }

    #[test]
    fn locale_metadata() {
        assert_eq!(available_locales().len(), 80);
        assert_eq!(
            Locale::from_code("ja").map(Locale::native_name),
            Some("日本語")
        );
        assert_eq!(Locale::from_code("pt-BR").map(Locale::code), Some("pt-br"));
        assert_eq!(Locale::from_code("zh_cn").map(Locale::code), Some("zh-cn"));
        assert_eq!(Locale::from_code("en-US"), None);
        assert!(Locale::from_code("ar").is_some_and(Locale::is_rtl));
        assert!(Locale::from_code("he").is_some_and(Locale::is_rtl));
        assert!(Locale::from_code("fa").is_some_and(Locale::is_rtl));
        assert!(Locale::from_code("ckb").is_some_and(Locale::is_rtl));
        assert!(!Locale::from_code("ja").is_some_and(Locale::is_rtl));
        assert_eq!(Locale::default(), Locale::ENGLISH);
    }

    #[test]
    fn rtl_flag_tracks_current_locale() {
        with_locale("ar", || assert!(is_rtl()));
        with_locale("en", || assert!(!is_rtl()));
    }

    #[test]
    fn every_embedded_table_parses() {
        for (index, locale) in available_locales().iter().enumerate() {
            assert!(
                GUI.parsed_entries(index).is_some(),
                "gui table for {}",
                locale.code()
            );
            assert!(
                BLOCKS.parsed_entries(index).is_some(),
                "blocks table for {}",
                locale.code()
            );
            assert!(
                ADDONS.parsed_entries(index).is_some(),
                "addons table for {}",
                locale.code()
            );
        }
        // A few sanity checks on the English tables (block/addon lookups use them as fallback).
        assert!(
            BLOCKS
                .parsed_entries(Locale::ENGLISH.0 as usize)
                .is_some_and(|n| n > 200)
        );
        assert!(
            ADDONS
                .parsed_entries(Locale::ENGLISH.0 as usize)
                .is_some_and(|n| n > 500)
        );
    }

    #[test]
    fn no_turbowarp_branding_in_visible_messages() {
        // RustWarp is a Rust rewrite, not TurboWarp: no user-visible string may
        // name the editor "TurboWarp". Regenerate with
        // `node crates/rw-i18n/tools/gen.mjs --rebrand-only` after pulling new
        // translations. The only allowed mention is "TurboWarp Packager", which
        // is a separate product (host names such as `extensions.turbowarp.org`
        // are lowercase and stay as real links).
        for locale in available_locales() {
            let code = locale.code();
            let index = locale.0 as usize;
            for (namespace, messages) in [
                ("gui", GUI.all_messages(index)),
                ("blocks", BLOCKS.all_messages(index)),
                ("addons", ADDONS.all_messages(index)),
            ] {
                for (id, message) in messages {
                    let rest = message.replace("TurboWarp Packager", "");
                    assert!(
                        !rest.contains("TurboWarp"),
                        "{namespace}/{code} {id} still says TurboWarp: {message}"
                    );
                }
            }
        }
    }

    #[test]
    fn app_name_placeholder_is_rustwarp() {
        assert_eq!(APP_NAME, "RustWarp");
        // tw.extensionGallery.name is "{APP_NAME} Extension Gallery" upstream.
        with_locale("ja", || {
            let gallery = t("tw.extensionGallery.name", "{APP_NAME} Extension Gallery");
            assert_eq!(gallery, "RustWarp拡張機能ギャラリー");
            let help = t(
                "tw.settingsModal.storeProjectOptionsHelp",
                "Stores the selected settings in the project so they will be automatically applied when {APP_NAME} loads this project. Warp timer and disable compiler will not be saved.",
            );
            assert!(help.contains("RustWarp"), "{help}");
            assert!(!help.contains("TurboWarp"), "{help}");
        });
    }

    #[test]
    fn locale_file_slug_maps_known_and_unknown_codes() {
        assert_eq!(locale_file_slug("en"), Some("en"));
        assert_eq!(locale_file_slug("ja"), Some("ja"));
        assert_eq!(locale_file_slug("zh-cn"), Some("zh-cn"));
        assert_eq!(locale_file_slug("zh_CN"), Some("zh-cn"));
        assert_eq!(locale_file_slug("pt-BR"), Some("pt-br"));
        assert_eq!(locale_file_slug("ja-Hira"), Some("ja-hira"));
        assert_eq!(locale_file_slug("xx-invalid"), None);
    }

    #[test]
    fn dynamic_locale_pack_install_and_lookup() {
        fn encode_single(key_index: usize, value: &str) -> Vec<u8> {
            let mut buf = Vec::new();
            buf.extend_from_slice(&1u32.to_le_bytes());
            buf.extend_from_slice(&(key_index as u16).to_le_bytes());
            buf.extend_from_slice(&(value.len() as u16).to_le_bytes());
            buf.extend_from_slice(value.as_bytes());
            buf
        }

        let target = Locale::from_code("ab").expect("ab locale exists");
        let idx = target.0 as usize;
        let gui_key = GUI.key_index_pub("gui.menuBar.file").expect("gui key");
        let block_key = BLOCKS.key_index_pub("MOTION_MOVESTEPS").expect("block key");
        let addon_key = ADDONS.key_index_pub("find-bar/@name").expect("addon key");

        with_locale("ab", || {
            let before_install = revision();
            install_locale_pack(
                "ab",
                encode_single(gui_key, "DynFile"),
                encode_single(block_key, "DynMove %1"),
                encode_single(addon_key, "DynFindBar"),
            );
            assert!(
                revision() > before_install,
                "installing a locale pack must bump the translation revision"
            );
            assert!(has_locale_pack("ab"));
            assert!(has_locale_pack("en"));
            assert!(!has_locale_pack("xx-invalid"));
            assert_eq!(t("gui.menuBar.file", "File"), "DynFile");
            assert_eq!(block_msg("MOTION_MOVESTEPS"), "DynMove %1");
            assert_eq!(addon_msg("find-bar/@name"), "DynFindBar");

            // Re-installing the same pack is idempotent and must not look like a
            // translation change (which would rebuild every visible block layout).
            let installed = revision();
            install_locale_pack(
                "ab",
                encode_single(gui_key, "DynFile"),
                encode_single(block_key, "DynMove %1"),
                encode_single(addon_key, "DynFindBar"),
            );
            assert_eq!(revision(), installed);

            GUI.remove_dynamic(idx);
            BLOCKS.remove_dynamic(idx);
            ADDONS.remove_dynamic(idx);
        });
    }
}
