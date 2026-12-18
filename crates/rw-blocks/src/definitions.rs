use std::{borrow::Cow, collections::BTreeMap, sync::LazyLock};

use egui::Color32;
use rw_theme::{Accent, Mode, Theme};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Arg {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub check: Value,
    pub text: Value,
    pub value: Value,
    pub colour: Value,
    pub options: Value,
    pub dynamic_menu: String,
    pub src: String,
    #[serde(alias = "flip_rtl")]
    pub flip_rtl: bool,
    pub width: f32,
    pub height: f32,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub precision: Option<f64>,
    pub variable_types: Vec<Value>,
    pub variable: String,
    pub matrix: String,
}

pub(crate) const CALLBACK_OPTION_VALUE: &str = "\0callback";

impl Arg {
    pub fn choices(&self) -> Vec<(String, String)> {
        self.options
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                let pair = option.as_array()?;
                let label = message(pair.first()?.as_str()?).into_owned();
                let value = match pair.get(1) {
                    Some(Value::Null) => CALLBACK_OPTION_VALUE.to_owned(),
                    Some(v) => value_text(v),
                    None => String::new(),
                };
                Some((label, value))
            })
            .collect()
    }

    pub fn default_value(&self) -> String {
        if self.kind == "field_matrix" {
            return if self.matrix.is_empty() {
                "0000000000000000000000000".into()
            } else {
                self.matrix.clone()
            };
        }
        for value in [&self.value, &self.text, &self.colour] {
            if !value.is_null() {
                return message(&value_text(value)).into_owned();
            }
        }
        self.choices()
            .into_iter()
            .find(|(_, v)| v != CALLBACK_OPTION_VALUE)
            .map(|(_, v)| v)
            .unwrap_or_else(|| message(&self.variable).into_owned())
    }
}

pub(crate) fn value_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shape {
    #[default]
    Stack,
    Hat,
    Cap,
    Round,
    Boolean,
    Square,
}

impl Shape {
    pub fn previous(self) -> bool {
        matches!(self, Self::Stack | Self::Cap)
    }

    pub fn next(self) -> bool {
        matches!(self, Self::Stack | Self::Hat)
    }

    pub fn reporter(self) -> bool {
        matches!(self, Self::Round | Self::Boolean | Self::Square)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RowAlign {
    #[default]
    Left,
    Centre,
    Right,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Definition {
    pub rows: Vec<(String, Vec<Arg>, RowAlign)>,
    pub category: String,
    pub colors: [String; 3],
    pub shape: Shape,
    pub output: Value,
    pub extension: bool,
    pub checkbox: bool,
    runtime_extension: bool,
    default_extension_colors: bool,
}

impl Definition {
    fn from_json(value: &Value) -> Self {
        let mut rows = Vec::new();
        for i in 0.. {
            let Some(message) = value[format!("message{i}")].as_str() else {
                break;
            };
            let args =
                serde_json::from_value(value[format!("args{i}")].clone()).unwrap_or_default();
            let align = match value[format!("lastDummyAlign{i}")].as_str() {
                Some("RIGHT") => RowAlign::Right,
                Some("CENTRE") => RowAlign::Centre,
                _ => RowAlign::Left,
            };
            rows.push((message.to_owned(), args, align));
        }
        let extensions: Vec<_> = value["extensions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let colors = ["colour", "colourSecondary", "colourTertiary"]
            .map(|key| value[key].as_str().unwrap_or_default().to_owned());
        let category = extensions
            .iter()
            .find_map(|ext| ext.strip_prefix("colours_"))
            .or_else(|| {
                colors[0]
                    .strip_prefix('$')
                    .and_then(|color| color.split_once('.').map(|(key, _)| key))
            })
            .or_else(|| value["category"].as_str())
            .unwrap_or("more")
            .to_owned();
        let has_output = value.get("output").is_some() && value["output"] != false
            || extensions.iter().any(|name| name.starts_with("output_"));
        let shape = if has_output {
            match value["outputShape"].as_u64() {
                Some(1) => Shape::Boolean,
                Some(3) => Shape::Square,
                _ if extensions.contains(&"output_boolean") || value["output"] == "Boolean" => {
                    Shape::Boolean
                }
                _ => Shape::Round,
            }
        } else if extensions.contains(&"shape_hat")
            || value.get("nextStatement").is_some() && value.get("previousStatement").is_none()
        {
            Shape::Hat
        } else if extensions.contains(&"shape_end")
            || value.get("previousStatement").is_some() && value.get("nextStatement").is_none()
        {
            Shape::Cap
        } else {
            Shape::Stack
        };
        Self {
            rows,
            category,
            colors,
            shape,
            output: if value.get("output").is_some() {
                value["output"].clone()
            } else if extensions.contains(&"output_number") {
                Value::from("Number")
            } else if extensions.contains(&"output_string") {
                Value::from("String")
            } else if shape == Shape::Boolean {
                Value::from("Boolean")
            } else {
                Value::Null
            },
            extension: extensions.contains(&"scratch_extension"),
            checkbox: value["checkboxInFlyout"] == true,
            runtime_extension: false,
            default_extension_colors: extensions.contains(&"default_extension_colors"),
        }
    }
}

static BUILTINS: LazyLock<BTreeMap<String, Definition>> = LazyLock::new(|| {
    let raw: BTreeMap<String, Value> =
        serde_json::from_str(include_str!("../data/definitions.json"))
            .expect("checked-in block definitions must be valid JSON");
    raw.into_iter()
        .map(|(id, json)| (id, Definition::from_json(&json)))
        .collect()
});

pub(crate) type Definitions = BTreeMap<String, Definition>;

pub(crate) fn definition<'a>(extensions: &'a Definitions, opcode: &str) -> Option<&'a Definition> {
    extensions.get(opcode).or_else(|| BUILTINS.get(opcode))
}

pub(crate) fn load_extensions(json: &str) -> Option<Definitions> {
    let values = serde_json::from_str::<Vec<Value>>(json).ok()?;
    Some(
        values
            .into_iter()
            .filter_map(|value| {
                let value = if let Value::String(s) = value {
                    serde_json::from_str(&s).ok()?
                } else {
                    value
                };
                let id = value["type"].as_str()?.to_owned();
                let mut def = Definition::from_json(&value);
                def.runtime_extension = true;
                Some((id, def))
            })
            .collect(),
    )
}

pub(crate) fn category_definitions(json: &str) -> Option<Definitions> {
    let value: Value = serde_json::from_str(json).ok()?;
    let mut definitions = Definitions::new();
    let cat_colors = [
        value["color1"]
            .as_str()
            .or_else(|| value["colour"].as_str()),
        value["color2"]
            .as_str()
            .or_else(|| value["secondaryColour"].as_str()),
        value["color3"]
            .as_str()
            .or_else(|| value["tertiaryColour"].as_str()),
    ];
    let menus_and_blocks = ["menus", "blocks"].into_iter().flat_map(|key| {
        value[key]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| &item["json"])
    });
    let fields = value["customFieldTypes"]
        .as_object()
        .into_iter()
        .flat_map(|fields| {
            fields
                .values()
                .map(|field| &field["scratchBlocksDefinition"]["json"])
        });
    for definition in menus_and_blocks.chain(fields) {
        if let Some(id) = definition["type"].as_str() {
            let mut def = Definition::from_json(definition);
            def.runtime_extension = true;
            if parse_color(&def.colors[0]).is_none()
                && !def.colors[0].starts_with('$')
                && let Some(c1) = cat_colors[0].filter(|s| parse_color(s).is_some())
            {
                def.colors[0] = c1.to_owned();
                if parse_color(&def.colors[1]).is_none()
                    && let Some(c2) = cat_colors[1].filter(|s| parse_color(s).is_some())
                {
                    def.colors[1] = c2.to_owned();
                }
                if parse_color(&def.colors[2]).is_none()
                    && let Some(c3) = cat_colors[2].filter(|s| parse_color(s).is_some())
                {
                    def.colors[2] = c3.to_owned();
                }
            }
            definitions.insert(id.to_owned(), def);
        }
    }
    Some(definitions)
}

static MESSAGES: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/messages.json")).expect("valid block messages")
});

fn canonical_block_msg_key(id: &str) -> &str {
    match id {
        "COMMENT_TEXT" => "WORKSPACE_COMMENT_DEFAULT_TEXT",
        "PROCEDURES_EDIT" => "EDIT_PROCEDURE",
        _ => id,
    }
}

pub(crate) fn block_msg_or<'a>(id: &str, fallback: &'a str) -> Cow<'a, str> {
    let translated = rw_i18n::block_msg(id);
    if !translated.is_empty() {
        return Cow::Borrowed(translated);
    }
    let canonical = canonical_block_msg_key(id);
    if canonical != id {
        let translated = rw_i18n::block_msg(canonical);
        if !translated.is_empty() {
            return Cow::Borrowed(translated);
        }
    }
    if let Some(en) = MESSAGES.get(id).or_else(|| MESSAGES.get(canonical))
        && !en.is_empty()
    {
        return Cow::Borrowed(en.as_str());
    }
    Cow::Borrowed(fallback)
}

pub(crate) fn message(text: &str) -> Cow<'_, str> {
    if !text.contains("%{BKY_") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("%{BKY_") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 6..];
        if let Some(end) = after.find('}') {
            let key = &after[..end];
            let canonical = canonical_block_msg_key(key);
            let translated = {
                let direct = rw_i18n::block_msg(key);
                if !direct.is_empty() {
                    direct
                } else if canonical != key {
                    rw_i18n::block_msg(canonical)
                } else {
                    ""
                }
            };
            if !translated.is_empty() {
                out.push_str(translated);
            } else if let Some(en) = MESSAGES.get(key).or_else(|| MESSAGES.get(canonical)) {
                out.push_str(en);
            } else {
                out.push_str(&rest[start..start + 6 + end + 1]);
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

static PALETTES: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/palettes.json")).expect("valid block palettes")
});

#[derive(Clone, Copy)]
pub(crate) struct Palette(&'static Value, bool);

impl Palette {
    pub fn new(theme: &Theme, dark_blocks: bool, high_contrast: bool) -> Self {
        let mode = if theme.mode == Mode::Dark {
            "dark"
        } else {
            "light"
        };
        let accent = match theme.accent {
            Accent::Red => "red",
            Accent::Purple => "purple",
            Accent::Blue => "blue",
            Accent::Rainbow => "rainbow",
        };
        let blocks = if high_contrast {
            "high-contrast"
        } else if dark_blocks {
            "dark"
        } else {
            "three"
        };
        Self(
            &PALETTES[format!("{mode}-{accent}-{blocks}")],
            blocks == "dark",
        )
    }

    pub fn get(self, key: &str) -> Color32 {
        self.0[key]
            .as_str()
            .and_then(parse_color)
            .unwrap_or(Color32::TRANSPARENT)
    }

    /// 本家と比べるときに、同じ色を渡すための元データ。
    pub(crate) fn json(self) -> &'static Value {
        self.0
    }

    /// 配置の作り置き可否を分けるためのパレットの指紋。
    pub(crate) fn palette_key(self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = rustc_hash::FxHasher::default();
        self.0.to_string().hash(&mut hasher);
        self.1.hash(&mut hasher);
        hasher.finish()
    }

    pub fn insertion_marker(self) -> Color32 {
        // scratch-blocks/core/block.js:681-685, core/colours.js:108-109.
        // GUI mode and block style resolve through scratch-gui/src/lib/themes/index.js:116-122.
        let opacity = self.0["insertionMarkerOpacity"].as_f64().unwrap_or(0.2);
        let [r, g, b, _] = self.get("insertionMarker").to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(r, g, b, (opacity * f64::from(u8::MAX)).round() as u8)
    }

    pub fn drag_shadow_alpha(self) -> u8 {
        // scratch-gui lib/themes/blocks/three.js:90 and high-contrast.js:93
        let opacity = self.0["dragShadowOpacity"].as_f64().unwrap_or(0.6);
        (opacity * f64::from(u8::MAX)).round() as u8
    }

    pub fn category(self, category: &str) -> [Color32; 3] {
        let category = match category {
            "sound" => "sounds",
            "events" => "event",
            "variables" => "data",
            // data-category-tweaks-v2/userscript.js:168-170 (id `lists`,
            // colour `Colours.data_lists.primary`, secondaryColour `.tertiary`).
            "lists" => "data_lists",
            "procedures" | "myBlocks" => "more",
            other => other,
        };
        ["primary", "secondary", "tertiary"].map(|key| {
            self.0[category][key]
                .as_str()
                .and_then(parse_color)
                .or_else(|| self.0["pen"][key].as_str().and_then(parse_color))
                .unwrap_or(Color32::GRAY)
        })
    }

    pub fn extension_category(self, primary: Option<Color32>) -> Option<[Color32; 2]> {
        let primary = primary.filter(|_| self.1)?;
        // scratch-gui/src/lib/themes/blockHelpers.js:21,44-51
        if primary == Color32::from_rgb(0x0f, 0xbd, 0x8c) {
            let [primary, _, tertiary] = self.category("pen");
            Some([primary, tertiary])
        } else {
            Some([dark_extension_primary(primary), primary])
        }
    }

    pub fn block(self, definition: &Definition) -> [Color32; 3] {
        // scratch-gui/src/lib/themes/blockHelpers.js:96-120 applies the theme
        // to extension definitions, including the menus and custom fields.
        if self.1 && definition.runtime_extension {
            let pen = self.category("pen");
            if definition.default_extension_colors {
                return pen;
            }
            if let Some(primary) = parse_color(&definition.colors[0]) {
                return [dark_extension_primary(primary), pen[1], primary];
            }
        }
        let mut colors = self.category(&definition.category);
        let mut resolved = [None; 3];
        let mut explicit_literal_primary = false;
        for (i, token) in definition.colors.iter().enumerate() {
            if let Some(key) = token.strip_prefix('$') {
                if let Some((category, subkey)) = key.split_once('.') {
                    resolved[i] = self.0[category][subkey].as_str().and_then(parse_color);
                } else {
                    resolved[i] = self.0[key].as_str().and_then(parse_color);
                }
            } else if let Some(color) = parse_color(token) {
                resolved[i] = Some(color);
                if i == 0 {
                    explicit_literal_primary = true;
                }
            }
        }
        if explicit_literal_primary && let Some(primary) = resolved[0] {
            // Match `scratch-blocks/core/block.js:872-883` (`goog.color.darken` by 10% / 20%)
            // when a custom extension specifies only `color1` without `color2`/`color3`.
            colors[0] = primary;
            colors[1] = resolved[1].unwrap_or_else(|| darken(primary, 0.1));
            colors[2] = resolved[2].unwrap_or_else(|| darken(primary, 0.2));
        } else {
            for (slot, color) in colors.iter_mut().zip(resolved) {
                if let Some(color) = color {
                    *slot = color;
                }
            }
        }
        if definition.category == "textfield" {
            colors.fill(self.get("textField"));
        }
        colors
    }
}

fn dark_extension_primary(primary: Color32) -> Color32 {
    // scratch-gui/src/lib/themes/blocks/dark.js:84-94 reduces the HSV value
    // by 70 percentage points with a minimum of 20%. Scaling each RGB
    // channel by the same factor preserves hue and saturation.
    let [r, g, b, _] = primary.to_srgba_unmultiplied();
    let max = f64::from(r.max(g).max(b));
    if max == 0.0 {
        return Color32::from_gray(51);
    }
    let factor = (max - 0.7 * 255.0).max(0.2 * 255.0) / max;
    // tw-color-utils.js:45-47 truncates channels when packing RGB into hex.
    let channel = |c| (f64::from(c) * factor) as u8;
    Color32::from_rgb(channel(r), channel(g), channel(b))
}

/// Match `goog.color.darken(rgb, factor)` used by `scratch-blocks/core/block.js:876,882`.
#[doc(hidden)]
pub fn darken(color: Color32, factor: f32) -> Color32 {
    let scale = (1.0 - factor).clamp(0.0, 1.0);
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(
        (r as f32 * scale).round().clamp(0.0, 255.0) as u8,
        (g as f32 * scale).round().clamp(0.0, 255.0) as u8,
        (b as f32 * scale).round().clamp(0.0, 255.0) as u8,
        a,
    )
}

#[doc(hidden)]
pub fn parse_color(value: &str) -> Option<Color32> {
    if let Some(rgb) = value.strip_prefix('#') {
        // Hex digits only: `u8::from_str_radix` would also take a leading `+`, and slicing
        // `#+1+2+3` in pairs silently turned `+1` into `1`.
        if !rgb.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let component = |i| u8::from_str_radix(rgb.get(i..i + 2)?, 16).ok();
        // `#abc` (one digit per channel) and `#aabbcc` / `#aabbccdd`
        // (`scratch-blocks/core/field_colour.js:138-149`, `scratch-vm` `field_colour` values).
        if rgb.len() == 3 {
            let hex = u16::from_str_radix(rgb, 16).ok()?;
            return Some(Color32::from_rgb(
                ((hex >> 8) as u8) * 17,
                ((hex >> 4) as u8 & 15) * 17,
                (hex as u8 & 15) * 17,
            ));
        }
        if !matches!(rgb.len(), 6 | 8) {
            return None;
        }
        return Some(Color32::from_rgba_unmultiplied(
            component(0)?,
            component(2)?,
            component(4)?,
            component(6).unwrap_or(255),
        ));
    }
    if let Some(numbers) = value
        .strip_prefix("rgba(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let values: Vec<_> = numbers
            .split(',')
            .filter_map(|s| s.trim().parse::<f32>().ok())
            .collect();
        if let [r, g, b, a] = values.as_slice() {
            // `css.js` writes `rgba()` with 0–255 channels and a 0–1 alpha; `as u8` saturates
            // (Rust float→int casts clamp), so a hostile value cannot wrap.
            return Some(Color32::from_rgba_unmultiplied(
                *r as u8,
                *g as u8,
                *b as u8,
                (*a * 255.0).round() as u8,
            ));
        }
    }
    match value {
        "white" => Some(Color32::WHITE),
        "black" => Some(Color32::BLACK),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_snapshot_preserves_menu_shape_value_and_localized_label() {
        // scratch-vm runtime.js:_buildMenuForScratchBlocks emits these definitions.
        let definitions = load_extensions(
            r##"[
                {"type":"pen_menu_colorParam","message0":"%1","output":"String","outputShape":2,
                 "colour":"#0FBD8C","colourSecondary":"#0DA57A","colourTertiary":"#0B8E69",
                 "args0":[{"type":"field_dropdown","name":"colorParam","options":[["色","color"]]}]},
                {"type":"example_menu_fixed","message0":"%1","output":"String","outputShape":3,
                 "args0":[{"type":"field_dropdown","name":"fixed","options":[["one",1]]}]}
            ]"##,
        ).unwrap();
        let menu = &definitions["pen_menu_colorParam"];
        assert_eq!(menu.shape, Shape::Round);
        let field = &menu.rows[0].1[0];
        assert_eq!(field.kind, "field_dropdown");
        assert_eq!(field.default_value(), "color");
        assert_eq!(field.choices(), vec![("色".into(), "color".into())]);
        assert_eq!(definitions["example_menu_fixed"].shape, Shape::Square);
        assert_eq!(
            definitions["example_menu_fixed"].rows[0].1[0].default_value(),
            "1"
        );
        let palette = Palette::new(&Theme::default(), true, false);
        let [_, fill, _] = palette.block(menu);
        assert_eq!(fill, palette.category("pen")[1]);
    }

    #[test]
    fn parse_color_rejects_non_hex_spellings() {
        // `scratch-blocks/core/block.js:853-858` only accepts `#` + 6 or 8 hex digits (and
        // `field_colour.js:138-149` the collapsed `#rgb` form); `u8::from_str_radix` used to let
        // `#+1+2+3`, `#+12` and `#1234567890` through as colours.
        for not_a_colour in [
            "#+1+2+3",
            "#+12",
            "#1234567890",
            "#12345",
            "#1234567",
            "# 12345",
            "#-1-2-3",
            "#",
            "#gghhiijj",
            "red",
            "white ",
            "rgba(1,2,3)",
            "rgba(1,2,3,4,5)",
            "-12 34 56",
        ] {
            assert!(
                parse_color(not_a_colour).is_none(),
                "{not_a_colour:?} must not parse as a colour"
            );
        }
        for colour in ["#abc", "#aabbcc", "#aabbccdd", "#FFFFFF", "white", "black"] {
            assert!(
                parse_color(colour).is_some(),
                "{colour:?} must parse as a colour"
            );
        }
    }

    #[test]
    fn color1_only_extension_auto_darkens_secondary_and_tertiary() {
        let palette = Palette::new(&Theme::default(), false, false);
        let category_json = serde_json::json!({
            "id": "color1only",
            "color1": "#FF6B00",
            "blocks": [{
                "json": {
                    "type": "color1only_do",
                    "message0": "do %1",
                    "args0": [{"type": "input_value", "name": "M"}],
                    "colour": "#FF6B00",
                    "extensions": ["scratch_extension"]
                }
            }],
            "menus": [{
                "json": {
                    "type": "color1only_menu_m",
                    "message0": "%1",
                    "args0": [{"type": "field_dropdown", "name": "m", "options": [["a", "a"]]}],
                    "colour": "#FF6B00",
                    "output": "String"
                }
            }]
        })
        .to_string();

        let defs = category_definitions(&category_json).expect("valid category json");
        let block_colors = palette.block(&defs["color1only_do"]);
        let menu_colors = palette.block(&defs["color1only_menu_m"]);

        let primary = Color32::from_rgb(0xFF, 0x6B, 0x00);
        let expected_secondary = darken(primary, 0.1);
        let expected_tertiary = darken(primary, 0.2);

        assert_eq!(
            block_colors,
            [primary, expected_secondary, expected_tertiary]
        );
        assert_eq!(
            menu_colors,
            [primary, expected_secondary, expected_tertiary]
        );
        // Must NOT leak Pen teal (#0B8E69) or My Blocks hot-pink (#FF4D6A).
        assert_ne!(block_colors[2], Color32::from_rgb(0x0B, 0x8E, 0x69));
        assert_ne!(menu_colors[1], Color32::from_rgb(0xFF, 0x4D, 0x6A));
    }
}
