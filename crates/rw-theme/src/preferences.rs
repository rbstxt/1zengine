//! TurboWarp's `tw:theme` local-storage format and system defaults.

use serde::Serialize;
use serde_json::Value;

use crate::{Accent, Mode, Theme, blocks::BlockTheme};

pub const STORAGE_KEY: &str = "tw:theme";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preferences {
    pub mode: Mode,
    pub accent: Accent,
    pub blocks: BlockTheme,
}

impl Preferences {
    /// TurboWarp gives the system high-contrast preference priority over dark mode.
    pub fn from_system(dark: bool, high_contrast: bool) -> Self {
        if high_contrast {
            Self {
                blocks: BlockTheme::HighContrast,
                ..Self::default()
            }
        } else if dark {
            Self {
                mode: Mode::Dark,
                ..Self::default()
            }
        } else {
            Self::default()
        }
    }

    /// Decode a saved preference relative to the current system defaults.
    pub fn from_storage(saved: Option<&str>, system: Self) -> Self {
        let Some(saved) = saved else {
            return system;
        };
        match saved {
            "dark" => {
                return Self {
                    mode: Mode::Dark,
                    ..Self::default()
                };
            }
            "light" => return Self::default(),
            _ => {}
        }
        let Ok(Value::Object(fields)) = serde_json::from_str(saved) else {
            return system;
        };

        // The upstream uses JS truthiness for missing preferences before validating each enum.
        let setting = |name| {
            fields.get(name).filter(|value| match value {
                Value::Null => false,
                Value::Bool(value) => *value,
                Value::Number(value) => value.as_f64() != Some(0.0),
                Value::String(value) => !value.is_empty(),
                _ => true,
            })
        };
        let mode = setting("gui").map_or(system.mode, |value| match value.as_str() {
            Some("dark") => Mode::Dark,
            _ => Mode::Light,
        });
        let accent = setting("accent").map_or(system.accent, |value| match value.as_str() {
            Some("blue") => Accent::Blue,
            Some("purple") => Accent::Purple,
            Some("rainbow") => Accent::Rainbow,
            _ => Accent::Red,
        });
        let blocks = setting("blocks").map_or(system.blocks, |value| match value.as_str() {
            Some("dark") => BlockTheme::Dark,
            Some("high-contrast") => BlockTheme::HighContrast,
            Some("custom") => BlockTheme::Custom,
            _ => BlockTheme::Three,
        });
        Self {
            mode,
            accent,
            blocks,
        }
    }

    /// Encode only preferences that differ from the system. `None` removes the key.
    pub fn to_storage(self, system: Self) -> Option<String> {
        #[derive(Serialize)]
        struct Overrides {
            #[serde(skip_serializing_if = "Option::is_none")]
            accent: Option<&'static str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            gui: Option<&'static str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            blocks: Option<&'static str>,
        }
        let accent = (self.accent != system.accent).then_some(match self.accent {
            Accent::Red => "red",
            Accent::Purple => "purple",
            Accent::Blue => "blue",
            Accent::Rainbow => "rainbow",
        });
        let gui = (self.mode != system.mode).then_some(match self.mode {
            Mode::Light => "light",
            Mode::Dark => "dark",
        });
        let blocks = (self.blocks != system.blocks && self.blocks != BlockTheme::Custom).then_some(
            match self.blocks {
                BlockTheme::Three => "three",
                BlockTheme::Dark => "dark",
                BlockTheme::HighContrast => "high-contrast",
                BlockTheme::Custom => "custom",
            },
        );

        if accent.is_none() && gui.is_none() && blocks.is_none() {
            return None;
        }
        serde_json::to_string(&Overrides {
            accent,
            gui,
            blocks,
        })
        .ok()
    }

    pub fn theme(self) -> Theme {
        Theme::new(self.mode, self.accent, self.blocks)
    }
}

impl From<&Theme> for Preferences {
    fn from(theme: &Theme) -> Self {
        Self {
            mode: theme.mode,
            accent: theme.accent,
            blocks: theme.blocks,
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn css_color(color: egui::Color32) -> String {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r}, {g}, {b}, {:.3})", f32::from(a) / 255.0)
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn blocks_theme_attr(blocks: BlockTheme) -> &'static str {
    match blocks {
        BlockTheme::Three => "three",
        BlockTheme::Dark => "dark",
        BlockTheme::HighContrast => "high-contrast",
        BlockTheme::Custom => "custom",
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn document_css_properties(theme: &Theme) -> [(&'static str, egui::Color32); 30] {
    let stage = theme.stage_block_palette();
    [
        ("--ui-primary", theme.ui_primary),
        ("--ui-secondary", theme.ui_secondary),
        ("--ui-tertiary", theme.ui_tertiary),
        ("--ui-white", theme.ui_white),
        ("--ui-modal-background", theme.ui_modal_background),
        ("--ui-modal-foreground", theme.ui_modal_foreground),
        (
            "--ui-modal-header-background",
            theme.ui_modal_header_background,
        ),
        (
            "--ui-modal-header-foreground",
            theme.ui_modal_header_foreground,
        ),
        ("--ui-modal-overlay", theme.ui_modal_overlay),
        ("--ui-black-transparent", theme.ui_black_transparent),
        ("--text-primary", theme.text_primary),
        ("--text-primary-transparent", theme.text_primary_transparent),
        ("--input-background", theme.input_background),
        ("--popover-background", theme.popover_background),
        ("--shadow", theme.shadow),
        ("--looks-secondary", theme.looks_secondary),
        ("--looks-transparent", theme.looks_transparent),
        ("--looks-light-transparent", theme.looks_light_transparent),
        ("--stage-block-text", stage.text),
        ("--stage-block-motion", stage.motion.primary),
        ("--stage-block-looks", stage.looks.primary),
        ("--stage-block-sounds", stage.sounds.primary),
        ("--stage-block-control", stage.control.primary),
        ("--stage-block-event", stage.event.primary),
        ("--stage-block-sensing", stage.sensing.primary),
        ("--stage-block-pen", stage.pen.primary),
        ("--stage-block-operators", stage.operators.primary),
        ("--stage-block-data", stage.data.primary),
        ("--stage-block-data-lists", stage.data_lists.primary),
        ("--stage-block-more", stage.more.primary),
    ]
}

#[cfg(target_arch = "wasm32")]
mod web {

    use wasm_bindgen::{JsCast, closure::Closure};
    use web_sys::{Event, MediaQueryList, Storage};

    use super::*;

    const DARK_QUERY: &str = "(prefers-color-scheme: dark)";
    const HIGH_CONTRAST_QUERY: &str = "(prefers-contrast: more)";

    fn media(query: &str) -> Option<MediaQueryList> {
        web_sys::window()?.match_media(query).ok().flatten()
    }

    fn storage() -> Option<Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }

    impl Preferences {
        pub fn system() -> Self {
            Self::from_system(
                media(DARK_QUERY).is_some_and(|query| query.matches()),
                media(HIGH_CONTRAST_QUERY).is_some_and(|query| query.matches()),
            )
        }

        pub fn detect() -> Self {
            let saved = storage().and_then(|storage| storage.get_item(STORAGE_KEY).ok().flatten());
            Self::from_storage(saved.as_deref(), Self::system())
        }

        pub fn persist(self) {
            if let Some(storage) = storage() {
                let _ = match self.to_storage(Self::system()) {
                    Some(saved) => storage.set_item(STORAGE_KEY, &saved),
                    None => storage.remove_item(STORAGE_KEY),
                };
            }
        }
    }

    /// Keeps the browser's preference-change listeners alive until dropped.
    pub struct SystemPreferenceListener {
        queries: [MediaQueryList; 2],
        handler: Closure<dyn FnMut(Event)>,
    }

    impl SystemPreferenceListener {
        pub fn new(on_change: impl Fn(Preferences) + 'static) -> Option<Self> {
            let queries = [media(DARK_QUERY)?, media(HIGH_CONTRAST_QUERY)?];
            let handler =
                Closure::wrap(Box::new(move |_: Event| on_change(Preferences::detect()))
                    as Box<dyn FnMut(Event)>);
            let listener = Self { queries, handler };
            for query in &listener.queries {
                query
                    .add_event_listener_with_callback(
                        "change",
                        listener.handler.as_ref().unchecked_ref(),
                    )
                    .ok()?;
            }
            Some(listener)
        }
    }

    impl Drop for SystemPreferenceListener {
        fn drop(&mut self) {
            for query in &self.queries {
                let _ = query.remove_event_listener_with_callback(
                    "change",
                    self.handler.as_ref().unchecked_ref(),
                );
            }
        }
    }

    /// Reflect values from guiHelpers.js that the browser itself consumes.
    pub(crate) fn apply_document(theme: &Theme) {
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        let scheme = if theme.color_scheme == Mode::Dark {
            "dark"
        } else {
            "light"
        };
        if let Some(root) = document.document_element() {
            let _ = root.set_attribute("data-theme-mode", scheme);
            let _ = root.set_attribute("data-blocks-theme", blocks_theme_attr(theme.blocks));
            if let Some(root) = root.dyn_ref::<web_sys::HtmlElement>() {
                let style = root.style();
                let _ = style.set_property("color-scheme", scheme);
                for (name, value) in document_css_properties(theme) {
                    let _ = style.set_property(name, &css_color(value));
                }
            }
        }
        let Some(head) = document.head() else { return };
        let meta = head
            .query_selector("meta[name=theme-color]")
            .ok()
            .flatten()
            .or_else(|| {
                let meta = document.create_element("meta").ok()?;
                meta.set_attribute("name", "theme-color").ok()?;
                head.append_child(&meta).ok()?;
                Some(meta)
            });
        if let Some(meta) = meta {
            let [r, g, b, _] = theme.menu_bar_background.to_srgba_unmultiplied();
            let _ = meta.set_attribute("content", &format!("#{r:02x}{g:02x}{b:02x}"));
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::SystemPreferenceListener;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::apply_document;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_css_properties_export_gui_and_stage_block_tokens() {
        let light = Theme::new(Mode::Light, Accent::Blue, BlockTheme::Three);
        let props = document_css_properties(&light);
        let find = |name: &str| {
            props
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| css_color(*v))
                .unwrap_or_else(|| panic!("missing {name}"))
        };

        assert_eq!(find("--ui-primary"), "#e6f0ff");
        assert_eq!(find("--ui-secondary"), "#e9f1fc");
        assert_eq!(find("--ui-tertiary"), "#d9e3f2");
        assert_eq!(find("--ui-white"), "#ffffff");
        assert_eq!(find("--popover-background"), "#ffffff");
        assert_eq!(find("--looks-secondary"), "#4c97ff");
        assert_eq!(
            find("--looks-light-transparent"),
            css_color(light.looks_light_transparent)
        );
        assert!(find("--shadow").starts_with("rgba(0, 0, 0,"));
        assert_eq!(find("--stage-block-text"), "#ffffff");
        assert_eq!(find("--stage-block-motion"), "#4c97ff");
        assert_eq!(find("--stage-block-data-lists"), "#ff661a");
        assert_eq!(find("--stage-block-pen"), "#0fbd8c");

        let dark_hc = Theme::new(Mode::Dark, Accent::Red, BlockTheme::HighContrast);
        let dark_props = document_css_properties(&dark_hc);
        let find_dark = |name: &str| {
            dark_props
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| css_color(*v))
                .unwrap_or_else(|| panic!("missing {name}"))
        };
        assert_eq!(find_dark("--ui-primary"), "#111111");
        assert_eq!(find_dark("--popover-background"), "#1e1e1e");
        assert_eq!(find_dark("--stage-block-text"), "#000000");
        assert_eq!(find_dark("--stage-block-motion"), "#80b5ff");
        assert_eq!(blocks_theme_attr(dark_hc.blocks), "high-contrast");
    }
}
