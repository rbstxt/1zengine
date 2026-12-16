//! 設定メニュー（`components/menu-bar/settings-menu.jsx`、`tw-theme-*.jsx`）。
//!
//! 並び順は TurboWarp と同じ:
//! Language / Switch To Dark Mode / Block Colors / Accent。

use super::assets::Icon;
use super::dropdown::Entry;
use super::{Action, BlockTheme, MenuBarState, SubMenuId};
use rw_theme::{Accent, Mode};

/// `@turbowarp/scratch-l10n` の言語一覧（並び順も同じ）。
/// 文字列は各言語の自称。i18n 本体は L6 担当が持つ。
pub(crate) const LOCALES: &[(&str, &str)] = &[
    ("ab", "Аҧсшәа"),
    ("af", "Afrikaans"),
    ("ar", "العربية"),
    ("am", "አማርኛ"),
    ("an", "Aragonés"),
    ("ast", "Asturianu"),
    ("az", "Azeri"),
    ("id", "Bahasa Indonesia"),
    ("bn", "বাংলা"),
    ("be", "Беларуская"),
    ("bg", "Български"),
    ("ca", "Català"),
    ("cs", "Česky"),
    ("cy", "Cymraeg"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("et", "Eesti"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español (España)"),
    ("es-419", "Español Latinoamericano"),
    ("eo", "Esperanto"),
    ("eu", "Euskara"),
    ("fa", "فارسی"),
    ("fil", "Filipino"),
    ("fr", "Français"),
    ("fy", "Frysk"),
    ("ga", "Gaeilge"),
    ("gd", "Gàidhlig"),
    ("gl", "Galego"),
    ("ko", "한국어"),
    ("ha", "Hausa"),
    ("hy", "Հայերեն"),
    ("he", "עִבְרִית"),
    ("hi", "हिंदी"),
    ("hr", "Hrvatski"),
    ("xh", "isiXhosa"),
    ("zu", "isiZulu"),
    ("is", "Íslenska"),
    ("it", "Italiano"),
    ("ka", "ქართული ენა"),
    ("kk", "қазақша"),
    ("qu", "Kichwa"),
    ("sw", "Kiswahili"),
    ("ht", "Kreyòl ayisyen"),
    ("ku", "Kurdî"),
    ("ckb", "کوردیی ناوەندی"),
    ("lv", "Latviešu"),
    ("lt", "Lietuvių"),
    ("hu", "Magyar"),
    ("mi", "Māori"),
    ("mn", "Монгол хэл"),
    ("nl", "Nederlands"),
    ("ja", "日本語"),
    ("ja-Hira", "にほんご"),
    ("nb", "Norsk Bokmål"),
    ("nn", "Norsk Nynorsk"),
    ("oc", "Occitan"),
    ("or", "ଓଡ଼ିଆ"),
    ("uz", "Oʻzbekcha"),
    ("th", "ไทย"),
    ("km", "ភាសាខ្មែរ"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("pt-br", "Português Brasileiro"),
    ("rap", "Rapa Nui"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("nso", "Sepedi"),
    ("tn", "Setswana"),
    ("sk", "Slovenčina"),
    ("sl", "Slovenščina"),
    ("sr", "Српски"),
    ("fi", "Suomi"),
    ("sv", "Svenska"),
    ("vi", "Tiếng Việt"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("zh-cn", "简体中文"),
    ("zh-tw", "繁體中文"),
];

pub(crate) fn entries(state: &MenuBarState) -> Vec<Entry> {
    let dark = state.preferences.mode == Mode::Dark;
    let theme_label = if dark {
        rw_i18n::t("tw.darkMode", "Switch To Light Mode")
    } else {
        rw_i18n::t("tw.lightMode", "Switch To Dark Mode")
    };
    let theme_icon = if dark { Icon::Sun } else { Icon::Moon };
    let next_theme = if dark { Mode::Light } else { Mode::Dark };

    vec![
        Entry::item(rw_i18n::t("gui.menuBar.language", "Language"))
            .with_icon(Icon::Language)
            .submenu(SubMenuId::Language, language_entries(state.locale)),
        Entry::action(theme_label, Action::SetGuiTheme(next_theme)).with_icon(theme_icon),
        Entry::item(rw_i18n::t("tw.menuBar.blockColors", "Block Colors"))
            .with_icon(Icon::Blocks(state.preferences.blocks))
            .submenu(SubMenuId::Blocks, blocks_entries(state.preferences.blocks)),
        Entry::item(rw_i18n::t("tw.menuBar.accent", "Accent"))
            .with_icon(Icon::Accent(state.preferences.accent))
            .submenu(SubMenuId::Accent, accent_entries(state.preferences.accent)),
    ]
}

fn language_entries(current: &str) -> Vec<Entry> {
    LOCALES
        .iter()
        .map(|(code, name)| {
            Entry::action(*name, Action::SetLanguage(code)).checked(*code == current)
        })
        .collect()
}

fn blocks_entries(current: BlockTheme) -> Vec<Entry> {
    let original = Entry::action(
        rw_i18n::t("tw.blockColors.three", "Original"),
        Action::SetBlocksTheme(BlockTheme::Three),
    )
    .with_icon(Icon::Blocks(BlockTheme::Three))
    .checked(current == BlockTheme::Three);
    let high_contrast = Entry::action(
        rw_i18n::t("tw.blockColors.highContrast", "High Contrast"),
        Action::SetBlocksTheme(BlockTheme::HighContrast),
    )
    .with_icon(Icon::Blocks(BlockTheme::HighContrast))
    .checked(current == BlockTheme::HighContrast);
    let dark = Entry::action(
        rw_i18n::t("tw.blockColors.dark", "Dark (Beta)"),
        Action::SetBlocksTheme(BlockTheme::Dark),
    )
    .with_icon(Icon::Blocks(BlockTheme::Dark))
    .checked(current == BlockTheme::Dark);
    let custom = Entry::action(
        rw_i18n::t("tw.blockColors.custom", "Customize in Addon Settings"),
        Action::OpenAddonSettings("editor-theme3"),
    )
    .with_icon(Icon::BlocksCustom);
    let custom = Entry {
        open_link: true,
        ..custom
    };

    vec![original, high_contrast, dark, custom]
}

fn accent_entries(current: Accent) -> Vec<Entry> {
    let mut entries = Vec::with_capacity(4);
    for (accent, id, label) in [
        (Accent::Red, "tw.accent.red", "Red"),
        (Accent::Purple, "tw.accent.purple", "Purple"),
        (Accent::Blue, "tw.accent.blue", "Blue"),
        (Accent::Rainbow, "tw.accent.rainbow", "Rainbow"),
    ] {
        entries.push(
            Entry::action(rw_i18n::t(id, label), Action::SetAccent(accent))
                .with_icon(Icon::Accent(accent))
                .checked(current == accent),
        );
    }
    entries
}
