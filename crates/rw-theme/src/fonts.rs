//! Font families shared by the editor, blocks, and costume tools.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::sync::{OnceLock, RwLock};

#[cfg(not(target_arch = "wasm32"))]
use egui::FontData;
use egui::{Context, FontDefinitions, FontFamily, FontId};

use crate::typography::{BLOCK_FONT_STACK, GUI_FONT_STACK};

/// Interned custom CSS font family identifier so [`Font`] stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CustomFontId(u32);

static CUSTOM_FONT_FAMILIES: OnceLock<RwLock<Vec<&'static str>>> = OnceLock::new();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Font {
    #[default]
    Gui,
    Blocks,
    Monospace,
    Costume(CostumeFont),
    Custom(CustomFontId),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Weight {
    #[default]
    Regular,
    Medium,
    SemiBold,
    Bold,
}

impl Weight {
    /// Numeric CSS `font-weight` value (CSS Fonts 4).
    pub const fn css(self) -> u16 {
        match self {
            Self::Regular => 400,  // CSS normal
            Self::Medium => 500,   // scratch-gui components/gui/gui.css:67, components/prompt/prompt.css:19
            Self::SemiBold => 600, // scratch-gui components/prompt/prompt.css:64
            Self::Bold => 700,     // scratch-gui css/typography.css:7
        }
    }
}

impl Font {
    /// Intern a custom or CJK CSS font family name (capped at 256 unique names).
    pub fn custom(family: &str) -> Self {
        let store = CUSTOM_FONT_FAMILIES.get_or_init(|| RwLock::new(Vec::new()));
        if let Ok(list) = store.read()
            && let Some(idx) = list.iter().position(|&s| s == family)
        {
            return Self::Custom(CustomFontId(idx as u32));
        }
        if let Ok(mut list) = store.write() {
            if let Some(idx) = list.iter().position(|&s| s == family) {
                return Self::Custom(CustomFontId(idx as u32));
            }
            if list.len() < 256 {
                let leaked: &'static str = Box::leak(family.to_owned().into_boxed_str());
                let idx = list.len() as u32;
                list.push(leaked);
                return Self::Custom(CustomFontId(idx));
            }
        }
        Self::Gui
    }

    pub fn css_family(self) -> &'static str {
        match self {
            Self::Gui => GUI_FONT_STACK,
            Self::Blocks => BLOCK_FONT_STACK,
            Self::Monospace => "monospace",
            Self::Costume(font) => font.name(),
            Self::Custom(id) => CUSTOM_FONT_FAMILIES
                .get()
                .and_then(|store| store.read().ok())
                .and_then(|list| list.get(id.0 as usize).copied())
                .unwrap_or(GUI_FONT_STACK),
        }
    }

    /// The corresponding egui font, for widgets that own their text layout.
    pub fn egui_id(self, size: f32, weight: Weight) -> FontId {
        let family = match self {
            Self::Costume(font) => FontFamily::Name(font.name().into()),
            Self::Monospace => FontFamily::Monospace,
            _ => match weight {
                Weight::Regular => FontFamily::Proportional,
                Weight::Medium => FontFamily::Name(MEDIUM.into()),
                Weight::SemiBold | Weight::Bold => FontFamily::Name(BOLD.into()),
            },
        };
        FontId::new(size, family)
    }
}

/// The font names are the values stored in Scratch costume SVGs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CostumeFont {
    SansSerif,
    Serif,
    Handwriting,
    Marker,
    Curly,
    Pixel,
    Scratch,
}

macro_rules! costume_fonts {
    ($($variant:ident => ($name:literal, $file:literal)),+ $(,)?) => {
        impl CostumeFont {
            pub const ALL: [Self; 7] = [$(Self::$variant),+];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }

            pub const fn woff2(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(concat!("../assets/fonts/", $file, ".woff2"))),+
                }
            }

            // Only egui's native text engine consumes the decoded tables; the web
            // build rasterizes with Canvas2D from the WOFF2 faces above.
            #[cfg(not(target_arch = "wasm32"))]
            pub const fn sfnt(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(concat!(env!("OUT_DIR"), "/", $file, ".sfnt"))),+
                }
            }
        }
    };
}

costume_fonts! {
    SansSerif => ("Sans Serif", "NotoSans-Medium"),
    Serif => ("Serif", "SourceSerifPro-Regular"),
    Handwriting => ("Handwriting", "handlee-regular"),
    Marker => ("Marker", "Knewave"),
    Curly => ("Curly", "Griffy-Regular"),
    Pixel => ("Pixel", "Grand9K-Pixel"),
    Scratch => ("Scratch", "ScratchSavers_b2"),
}

#[cfg(not(target_arch = "wasm32"))]
const REGULAR: &str = "RustWarp UI Regular";
const BOLD: &str = "RustWarp UI Bold";
const MEDIUM: &str = "RustWarp UI Medium";

/// Install the editor and costume font families before the first egui frame.
pub fn install(ctx: &Context) {
    let mut definitions = FontDefinitions::default();
    let mut regular = vec![];
    let mut bold = vec![];
    let mut medium = vec![];

    #[cfg(not(target_arch = "wasm32"))]
    if let Some((regular_font, bold_font, medium_font)) = system::ui_fonts() {
        definitions
            .font_data
            .insert(REGULAR.into(), Arc::new(regular_font));
        definitions
            .font_data
            .insert(BOLD.into(), Arc::new(bold_font));
        regular.push(REGULAR.into());
        bold.push(BOLD.into());
        if let Some(font) = medium_font {
            definitions.font_data.insert(MEDIUM.into(), Arc::new(font));
            medium.push(MEDIUM.into());
        }
    }

    #[cfg(target_arch = "wasm32")]
    crate::text::register_web_fonts();

    regular.extend(
        definitions.families[&FontFamily::Proportional]
            .iter()
            .cloned(),
    );
    bold.extend(regular.iter().cloned());
    medium.extend(regular.iter().cloned());
    definitions
        .families
        .insert(FontFamily::Name(MEDIUM.into()), medium);
    definitions
        .families
        .insert(FontFamily::Name(BOLD.into()), bold);
    definitions
        .families
        .insert(FontFamily::Proportional, regular.clone());

    for font in CostumeFont::ALL {
        let name = font.name();
        #[cfg(not(target_arch = "wasm32"))]
        {
            definitions
                .font_data
                .insert(name.into(), Arc::new(FontData::from_static(font.sfnt())));
            let mut fallback = vec![name.to_owned()];
            fallback.extend(regular.iter().cloned());
            definitions
                .families
                .insert(FontFamily::Name(name.into()), fallback);
        }
        // The web build rasterizes GUI and block text with Canvas2D, which uses the
        // WOFF2 `FontFace`s registered by `text::register_web_fonts`. egui's decoded
        // SFNT copies are only used by the native text engine, and linking them cost
        // about 1 MiB of the Wasm payload (fonts.rs `sfnt`).
        #[cfg(target_arch = "wasm32")]
        definitions
            .families
            .insert(FontFamily::Name(name.into()), regular.clone());
    }

    ctx.set_fonts(definitions);
}

#[cfg(not(target_arch = "wasm32"))]
mod system {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::OnceLock,
    };

    use super::*;

    type UiFonts = (FontData, FontData, Option<FontData>);

    pub(super) fn ui_fonts() -> Option<UiFonts> {
        static UI_FONTS: OnceLock<Option<UiFonts>> = OnceLock::new();
        UI_FONTS.get_or_init(load).clone()
    }

    fn load() -> Option<UiFonts> {
        #[cfg(target_os = "macos")]
        if let Ok(data) = fs::read("/System/Library/Fonts/HelveticaNeue.ttc") {
            // The system collection's regular, bold and medium faces have these indices.
            let data = Arc::new(data);
            return Some((
                FontData::from_blob(data.clone(), 0),
                FontData::from_blob(data.clone(), 1),
                Some(FontData::from_blob(data, 10)),
            ));
        }

        font_paths().into_iter().find_map(|(regular, bold)| {
            let regular = fs::read(regular).ok()?;
            let bold = fs::read(bold).ok()?;
            Some((
                FontData::from_owned(regular),
                FontData::from_owned(bold),
                None,
            ))
        })
    }

    fn font_paths() -> Vec<(PathBuf, PathBuf)> {
        let pair = |dir: &Path, regular, bold| (dir.join(regular), dir.join(bold));
        if cfg!(target_os = "windows") {
            let dir = std::env::var_os("WINDIR")
                .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
                .join("Fonts");
            return vec![pair(&dir, "arial.ttf", "arialbd.ttf")];
        }
        if cfg!(target_os = "macos") {
            return vec![pair(
                Path::new("/System/Library/Fonts/Supplemental"),
                "Arial.ttf",
                "Arial Bold.ttf",
            )];
        }

        [
            "/usr/share/fonts/truetype/liberation2",
            "/usr/share/fonts/truetype/liberation",
            "/usr/share/fonts/liberation",
            "/usr/share/fonts/TTF",
        ]
        .into_iter()
        .map(|dir| {
            pair(
                Path::new(dir),
                "LiberationSans-Regular.ttf",
                "LiberationSans-Bold.ttf",
            )
        })
        .collect()
    }
}
