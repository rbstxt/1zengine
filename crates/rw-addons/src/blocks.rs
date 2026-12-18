//! Tools shared by the block workspace, flyout and procedure editor.

use std::collections::BTreeSet;

use egui::{
    Color32, Context, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Shadow, Stroke,
    StrokeKind, TextEdit, Ui, pos2, vec2,
};
use rw_theme::{
    Mode, TextInput, Theme,
    blocks::BlockTheme,
    text::{self, Overflow, TextStyle, Weight},
};
use serde_json::json;

use crate::{Addons, SettingsStore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Block { target: String, block: String },
    Costume { target: String, index: usize },
    Sound { target: String, index: usize },
    Sprite { target: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindKind {
    Event,
    Define,
    Variable,
    List,
    Broadcast,
    Block,
    Costume,
    Sound,
    Sprite,
}

#[derive(Clone, Copy, Debug)]
struct FindRowColors {
    text: Color32,
    hover_bg: Color32,
    hover_text: Color32,
}

impl FindKind {
    fn category_key(self) -> &'static str {
        match self {
            Self::Event | Self::Broadcast => "events",
            Self::Define => "more",
            Self::Variable => "data",
            Self::List => "data_lists",
            Self::Block | Self::Sprite => "motion",
            Self::Costume => "looks",
            Self::Sound => "sounds",
        }
    }

    fn row_colors(
        self,
        is_green_flag: bool,
        settings: &SettingsStore,
        theme: &Theme,
    ) -> FindRowColors {
        // `.sa-find-flag` from find-bar/userstyle.css
        if is_green_flag {
            let green = Color32::from_rgb(0x4C, 0xBF, 0x56);
            return FindRowColors {
                text: green,
                hover_bg: green,
                hover_text: Color32::WHITE,
            };
        }

        let dark_gui = theme.color_scheme == Mode::Dark;
        if let Some(bc) = settings.block_colors(self.category_key(), None) {
            let mode = settings.string_setting("editor-theme3", "text");
            return match mode {
                "colorOnWhite" | "colorOnBlack" => FindRowColors {
                    text: bc.tertiary,
                    hover_bg: bc.tertiary,
                    hover_text: Color32::WHITE,
                },
                "black" => FindRowColors {
                    text: if dark_gui { bc.primary } else { bc.tertiary },
                    hover_bg: bc.primary,
                    hover_text: Color32::BLACK,
                },
                _ => FindRowColors {
                    text: bc.primary,
                    hover_bg: bc.primary,
                    hover_text: Color32::WHITE,
                },
            };
        }

        let palette = theme.block_palette();
        let cat = match self {
            Self::Event | Self::Broadcast => palette.event,
            Self::Define => palette.more,
            Self::Variable => palette.data,
            Self::List => palette.data_lists,
            Self::Block | Self::Sprite => palette.motion,
            Self::Costume => palette.looks,
            Self::Sound => palette.sounds,
        };
        match theme.blocks {
            BlockTheme::Dark => FindRowColors {
                text: cat.tertiary,
                hover_bg: cat.tertiary,
                hover_text: Color32::WHITE,
            },
            BlockTheme::HighContrast => FindRowColors {
                text: if dark_gui { cat.primary } else { cat.tertiary },
                hover_bg: cat.primary,
                hover_text: Color32::BLACK,
            },
            BlockTheme::Three | BlockTheme::Custom => FindRowColors {
                text: cat.primary,
                hover_bg: cat.primary,
                hover_text: Color32::WHITE,
            },
        }
    }
}

pub struct FindItem {
    pub label: String,
    pub detail: String,
    pub kind: FindKind,
    pub location: Location,
    pub instances: Vec<Location>,
}

#[derive(Clone, Debug)]
pub enum ChoicePart {
    Literal(String),
    Input {
        name: String,
        default: String,
        options: Vec<String>,
    },
}

pub struct BlockChoice {
    pub preview_height: f32,
    pub label: String,
    pub opcode: String,
    pub category: String,
    pub parts: Vec<ChoicePart>,
    pub aliases: Vec<String>,
}

/// The workspace resolves a selected location after setting the editing target
/// and receiving the resulting workspace update.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertBlock {
    pub opcode: String,
    pub screen_position: Pos2,
    pub args: Vec<(String, String)>,
}

struct FindCarousel {
    kind: FindKind,
    label: String,
    instances: Vec<Location>,
    index: usize,
}

/// One fully laid-out dropdown row, rebuilt only when its inputs change.
///
/// `find-bar/userscript.js:85-115` keeps the row `<li>`s and only re-runs the highlight pass
/// when the query text actually changes (`prevValue`); egui redraws every frame, so the
/// equivalent work here — formatting each item's label, filtering, sorting and measuring the
/// label — is memoized in [`FindCache`] instead of running 60 times a second.
struct FindRow {
    /// Index into the `FindItem` slice the cache was built from.
    item: usize,
    display: String,
    /// Lower-cased `display`, precomputed for the sort key and the highlight lookup.
    lower: String,
    is_green_flag: bool,
}

/// One row's laid-out label plus the query highlight spans, measured once per visible width.
#[derive(Clone)]
struct FindRowText {
    layout: rw_theme::text::TextLayout,
    /// `(prefix bytes, match bytes, prefix width, match width)` inside the laid-out text.
    highlight: Option<(usize, usize, f32, f32)>,
}

/// Everything [`FindRow`]s depend on. Equality means the visible list cannot have changed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FindCacheKey {
    /// The row source: the active target, the tab and the workspace contents.
    source: u64,
    /// `find-bar/userscript.js:87` lower-cases the query before filtering.
    query: String,
    /// Message-table revision, so a runtime language switch relabels every row.
    translations: usize,
    /// The focus filter a modified click installed (`find-bar/userscript.js:174-206`).
    focus: Option<FindFocus>,
}

/// Memoized dropdown rows, cleared whenever [`FindCacheKey`] changes.
#[derive(Default)]
struct FindCache {
    key: Option<FindCacheKey>,
    /// Every row in `BlockItem` order, with its formatted label.
    rows: Vec<FindRow>,
    /// Indices into `rows` that pass the current query/focus filter, in display order.
    visible: Vec<usize>,
    /// Laid-out labels keyed by `(row index, visible text width bits)`.
    layouts: std::collections::HashMap<(usize, u32), FindRowText>,
    /// `(slice pointer, length)` of the `FindItem` list `rows` was built from. `rw-blocks`
    /// hands out one shared `Rc<Vec<FindItem>>` until the project changes, so an unchanged
    /// pointer means the item list is identical and `find_source_key` can be skipped.
    source_ptr: (usize, usize),
}

/// Identifies the list a `Vec<FindItem>` represents without hashing every field.
///
/// `Editor::find_items` (`rw-blocks/src/addon_hooks.rs`) emits the items in a deterministic order
/// for a given target/tab/workspace, so this key only has to change when those do.
fn find_source_key(items: &[FindItem]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    items.len().hash(&mut hasher);
    for item in items {
        item.kind.hash(&mut hasher);
        item.label.hash(&mut hasher);
        item.detail.hash(&mut hasher);
        item.instances.len().hash(&mut hasher);
        // Component kinds, counts and names are already folded through `label`/`detail`; the
        // first instance only needs to distinguish targets and block positions cheaply.
        if let Some(Location::Block { target, .. } | Location::Costume { target, .. }
            | Location::Sound { target, .. } | Location::Sprite { target }) =
            item.instances.first()
        {
            target.hash(&mut hasher);
        }
    }
    hasher.finish()
}

#[derive(Default)]
pub struct BlockAddons {
    find_query: String,
    show_find_results: bool,
    find_was_focused: bool,
    focus_find: bool,
    select_all_find: bool,
    pending_escape_stage: u8,
    selected_find: Option<usize>,
    carousel: Option<FindCarousel>,
    history: Vec<Location>,
    history_index: usize,
    insert: Option<InsertPopup>,
    insert_gen: u64,
    generation: u32,
    /// Memoized dropdown rows (see [`FindCache`]).
    find_cache: FindCache,
    /// The block or variable id a modified click asked Find Bar to focus.
    ///
    /// `find-bar/userscript.js:748-824` calls `findBar.showDropDown(id)`; the dropdown then hides
    /// every row whose id does not match and selects the matching one (`:174-206`).
    focus_request: Option<FindFocus>,
}

/// The id Find Bar is asked to reveal after a Shift/middle click on the canvas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindFocus {
    /// A `procedures_definition`, `procedures_call` or broadcast block id.
    Block(String),
    /// The variable/list id from `block.getVars()[0]`.
    Variable(String),
}

fn find_input_id() -> Id {
    Id::unique("addon-find")
}

struct InsertPopup {
    position: Pos2,
    query: String,
    selected: usize,
    autofocus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Workspace {
        has_clipboard: bool,
    },
    Block {
        is_shadow: bool,
        at_root: bool,
        is_reporter: bool,
    },
    Broadcast {
        has_variables: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockAction {
    Paste,
    CleanUpPlus,
    MakeSpace,
    CopyAll,
    CopyBlock,
    CutBlock,
    CopyReporter,
    ExportAllSvg,
    ExportAllPng,
    ExportSelectedSvg,
    ExportSelectedPng,
    RenameMessage,
}

impl BlockAction {
    pub fn label(self) -> &'static str {
        // Scratch Addons addons/editor-devtools/DevTools.js:60,88,104,112 (text: this.m("…")),
        // addons-l10n/en.json `editor-devtools/*`; blocks2image and rename-broadcasts use the
        // same `msg()` lookup.
        match self {
            Self::Paste => rw_i18n::addon_msg_or("editor-devtools/paste", "Paste"),
            Self::CleanUpPlus => {
                rw_i18n::addon_msg_or("editor-devtools/clean-plus", "Clean up Blocks +")
            }
            Self::MakeSpace => rw_i18n::addon_msg_or("editor-devtools/make-space", "Make Space"),
            Self::CopyAll => rw_i18n::addon_msg_or("editor-devtools/copy-all", "Copy All"),
            Self::CopyBlock => rw_i18n::addon_msg_or("editor-devtools/copy-block", "Copy Block"),
            Self::CutBlock => rw_i18n::addon_msg_or("editor-devtools/cut-block", "Cut Block"),
            Self::CopyReporter => rw_i18n::addon_msg_or("copy-reporter/copy-value", "Copy value"),
            Self::ExportAllSvg => {
                rw_i18n::addon_msg_or("blocks2image/export_all_to_SVG", "Export all as SVG")
            }
            Self::ExportAllPng => {
                rw_i18n::addon_msg_or("blocks2image/export_all_to_PNG", "Export all as PNG")
            }
            Self::ExportSelectedSvg => rw_i18n::addon_msg_or(
                "blocks2image/export_selected_to_SVG",
                "Export block as SVG",
            ),
            Self::ExportSelectedPng => rw_i18n::addon_msg_or(
                "blocks2image/export_selected_to_PNG",
                "Export block as PNG",
            ),
            Self::RenameMessage => {
                rw_i18n::addon_msg_or("rename-broadcasts/RENAME_BROADCAST", "Rename message")
            }
        }
    }
}

pub fn copy_icon() -> egui::Image<'static> {
    egui::Image::from_bytes(
        "bytes://addon-icons/copy.svg",
        include_bytes!("../assets/icons/copy.svg").as_slice(),
    )
}

pub fn copy_text_to_clipboard(ctx: &Context, text: &str) {
    let platform = crate::platform::Platform::new();
    if !platform.copy_text(text) {
        ctx.copy_text(text.to_owned());
    }
}

/// The browser's blocking `window.confirm()` that scratch-blocks uses for its destructive
/// prompts (`scratch-blocks/core/blockly.js:383-385`). `None` on a host without one, where the
/// caller draws its own dialog instead.
pub fn confirm(message: &str) -> Option<bool> {
    crate::platform::Platform::new().confirm(message)
}

pub fn download_blocks_image(svg: &str, png: bool) -> bool {
    crate::platform::Platform::new()
        .invoke("exportBlocksImage", &json!({ "svg": svg, "png": png }))
        .is_some()
}

/// Ask the JS host to move a variable between scopes. Returns the host status
/// (`"ok"`, `"noop"`, or a `swap-local-global` rejection such as `"cant-convert-conflict"`), or
/// `None` when the host did not answer.
pub fn convert_variable_in_vm(
    target_id: Option<&str>,
    var_id: &str,
    name: &str,
    kind: &str,
    is_local: bool,
    is_cloud: bool,
) -> Option<String> {
    crate::platform::Platform::new()
        .invoke(
            "convertVariable",
            &json!({
                "targetId": target_id,
                "id": var_id,
                "name": name,
                "type": kind,
                "isLocal": is_local,
                "isCloud": is_cloud,
            }),
        )
        .and_then(|v| v.as_str().map(str::to_owned))
}

/// The localized `swap-local-global` alert for a rejected host status
/// (`swap-local-global/userscript.js:143-188`), or `None` for `"ok"`/`"noop"`.
pub fn convert_variable_error(status: &str) -> Option<String> {
    let key = match status {
        "cant-convert-cloud" => "swap-local-global/cant-convert-cloud",
        "cant-convert-stage" => "swap-local-global/cant-convert-stage",
        "cant-convert-to-local" => "swap-local-global/cant-convert-to-local",
        "cant-convert-used-elsewhere" => "swap-local-global/cant-convert-used-elsewhere",
        "cant-convert-conflict" => "swap-local-global/cant-convert-conflict",
        _ => return None,
    };
    // The l10n strings use `{sprites}` / `{sprite}`; without the sprite list the generic text is
    // still shown. `crates/rw-blocks` fills the names when it knows them.
    Some(rw_i18n::addon_msg_or(key, status).to_owned())
}

#[derive(Clone, Copy)]
pub struct DragGesture {
    pub modifiers: Modifiers,
    pub flyout: bool,
    pub context_menu_duplicate: bool,
    pub already_duplicating: bool,
    pub procedure_definition: bool,
    pub has_parent: bool,
    pub shadow: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragBehavior {
    pub duplicate: bool,
    pub single_block: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Zoom {
    pub min: f32,
    pub max: f32,
    pub start: f32,
    pub speed_multiplier: f32,
    pub autohide: bool,
    pub speed_secs: f32,
}

pub struct Procedure<'a> {
    pub code: &'a str,
    pub block_id: &'a str,
}

impl Addons {
    pub fn blocks(&mut self) -> (&SettingsStore, &mut BlockAddons) {
        (&self.active, &mut self.blocks)
    }

    pub fn rename_broadcast(&self, id: &str, name: &str) -> Option<u64> {
        if !self.active.enabled("rename-broadcasts") {
            return None;
        }
        self.invoke("renameBroadcast", &json!({ "id": id, "name": name }))?
            .as_u64()
    }

    pub fn set_broadcast_redo(&self, token: u64, redo: bool) -> bool {
        self.invoke("setBroadcastRedo", &json!({ "token": token, "redo": redo }))
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    }
}

impl SettingsStore {
    pub fn rename_broadcast_in_vm(&self, id: &str, name: &str) -> Option<u64> {
        if !self.enabled("rename-broadcasts") {
            return None;
        }
        crate::platform::Platform::new()
            .invoke("renameBroadcast", &json!({ "id": id, "name": name }))?
            .as_u64()
    }

    pub fn cat_blocks(&self) -> Option<bool> {
        self.enabled("cat-blocks")
            .then(|| self.bool_setting("cat-blocks", "watch"))
    }

    pub fn play_editor_sound(&self, kind: &str) {
        if self.enabled("editor-sounds") {
            let _ = crate::platform::Platform::new()
                .invoke("playBlockSound", &json!({ "kind": kind }));
        }
    }

    /// The addon items appended to a block/workspace context menu, in the order
    /// scratch-gui's `createBlockContextMenu` callbacks produce.
    ///
    /// `addons/api.js:170,553-555` runs the callbacks in `CONTEXT_MENU_ORDER`
    /// (`editor-devtools`, `block-switching`, `blocks2image`, `swap-local-global`)
    /// and the sort is descending, so `blocks2image` runs before `editor-devtools`.
    /// Its items go *before* devtools' `_isDevtoolsFirstItem` entry
    /// (`blocks2image/userscript.js:44,80`), i.e. export first, then paste/make
    /// space/copy/cut.
    pub fn block_menu(&self, menu: Menu) -> Vec<BlockAction> {
        let devtools = self.enabled("editor-devtools");
        let mut actions = Vec::new();
        match menu {
            Menu::Workspace { .. } => {
                // blocks2image splices its items before the editor-devtools item that carries
                // `_isDevtoolsFirstItem` (userscript.js:44-50), so they come before Paste.
                if self.enabled("blocks2image") {
                    actions.extend([BlockAction::ExportAllSvg, BlockAction::ExportAllPng]);
                }
                if devtools {
                    actions.push(BlockAction::Paste);
                }
            }
            Menu::Block {
                is_shadow: false,
                is_reporter,
                ..
            } => {
                // Same insertion rule: blocks2image lands before "Make Space"
                // (`blocks2image/userscript.js:80-86`, `block-switching/userscript.js:1002-1008`).
                if self.enabled("blocks2image") {
                    actions.extend([
                        BlockAction::ExportSelectedSvg,
                        BlockAction::ExportSelectedPng,
                    ]);
                }
                if devtools {
                    actions.extend([
                        BlockAction::MakeSpace,
                        BlockAction::CopyAll,
                        BlockAction::CopyBlock,
                        BlockAction::CutBlock,
                    ]);
                }
                if is_reporter && self.enabled("copy-reporter") {
                    actions.push(BlockAction::CopyReporter);
                }
            }
            Menu::Broadcast {
                has_variables: true,
            } if self.enabled("rename-broadcasts") => {
                actions.push(BlockAction::RenameMessage);
            }
            _ => {}
        }
        actions
    }

    pub fn paste_at_cursor(&self) -> bool {
        self.enabled("editor-devtools")
            && self.bool_setting("editor-devtools", "enablePasteBlocksAtMouse")
    }

    pub fn block_drag(&self, gesture: DragGesture) -> DragBehavior {
        let duplicate = self.enabled("block-duplicate")
            && gesture.modifiers.alt
            && !gesture.context_menu_duplicate
            && !gesture.flyout
            && !gesture.already_duplicating
            && !gesture.procedure_definition;
        let cherry = self.enabled("block-cherry-picking");
        let inverted = cherry
            && self.bool_setting("block-cherry-picking", "invertDrag")
            && !gesture.context_menu_duplicate
            && gesture.has_parent;
        let single_block = (cherry || duplicate)
            && !gesture.shadow
            && (gesture.modifiers.ctrl || gesture.modifiers.mac_cmd) != inverted;
        DragBehavior {
            duplicate,
            single_block,
        }
    }

    pub fn jump_to_definition<'a>(
        &self,
        trigger: bool,
        procedure: Option<&str>,
        definitions: &[Procedure<'a>],
    ) -> Option<&'a str> {
        if !trigger || !self.enabled("jump-to-def") {
            return None;
        }
        let code = procedure?;
        definitions
            .iter()
            .find(|def| def.code == code)
            .map(|def| def.block_id)
    }

    pub fn reorder_custom_inputs(&self) -> bool {
        self.enabled("reorder-custom-inputs")
    }

    /// `custom-block-text/userscript.js:18-25`: `.blocklyText, .blocklyHtmlInput` get
    /// `calc(var(--customBlockText-sizeSetting) * 0.12pt)` while `.blocklyFlyoutLabelText`
    /// gets `calc(var(--customBlockText-sizeSetting) * 0.14pt)`. At 100 the override is removed.
    ///
    /// Returns `None` when the addon is off or `size` is 100 so callers keep the base size.
    pub fn block_text_scale(&self) -> Option<f32> {
        if !self.enabled("custom-block-text") {
            return None;
        }
        let size = self.number_setting("custom-block-text", "size") as f32;
        (size != 100.0).then(|| size / 100.0)
    }

    /// The point-size multiplier for flyout label text, which uses 0.14pt per setting unit rather
    /// than the 0.12pt of ordinary block text (`custom-block-text/userscript.js:23-24`).
    pub fn flyout_label_scale(&self) -> Option<f32> {
        self.block_text_scale()
    }

    pub fn insert_custom_inputs_after(&self) -> bool {
        self.enabled("reorder-custom-inputs")
            && self.bool_setting("reorder-custom-inputs", "InsertInputsAfter")
    }

    pub fn update_procedure_order<T>(&self, inputs: &mut Vec<T>, from: usize, to: usize) -> bool {
        if !self.enabled("reorder-custom-inputs")
            || from == to
            || from >= inputs.len()
            || to >= inputs.len()
        {
            return false;
        }
        let input = inputs.remove(from);
        inputs.insert(to, input);
        true
    }

    pub fn script_grid(&self) -> Option<f32> {
        self.enabled("script-snap")
            .then(|| self.number_setting("script-snap", "grid").max(1.0) as f32)
    }

    /// `BlockSvg.snapToGrid` from `scratch-blocks/core/block_svg.js:494-523`, whose caller
    /// `scheduleSnapAndBump` (`:1339-1348`) only moves top-level blocks with no parent and skips
    /// flyout blocks. The addon supplies the grid spacing
    /// (`scratch-gui addons/script-snap/userscript.js:18-23`).
    ///
    /// Each axis rounds the *distance* from the current origin after computing the nearest
    /// half-grid coordinate (`block_svg.js:514-522`), so the move is an integral number of
    /// workspace units. Returning the grid coordinate itself leaves a fractional delta.
    pub fn snap_script(&self, position: Pos2) -> Pos2 {
        let Some(grid) = self.script_grid() else {
            return position;
        };
        let half = grid / 2.0;
        // block_svg.js:514-519
        let snap = |coordinate: f32| {
            let nearest = ((coordinate - half) / grid).round() * grid + half;
            // block_svg.js:520-521 (`dx = Math.round(dx)`)
            coordinate + (nearest - coordinate).round()
        };
        pos2(snap(position.x), snap(position.y))
    }

    pub fn custom_zoom(&self) -> Option<Zoom> {
        if !self.enabled("custom-zoom") {
            return None;
        }
        // scratch-gui addons/custom-zoom/userscript.js:21-24
        let get = |key| (self.number_setting("custom-zoom", key) / 100.0) as f32;
        let min = get("minZoom").max(0.01); // scratch-gui addons/custom-zoom/_manifest_entry.js (min: 1%)
        let max = get("maxZoom").max(min);
        // scratch-gui addons/custom-zoom/userscript.js:6-11
        let speed_secs = match self.string_setting("custom-zoom", "speed") {
            "none" => 0.0,
            "short" => 0.2,
            "long" => 0.5,
            _ => 0.3,
        };
        Some(Zoom {
            min,
            max,
            start: get("startZoom").clamp(min, max),
            speed_multiplier: get("zoomSpeed").max(0.05),
            autohide: self.bool_setting("custom-zoom", "autohide"),
            speed_secs,
        })
    }

    pub fn comment_delay(&self, is_procedure: bool) -> Option<f32> {
        let addon = "editor-comment-previews";
        let key = if is_procedure {
            "hover-view-procedure"
        } else {
            "hover-view-block"
        };
        if !self.enabled(addon)
            || !self.bool_setting(addon, "hover-view")
            || !self.bool_setting(addon, key)
        {
            return None;
        }
        // scratch-gui addons/editor-comment-previews/userscript.js:12-16
        Some(match self.string_setting(addon, "delay") {
            "none" => 0.0,
            "long" => 0.5,
            _ => 0.3,
        })
    }

    pub fn filter_dropdown<T>(
        &self,
        query: &str,
        choices: impl IntoIterator<Item = (T, String)>,
    ) -> Vec<(T, String)> {
        let query = query.to_lowercase();
        choices
            .into_iter()
            .filter(|(_, label)| {
                !self.enabled("editor-searchable-dropdowns")
                    || label.to_lowercase().contains(&query)
            })
            .collect()
    }

    pub fn step_number(&self, ui: &Ui, value: &mut String) -> bool {
        let addon = "editor-number-arrow-keys";
        if !self.enabled(addon) {
            return false;
        }
        // `editor-number-arrow-keys/userscript.js:97-98`: skip empty values and any value longer
        // than 30 characters or whose digit string is not a valid `BigInt` (i.e. not a plain
        // decimal).
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.len() > 30 {
            return false;
        }
        let Some((current, places)) = decimal(trimmed) else {
            return false;
        };
        // The addon listens on `document.body` keydown and never filters Ctrl/Meta
        // (`userscript.js:93-100`), so a modifier-held arrow still steps the focused field.
        let Some((direction, mode)) = ui.input_mut(|input| {
            let mut found: Option<(i128, &'static str)> = None;
            input.events.retain(|event| {
                if found.is_none()
                    && let egui::Event::Key {
                        key: key @ (Key::ArrowUp | Key::ArrowDown),
                        pressed: true,
                        modifiers,
                        ..
                    } = event
                {
                    let dir = if *key == Key::ArrowUp { 1_i128 } else { -1_i128 };
                    // `userscript.js:106-128`: Shift overrides Alt, and the plain case uses
                    // `regular`.
                    let mode = if modifiers.shift {
                        "shift"
                    } else if modifiers.alt {
                        "alt"
                    } else {
                        "regular"
                    };
                    found = Some((dir, mode));
                    false
                } else {
                    true
                }
            });
            found
        }) else {
            return false;
        };
        // `userscript.js:106-129`: the step is a float; custom steps go through `parseFloat`,
        // negative values flip positive, and anything that is neither zero nor strictly inside
        // `(0.00000099, 100000000)` aborts the edit.
        let change = if self.bool_setting(addon, "useCustom") {
            let raw = self.string_setting(addon, &format!("{mode}Custom"));
            // `userscript.js:112` treats an empty custom string as `0`.
            let parsed = if raw.trim().is_empty() {
                0.0
            } else {
                raw.trim().parse::<f64>().unwrap_or(f64::NAN)
            };
            if parsed.is_nan() {
                return false;
            }
            let magnitude = parsed.abs();
            if magnitude != 0.0
                && !(magnitude > 0.000_000_99 && magnitude < 100_000_000.0)
            {
                return false;
            }
            magnitude
        } else {
            match self.string_setting(addon, mode) {
                "hundredth" | "0.01" => 0.01,
                "tenth" | "0.1" => 0.1,
                "one" | "1" => 1.0,
                "ten" | "10" => 10.0,
                "none" | "0" => 0.0,
                // Legacy persisted values were bare numbers; keep accepting the decimal spelling.
                other => decimal(other).map_or(0.0, |_| other.parse::<f64>().unwrap_or(0.0)),
            }
        };
        let change = direction as f64 * change;
        // `Number.prototype.toString` for the values reachable here is plain decimal; Rust's
        // `Display` for `f64` writes the shortest round-tripping decimal in the same range.
        let step = format!("{change}");
        let Some((step, step_places)) = decimal(&step) else {
            return false;
        };
        // `userscript.js:131-135`: add the two values as scaled integers so the decimal part is
        // exact. `shiftDecimalPointToRight/Lift` is exactly this fixed-point arithmetic.
        let scale = step_places.max(places);
        let Some(current_factor) = 10_i128.checked_pow(scale - places) else {
            return false;
        };
        let Some(current) = current.checked_mul(current_factor) else {
            return false;
        };
        let Some(step_factor) = 10_u128.checked_pow(scale - step_places) else {
            return false;
        };
        let Some(step_mag) = step.unsigned_abs().checked_mul(step_factor) else {
            return false;
        };
        let Some(unit) = 10_u128.checked_pow(scale) else {
            return false;
        };
        let Some(next) = (if direction >= 0 {
            current.checked_add_unsigned(step_mag)
        } else {
            current.checked_sub_unsigned(step_mag)
        }) else {
            return false;
        };
        let magnitude = next.unsigned_abs();
        *value = format!("{}{}", if next < 0 { "-" } else { "" }, magnitude / unit);
        let remainder = magnitude % unit;
        if remainder != 0 {
            let decimal = format!("{remainder:0width$}", width = scale as usize);
            value.push('.');
            value.push_str(decimal.trim_end_matches('0'));
        }
        true
    }

    pub fn add_extra_keys(&self, opcode: &str, choices: &mut Vec<(String, String)>) {
        let addon = "editor-extra-keys";
        if !self.enabled(addon) || !matches!(opcode, "sensing_keyoptions" | "event_whenkeypressed")
        {
            return;
        }
        choices.insert(
            5.min(choices.len()),
            // scratch-gui `addons/editor-extra-keys/userscript.js:16` inserts
            // `[msg("enter-key"), "enter"]`, so the label is the addon string ("Enter" in
            // ja, "enter" in en) while the Scratch key value stays lowercase.
            (
                rw_i18n::addon_msg_or("editor-extra-keys/enter-key", "enter").to_owned(),
                "enter".into(),
            ),
        );
        let mut append = |keys: &[&str]| {
            choices.extend(keys.iter().map(|key| (key.to_string(), key.to_string())))
        };
        append(&["-", ",", "."]);
        if self.bool_setting(addon, "experimentalKeys") {
            append(&["`", "=", "[", "]", "\\", ";", "'", "/"]);
        }
        if opcode == "event_whenkeypressed" && self.bool_setting(addon, "shiftKeys") {
            append(&[
                "!", "@", "#", "$", "%", "^", "&", "*", "(", ")", "_", "+", "{", "}", "|", ":",
                "\"", "?", "<", ">", "~",
            ]);
        }
        if self.bool_setting(addon, "twKeys") {
            append(&[
                "backspace",
                "delete",
                "shift",
                "caps lock",
                "scroll lock",
                "control",
                "escape",
                "insert",
                "home",
                "end",
                "page up",
                "page down",
            ]);
        }
    }
}

pub fn set_broadcast_history(token: u64, redo: bool) -> bool {
    crate::platform::Platform::new()
        .invoke("setBroadcastRedo", &json!({ "token": token, "redo": redo }))
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

fn decimal(value: &str) -> Option<(i128, u32)> {
    if value.is_empty() || value.len() > 30 {
        return None;
    }
    let decimal_places = value
        .split_once('.')
        .map_or(0, |(_, rest)| rest.len() as u32);
    Some((value.replacen('.', "", 1).parse().ok()?, decimal_places))
}

const FIND_INPUT_RADIUS: u8 = 4; // scratch-gui addons/find-bar/userstyle.css:62 (0.25rem)
const FIND_INPUT_BORDER: f32 = 1.0; // scratch-gui components/forms/input.css:14

fn find_input_frame(rect: Rect, theme: &Theme, active: bool) -> egui::Shape {
    // find-bar/userscript.js:39-45 applies the standard input class.
    // components/forms/input.css:12-17,35-41 sets the fill and the idle/hover/focus
    // border. find-bar/userstyle.css:67-70 removes the focus shadow.
    let color = if active {
        theme.looks_secondary
    } else {
        theme.ui_black_transparent
    };
    // The input's background extends beneath its translucent border (CSS background-clip:
    // border-box). Paint the fill first so the 1px stroke blends with the input's own fill.
    let radius = CornerRadius::same(FIND_INPUT_RADIUS);
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(rect, radius, theme.input_background),
        egui::Shape::rect_stroke(
            rect,
            radius,
            Stroke::new(FIND_INPUT_BORDER, color),
            StrokeKind::Inside,
        ),
    ])
}

fn find_placeholder_color(_ctx: &Context, theme: &Theme) -> Color32 {
    #[cfg(target_arch = "wasm32")]
    {
        let id = Id::new(("find-placeholder-color", theme.color_scheme == Mode::Dark));
        if let Some(color) = _ctx.data(|data| data.get_temp(id)) {
            return color;
        }
        if let Some(color) = browser_find_placeholder_color(theme) {
            _ctx.data_mut(|data| data.insert_temp(id, color));
            return color;
        }
    }
    // Native fallback uses subdued text from reference/scratch-gui/src/lib/themes/gui/light.js:22.
    theme.text_primary_transparent
}

#[cfg(target_arch = "wasm32")]
fn browser_find_placeholder_color(theme: &Theme) -> Option<Color32> {
    // The addon leaves ::placeholder to the user agent on an input[type=search]
    // (reference/scratch-gui/src/addons/addons/find-bar/userscript.js:39–47).
    // Theme inputs come from reference/scratch-gui/src/lib/themes/global-styles.css:6–8
    // and reference/scratch-gui/src/components/forms/input.css:11.
    let window = web_sys::window()?;
    let document = window.document()?;
    let input = document.create_element("input").ok()?;
    input.set_attribute("type", "search").ok()?;
    input
        .set_attribute(
            "placeholder",
            rw_i18n::addon_msg_or("find-bar/find-placeholder", "Find (Ctrl+F)"),
        )
        .ok()?;
    let scheme = if theme.color_scheme == Mode::Dark {
        "dark"
    } else {
        "light"
    };
    let [r, g, b, _] = theme.text_primary.to_srgba_unmultiplied();
    input.set_attribute(
        "style",
        &format!("position:absolute;visibility:hidden;pointer-events:none;color-scheme:{scheme};color:rgb({r},{g},{b})"),
    ).ok()?;
    document.body()?.append_child(&input).ok()?;
    let style = window.get_computed_style_with_pseudo_elt(&input, "::placeholder");
    let color = style.ok().flatten().and_then(|style| {
        let color = style.get_property_value("color").ok()?;
        let opacity = style.get_property_value("opacity").ok()?;
        parse_placeholder_color(&color, &opacity)
    });
    input.remove();
    color
}

#[cfg(any(test, target_arch = "wasm32"))]
fn parse_placeholder_color(color: &str, opacity: &str) -> Option<Color32> {
    let color = color
        .strip_prefix("rgb(")
        .or_else(|| color.strip_prefix("rgba("))?;
    let mut channels = color.strip_suffix(')')?.split(',').map(str::trim);
    let r = channels.next()?.parse().ok()?;
    let g = channels.next()?.parse().ok()?;
    let b = channels.next()?.parse().ok()?;
    let alpha = channels.next().map_or(Some(1.0_f32), |a| a.parse().ok())?;
    let opacity: f32 = opacity.parse().ok()?;
    Some(Color32::from_rgba_unmultiplied(
        r,
        g,
        b,
        (alpha * opacity * 255.0).round() as u8,
    ))
}

impl BlockAddons {
    pub(crate) fn reset_for_project(&mut self, generation: u32) {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Self::default()
            };
        }
    }

    pub fn pre_handle_find_escape(
        &mut self,
        ctx: &Context,
        settings: &SettingsStore,
        allow_shortcuts: bool,
    ) {
        self.pending_escape_stage = 0;
        if !allow_shortcuts || !settings.enabled("find-bar") {
            return;
        }
        let id = find_input_id();
        let had_focus = ctx.memory(|m| m.has_focus(id)) || self.find_was_focused;
        if !(had_focus || self.show_find_results) {
            return;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            if !self.find_query.is_empty() {
                self.find_query.clear();
                self.selected_find = None;
                self.carousel = None;
                self.show_find_results = true;
                self.focus_find = true;
                // 消したパスでも入力欄が focus を持って描かれるようにし、web の隠し input が
                // 1フレームだけ canvas へ戻って次の Escape を逃さないようにする。
                ctx.memory_mut(|memory| memory.request_focus(id));
                self.pending_escape_stage = 1;
            } else {
                self.show_find_results = false;
                self.selected_find = None;
                self.carousel = None;
                self.find_was_focused = false;
                ctx.memory_mut(|m| m.surrender_focus(id));
                self.pending_escape_stage = 2;
            }
        }
    }

    pub fn show_find(
        &mut self,
        ui: &mut Ui,
        settings: &SettingsStore,
        items: &[FindItem],
    ) -> Option<Location> {
        self.show_find_gated(ui, settings, items, true)
    }

    pub fn show_find_gated(
        &mut self,
        ui: &mut Ui,
        settings: &SettingsStore,
        items: &[FindItem],
        allow_shortcuts: bool,
    ) -> Option<Location> {
        let fallback_theme = if ui.visuals().dark_mode {
            Theme::new(Mode::Dark, rw_theme::Accent::Red, BlockTheme::Three)
        } else {
            Theme::default()
        };
        self.show_find_themed(ui, settings, &fallback_theme, items, allow_shortcuts)
    }

    pub fn show_find_themed(
        &mut self,
        ui: &mut Ui,
        settings: &SettingsStore,
        theme: &Theme,
        items: &[FindItem],
        allow_shortcuts: bool,
    ) -> Option<Location> {
        // Exact metrics from `scratch-gui addons/find-bar/userstyle.css` + `components/forms/input.css`
        // (`.tab-list` has `font-size: 0.80rem` = 12.8px, `1rem` = 16px).
        const CARD_MAX_WIDTH: f32 = 204.8; // scratch-gui addons/find-bar/userstyle.css:22,30,40 (`16em` at 12.8px)
        const CARD_PAD: f32 = 4.0; // scratch-gui addons/find-bar/userstyle.css:32 (`padding: 4px`)
        const CARD_RADIUS: u8 = 4; // scratch-gui addons/find-bar/userstyle.css:34 (`border-radius: 4px`)
        const INPUT_HEIGHT: f32 = 24.0; // scratch-gui addons/find-bar/userstyle.css:59 (`height: 1.5rem`)
        const INPUT_FONT_SIZE: f32 = 12.0; // scratch-gui addons/find-bar/userstyle.css:63 (`font-size: 0.75rem`)
        const INPUT_PAD_START: f32 = 4.8; // scratch-gui addons/find-bar/userstyle.css:64 (`padding-left: 0.4em` at 12px)
        const INPUT_PAD_END: f32 = 12.0; // scratch-gui components/forms/input.css:6, the right padding is inherited
        const DROPDOWN_MARGIN_TOP: f32 = 6.0; // scratch-gui addons/find-bar/userstyle.css:83 (`margin-top: 6px`)
        const DROPDOWN_PAD_Y: f32 = 2.4; // scratch-gui addons/find-bar/userstyle.css:75-76 (`padding: 0.2em 0` at 0.75rem)
        const DROPDOWN_MAX_VH: f32 = 0.65; // scratch-gui addons/find-bar/userstyle.css:80 (`max-height: 65vh`)
        const DROPDOWN_MAX_PX: f32 = 500.0; // upper clamp within 720px+ viewports (65% of 720px = 468px)
        /// `.sa-find-dropdown { min-height: 128px }` (scratch-gui addons/find-bar/userstyle.css:78).
        /// scratch-gui sets `box-sizing: border-box` globally, so the 0.2em vertical padding is
        /// included in the 128px; the list content area is 128px minus that padding.
        const DROPDOWN_MIN_HEIGHT: f32 = 128.0;
        const ROW_HEIGHT: f32 = 24.0; // scratch-gui addons/find-bar/userstyle.css:76-77,93 (`line-height: 1` + `0.5em` * 2 at 12px)
        const ROW_PAD_X: f32 = 3.6; // scratch-gui addons/find-bar/userstyle.css:93 (`padding: 0.5em 0.3em` at 12px)
        const CAROUSEL_CONTROL_PAD_X: f32 = 6.0; // scratch-gui addons/find-bar/userstyle.css:146 (`padding: 0 6px`)
        const HIGHLIGHT_BG: Color32 = Color32::from_rgb(0xAA, 0xFF, 0xAA); // scratch-gui addons/find-bar/userstyle.css:102 (`#aaffaa`)
        const CAROUSEL_HOVER_COLOR: Color32 = Color32::from_rgb(0xFF, 0xFF, 0x80); // scratch-gui addons/find-bar/userstyle.css:150 (`#ffff80`)

        if !settings.enabled("find-bar") {
            self.show_find_results = false;
            self.carousel = None;
            return None;
        }

        let id = find_input_id();
        let rtl = rw_i18n::is_rtl();
        let wrapper_rect = ui.max_rect();

        // focus 確定前の最初のパスでは、egui が Escape を focus 移動へ先に適用することがある。
        // その場合も二段階操作がずれないよう、直前の focus を `find_was_focused` に残す。
        let had_focus = ui.memory(|m| m.has_focus(id)) || self.find_was_focused;
        // Stage 1: non-empty query -> clear query, keep focus & dropdown open (shows full list).
        // Stage 2: empty query -> close dropdown & surrender focus.
        let pre_escape = std::mem::take(&mut self.pending_escape_stage);
        let escape_stage = if pre_escape != 0 {
            pre_escape
        } else if allow_shortcuts
            && (had_focus || self.show_find_results)
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            if !self.find_query.is_empty() {
                self.find_query.clear();
                self.selected_find = None;
                self.carousel = None;
                self.show_find_results = true;
                self.focus_find = true;
                1
            } else {
                self.show_find_results = false;
                self.selected_find = None;
                self.carousel = None;
                self.find_was_focused = false;
                ui.memory_mut(|m| m.surrender_focus(id));
                2
            }
        } else {
            0
        };

        // Ctrl/Cmd+F (strictly without Shift/Alt) focuses find bar and selects all existing text.
        // Ignored while a modal blocks editor input so Find Bar never steals focus over a modal.
        let shortcut_find = allow_shortcuts
            && (!ui.ctx().text_edit_focused() || had_focus)
            && ui.input_mut(|input| {
                let mut matched = false;
                input.events.retain(|event| {
                    if !matched
                        && let egui::Event::Key {
                            key: Key::F,
                            pressed: true,
                            modifiers,
                            ..
                        } = event
                        && (modifiers.matches_exact(Modifiers::COMMAND)
                            || modifiers.matches_exact(Modifiers::CTRL))
                    {
                        matched = true;
                        false
                    } else {
                        true
                    }
                });
                matched
            });
        if shortcut_find {
            // このパスで入力欄が focus を持って描かれるようにし、web では同じフレームの
            // IME output で隠し input へ移す。描画後の request_focus だけだと1フレーム抜ける。
            ui.memory_mut(|memory| memory.request_focus(id));
            self.focus_find = true;
            self.select_all_find = true;
            self.selected_find = None;
            self.show_find_results = true;
        }

        if rw_theme::popups_dismissed(ui.ctx()) {
            self.show_find_results = false;
            self.selected_find = None;
            self.carousel = None;
            self.focus_request = None;
        }

        // A modified click on a block/variable asked Find Bar to reveal it
        // (`find-bar/userscript.js:174-206,748-824`): with an empty query, show only rows whose
        // location matches the requested id, select the first, and start the carousel. Upstream
        // keeps the filter until the user types (`prevValue` starts as `""`), so the request is
        // held until a non-empty query or an explicit close.
        if !self.find_query.is_empty() && self.focus_request.is_some() {
            self.focus_request = None;
        }
        // `matching_find` formats each label (`find-bar/userscript.js:264-273`), filters, sorts and
        // lower-cases it. That is per-project work, not per-frame work: upstream rebuilds the rows
        // only when `showDropDown` runs and re-filters them only when the query changes
        // (`userscript.js:80-84,87-115`). Dropdown open/idle frames therefore hit [`FindCache`].
        // A reveal request (`userscript.js:174-206`) narrows the list the same way, so the focus id
        // is part of the cache key and the "select the first match" side effect runs only once.
        if self.ensure_find_cache(items) && self.focus_request.is_some() {
            // `find-bar/userscript.js:174-206` selects the first row the request matches.
            self.selected_find = Some(0);
            if let Some(&first) = self.find_cache.visible.first() {
                let item = &items[self.find_cache.rows[first].item];
                if item.instances.len() > 1 {
                    self.carousel = Some(FindCarousel {
                        kind: item.kind,
                        label: item.label.clone(),
                        instances: item.instances.clone(),
                        index: 0,
                    });
                } else {
                    self.carousel = None;
                }
            }
        }
        let choices_len = if self.show_find_results {
            self.find_cache.visible.len()
        } else {
            0
        };
        if choices_len == 0 {
            self.selected_find = None;
        } else if let Some(sel) = self.selected_find {
            self.selected_find = Some(sel.min(choices_len - 1));
        }

        // Consume keyboard navigation BEFORE TextInput runs so TextEdit::singleline does not
        // swallow Enter or move the caret while stepping through dropdown / carousel items.
        let mut carousel_jump: Option<Location> = None;
        let mut navigated_with_keys = false;
        let mut enter_chosen: Option<usize> = None;
        if self.show_find_results && had_focus && escape_stage != 2 {
            if let Some(carousel) = &mut self.carousel
                && !carousel.instances.is_empty()
            {
                let dir = ui.input_mut(|input| {
                    if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                        Some(-1_isize)
                    } else if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                        Some(1_isize)
                    } else {
                        None
                    }
                });
                if let Some(delta) = dir {
                    let len = carousel.instances.len() as isize;
                    carousel.index = ((carousel.index as isize + delta).rem_euclid(len)) as usize;
                    carousel_jump = Some(carousel.instances[carousel.index].clone());
                }
            }
            if choices_len > 0 {
                ui.input_mut(|input| {
                    if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                        self.selected_find = Some(match self.selected_find {
                            None => 0,
                            Some(sel) => (sel + 1) % choices_len,
                        });
                        navigated_with_keys = true;
                    } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                        self.selected_find = Some(match self.selected_find {
                            None => choices_len - 1,
                            Some(sel) => (sel + choices_len - 1) % choices_len,
                        });
                        navigated_with_keys = true;
                    }
                    if input.consume_key(Modifiers::NONE, Key::Enter) {
                        enter_chosen = Some(self.selected_find.unwrap_or(0));
                    }
                });
                if navigated_with_keys {
                    self.carousel = None;
                }
            }
        }

        let placeholder = rw_i18n::addon_msg_or("find-bar/find-placeholder", "Find (Ctrl+F)");
        let input_style = TextStyle::gui(INPUT_FONT_SIZE).bold(); // scratch-gui addons/find-bar/userstyle.css:63
        let placeholder_color = find_placeholder_color(ui.ctx(), theme);
        let row_style = TextStyle::gui(INPUT_FONT_SIZE).bold(); // scratch-gui addons/find-bar/userstyle.css:76,96
        let carousel_style = TextStyle::gui(INPUT_FONT_SIZE).weight(Weight::Regular); // scratch-gui addons/find-bar/userstyle.css:136
        // scratch-gui addons/find-bar/userstyle.css:113-115
        let bullet = text::layout(ui.ctx(), "● ", row_style, Overflow::Visible);
        let bullet_advance = bullet.size.x;

        let paint_find_input = |ui: &mut Ui,
                                input_rect: Rect,
                                query: &mut String,
                                outer_focus_rect: Option<Rect>|
         -> egui::Response {
            if let Some(outer) = outer_focus_rect {
                let outer_resp = ui.interact(outer, id.with("label"), egui::Sense::click());
                if outer_resp.clicked() {
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
            let bg_slot = ui.painter().add(egui::Shape::Noop);
            // .sa-find-input overrides physical padding-left only.
            let text_rect = Rect::from_min_max(
                input_rect.min + vec2(FIND_INPUT_BORDER + INPUT_PAD_START, FIND_INPUT_BORDER),
                pos2(
                    (input_rect.right() - INPUT_PAD_END - FIND_INPUT_BORDER)
                        .max(input_rect.left() + FIND_INPUT_BORDER + INPUT_PAD_START),
                    input_rect.bottom() - FIND_INPUT_BORDER,
                ),
            );
            let search = ui
                .add(
                    TextInput::unframed(query, text_rect, input_style, theme.text_primary)
                        .id(id)
                        .capture_escape()
                        .width(text_rect.width().max(1.0))
                        .right_aligned(rtl)
                        .background(theme.input_background),
                )
                .on_hover_cursor(egui::CursorIcon::Text);

            ui.painter().set(
                bg_slot,
                find_input_frame(
                    input_rect,
                    theme,
                    search.has_focus() || ui.rect_contains_pointer(input_rect),
                ),
            );

            if query.is_empty() {
                let clip = ui.painter_at(text_rect);
                let layout = text::layout(
                    ui.ctx(),
                    placeholder,
                    input_style,
                    Overflow::Ellipsis(text_rect.width().max(0.0)),
                );
                let x = if rtl {
                    text_rect.right() - layout.size.x
                } else {
                    text_rect.left()
                };
                let y = input_rect.center().y - layout.size.y * 0.5;
                let pos = pos2(x, y);
                #[cfg(target_arch = "wasm32")]
                if text::paint_opaque(
                    ui.ctx(),
                    &clip,
                    Rect::from_min_size(pos, layout.size),
                    &layout,
                    placeholder_color,
                    theme.input_background,
                )
                .is_some()
                {
                    return search;
                }
                layout.paint(&clip, pos, placeholder_color);
            }
            search
        };

        // reference/scratch-gui/src/addons/addons/find-bar/userstyle.css:25–35, 55–64.
        // The label's top:-6px cancels margin-top:6px in both positions.
        let input_rect = |label: Rect| {
            Rect::from_min_size(
                label.min + vec2(CARD_PAD, CARD_PAD),
                vec2((label.width() - CARD_PAD * 2.0).max(0.0), INPUT_HEIGHT),
            )
        };
        if !self.show_find_results {
            let input_rect = input_rect(wrapper_rect);
            let search = paint_find_input(ui, input_rect, &mut self.find_query, Some(wrapper_rect));
            let is_focused = search.has_focus() && escape_stage != 2;
            self.find_was_focused = is_focused;
            if (search.changed() || search.gained_focus()) && escape_stage != 2 {
                self.show_find_results = true;
                self.focus_find = true;
                self.selected_find = None;
                if search.changed() {
                    self.carousel = None;
                }
                ui.ctx().request_repaint();
            }
            return None;
        }

        // Unified `.sa-find-dropdown-out.visible` floating card in Foreground order so the
        // input + dropdown list render as a single cohesive TurboWarp card over the workspace.
        let viewport = ui.ctx().content_rect();
        // The absolute label starts at the wrapper's inline start. The -6px top
        // and 6px top margin cancel (find-bar/userstyle.css:25-43).
        let card_w = CARD_MAX_WIDTH;
        let card_x = if rtl {
            wrapper_rect.right() - card_w
        } else {
            wrapper_rect.left()
        };
        let card_y = wrapper_rect.top();
        let card_pos = pos2(card_x, card_y);

        // Size the dropdown like `.sa-find-dropdown` (scratch-gui addons/find-bar/userstyle.css:72-99):
        // results are 24px rows inside a list that never shrinks below its 128px `min-height`
        // (one match still paints the full-height panel TurboWarp shows) and grows up to
        // `min(65vh, 500px)` for long result lists. An empty query keeps just the input card.
        let list_top =
            card_y + CARD_PAD + INPUT_HEIGHT + DROPDOWN_MARGIN_TOP + DROPDOWN_PAD_Y;
        let max_list_h = (viewport.height() * DROPDOWN_MAX_VH)
            .min(DROPDOWN_MAX_PX)
            .min((viewport.bottom() - list_top - 8.0).max(ROW_HEIGHT))
            .max(ROW_HEIGHT);
        let list_h = if choices_len == 0 {
            0.0
        } else {
            (choices_len as f32 * ROW_HEIGHT)
                .max(DROPDOWN_MIN_HEIGHT - DROPDOWN_PAD_Y * 2.0)
                .min(max_list_h)
        };
        let card_h = if choices_len == 0 {
            CARD_PAD * 2.0 + INPUT_HEIGHT
        } else {
            CARD_PAD * 2.0
                + INPUT_HEIGHT
                + DROPDOWN_MARGIN_TOP
                + DROPDOWN_PAD_Y * 2.0
                + list_h
        };
        let card_rect = Rect::from_min_size(card_pos, vec2(card_w, card_h));

        let mut chosen_index = enter_chosen;
        let mut carousel_btn_dir: Option<(FindKind, String, isize)> = None;
        let mut search_response: Option<egui::Response> = None;

        let area_resp = egui::Area::new(id.with("results"))
            .order(egui::Order::Foreground)
            .fixed_pos(card_pos)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(card_rect.size());
                ui.set_max_size(card_rect.size());
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                // `.sa-find-dropdown-out.visible`: scratch-gui addons/find-bar/userstyle.css:41-43
                // `box-shadow: 0px 0px 8px 1px rgba(0, 0, 0, 0.3)` (0.3 * 255 = 77)
                let shadow = Shadow {
                    offset: [0, 0],
                    blur: 8,
                    spread: 1,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 77),
                };
                ui.painter()
                    .add(shadow.as_shape(card_rect, CornerRadius::same(CARD_RADIUS)));
                ui.painter().rect_filled(
                    card_rect,
                    CornerRadius::same(CARD_RADIUS),
                    theme.ui_modal_background,
                );
                ui.painter().rect_stroke(
                    card_rect,
                    CornerRadius::same(CARD_RADIUS),
                    Stroke::new(1.0, theme.ui_black_transparent),
                    StrokeKind::Outside,
                );

                let inner_w = card_w - CARD_PAD * 2.0;
                let input_rect = input_rect(card_rect);
                let search = paint_find_input(ui, input_rect, &mut self.find_query, None);
                search_response = Some(search);

                if choices_len > 0 {
                    let list_rect = Rect::from_min_size(
                        pos2(card_rect.left() + CARD_PAD, list_top),
                        vec2(inner_w, list_h),
                    );
                    let mut list_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(list_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    list_ui.set_clip_rect(list_rect.intersect(list_ui.clip_rect()));
                    list_ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                    egui::ScrollArea::vertical()
                        .id_salt((id, "scroll", choices_len))
                        .min_scrolled_height(list_h)
                        .max_height(list_h)
                        .auto_shrink([false, false])
                        .show_rows(&mut list_ui, ROW_HEIGHT, choices_len, |ui, row_range| {
                            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                            if navigated_with_keys
                                && let Some(sel) = self.selected_find
                            {
                                let target_y =
                                    ui.min_rect().top() + sel as f32 * ROW_HEIGHT;
                                ui.scroll_to_rect(
                                    Rect::from_min_size(
                                        pos2(ui.min_rect().left(), target_y),
                                        vec2(inner_w, ROW_HEIGHT),
                                    ),
                                    None,
                                );
                            }
                            let row_w = ui.available_width().max(inner_w);
                            for index in row_range {
                                // Copy the cache fields first: the row renderer below needs a
                                // mutable borrow of the cache to lay the label out.
                                let row_index = self.find_cache.visible[index];
                                let (item_index, row_is_green_flag) = {
                                    let row = &self.find_cache.rows[row_index];
                                    (row.item, row.is_green_flag)
                                };
                                let item = &items[item_index];
                                let is_selected = self.selected_find == Some(index);
                                // Copy the carousel's display state instead of borrowing
                                // `self.carousel`: measuring the label below needs `&mut self`.
                                let active_carousel = self.carousel.as_ref().and_then(|c| {
                                    (c.kind == item.kind
                                        && c.label == item.label
                                        && (c.instances.is_empty() || c.instances.len() > 1))
                                    .then(|| {
                                        (
                                            if c.instances.is_empty() {
                                                "0".to_owned()
                                            } else {
                                                format!(
                                                    "{} / {}",
                                                    c.index + 1,
                                                    c.instances.len()
                                                )
                                            },
                                            c.instances.len(),
                                        )
                                    })
                                });
                                let (rect, row_resp) = ui.allocate_exact_size(
                                    vec2(row_w, ROW_HEIGHT),
                                    egui::Sense::click(),
                                );
                                let row_resp =
                                    row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let colors = item.kind.row_colors(
                                    row_is_green_flag,
                                    settings,
                                    theme,
                                );
                                let highlighted = is_selected || row_resp.hovered();
                                let row_bg = if highlighted {
                                    ui.painter().rect_filled(rect, 0.0, colors.hover_bg);
                                    colors.hover_bg
                                } else {
                                    theme.ui_modal_background
                                };
                                let fg = if highlighted {
                                    colors.hover_text
                                } else {
                                    colors.text
                                };

                                // Leading `● ` bullet + formatted label + `#aaffaa` query highlight
                                let bullet_x = if rtl {
                                    rect.right() - ROW_PAD_X - bullet_advance
                                } else {
                                    rect.left() + ROW_PAD_X
                                };
                                bullet.paint(
                                    ui.painter(),
                                    pos2(bullet_x, rect.center().y - bullet.size.y * 0.5),
                                    fg,
                                );

                                // Reserve space on the trailing edge only if the interactive
                                // carousel is active on this row (matching `.sa-find-carousel`).
                                let carousel_layout = active_carousel.map(|(count_text, _)| {
                                    let count_w =
                                        text::measure_width(ui.ctx(), &count_text, carousel_style);
                                    let arrow_w =
                                        text::measure_width(ui.ctx(), "◀", carousel_style)
                                            + CAROUSEL_CONTROL_PAD_X * 2.0;
                                    let total_w = arrow_w * 2.0 + count_w;
                                    (count_text, count_w, arrow_w, total_w)
                                });
                                let carousel_w =
                                    carousel_layout.as_ref().map_or(0.0, |(_, _, _, w)| *w + 2.0);

                                let (text_clip_min, text_clip_max) = if rtl {
                                    (
                                        rect.left() + ROW_PAD_X + carousel_w,
                                        rect.right() - ROW_PAD_X - bullet_advance,
                                    )
                                } else {
                                    (
                                        rect.left() + ROW_PAD_X + bullet_advance,
                                        rect.right() - ROW_PAD_X - carousel_w,
                                    )
                                };
                                let max_text_w = (text_clip_max - text_clip_min).max(0.0);
                                let text_clip = Rect::from_min_max(
                                    pos2(text_clip_min, rect.top()),
                                    pos2(text_clip_min + max_text_w, rect.bottom()),
                                );
                                let clipped = ui.painter().with_clip_rect(text_clip);
                                // Label layout and its highlight widths only depend on the text and
                                // the visible box width, and only rows the scroll area actually
                                // shows are measured (`ScrollArea::show_rows`).
                                // Measure (mutating the cache) first, then borrow it immutably for
                                // painting, so the row is not laid out again on later frames.
                                self.find_row_text(ui.ctx(), row_index, max_text_w, row_style);
                                let text = &self.find_cache.layouts[&(row_index, max_text_w.to_bits())];
                                let visible = text
                                    .layout
                                    .lines
                                    .first()
                                    .map_or("", |line| line.text.as_str());
                                let layout = &text.layout;
                                let line_h = layout.line_height.max(12.0);
                                let text_y = rect.center().y - line_h * 0.5;
                                let text_x = if rtl {
                                    text_clip_max - layout.size.x
                                } else {
                                    text_clip_min
                                };

                                if let Some((m_start, m_end, prefix_w, matched_w)) = text.highlight
                                {
                                    let matched = &visible[m_start..m_end];
                                    let baseline_y = text_y + layout.baseline;
                                    // `find-bar/userscript.js:96-113` keeps the row's own text and
                                    // only swaps the matched span to black over `#aaffaa`.
                                    layout.paint(&clipped, pos2(text_x, text_y), fg);
                                    clipped.rect_filled(
                                        Rect::from_min_size(
                                            pos2(text_x + prefix_w, text_y),
                                            vec2(matched_w, line_h),
                                        ),
                                        0.0,
                                        HIGHLIGHT_BG,
                                    );
                                    text::paint_baseline(
                                        &clipped,
                                        pos2(text_x + prefix_w, baseline_y),
                                        matched,
                                        row_style,
                                        Color32::BLACK,
                                    );
                                } else {
                                    layout.paint(&clipped, pos2(text_x, text_y), fg);
                                }

                                // Interactive `.sa-find-carousel` (`◀ idx / total ▶`)
                                let mut clicked_carousel_btn = false;
                                if let Some((count_text, count_w, arrow_w, total_w)) =
                                    carousel_layout
                                {
                                    let carousel_rect = if rtl {
                                        Rect::from_min_size(
                                            pos2(rect.left(), rect.top()),
                                            vec2(total_w, rect.height()),
                                        )
                                    } else {
                                        Rect::from_min_size(
                                            pos2(rect.right() - total_w, rect.top()),
                                            vec2(total_w, rect.height()),
                                        )
                                    };
                                    ui.painter().rect_filled(carousel_rect, 0.0, row_bg);

                                    let left_btn = Rect::from_min_size(
                                        carousel_rect.min,
                                        vec2(arrow_w, rect.height()),
                                    );
                                    let count_rect = Rect::from_min_size(
                                        pos2(left_btn.right(), rect.top()),
                                        vec2(count_w, rect.height()),
                                    );
                                    let right_btn = Rect::from_min_size(
                                        pos2(count_rect.right(), rect.top()),
                                        vec2(arrow_w, rect.height()),
                                    );

                                    let l_resp = ui
                                        .interact(
                                            left_btn,
                                            id.with(("carousel-l", index)),
                                            egui::Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let r_resp = ui
                                        .interact(
                                            right_btn,
                                            id.with(("carousel-r", index)),
                                            egui::Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);

                                    text::paint_aligned(
                                        ui.painter(),
                                        left_btn.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "◀",
                                        carousel_style,
                                        if l_resp.hovered() {
                                            CAROUSEL_HOVER_COLOR
                                        } else {
                                            fg
                                        },
                                    );
                                    text::paint_aligned(
                                        ui.painter(),
                                        count_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        &count_text,
                                        carousel_style,
                                        fg,
                                    );
                                    text::paint_aligned(
                                        ui.painter(),
                                        right_btn.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "▶",
                                        carousel_style,
                                        if r_resp.hovered() {
                                            CAROUSEL_HOVER_COLOR
                                        } else {
                                            fg
                                        },
                                    );

                                    if l_resp.clicked() {
                                        carousel_btn_dir =
                                            Some((item.kind, item.label.clone(), -1));
                                        clicked_carousel_btn = true;
                                    } else if r_resp.clicked() {
                                        carousel_btn_dir =
                                            Some((item.kind, item.label.clone(), 1));
                                        clicked_carousel_btn = true;
                                    }
                                }

                                if row_resp.clicked() && !clicked_carousel_btn {
                                    self.selected_find = Some(index);
                                    chosen_index = Some(index);
                                }
                            }
                        });
                }
            });

        let search = search_response.expect("find input rendered inside open card");
        if self.focus_find && escape_stage != 2 {
            search.request_focus();
            if self.select_all_find {
                if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(self.find_query.chars().count()),
                    )));
                    TextEdit::store_state(ui.ctx(), id, state);
                }
                self.select_all_find = false;
            }
            self.focus_find = false;
            ui.ctx().request_repaint();
        }
        if search.changed() {
            self.selected_find = None;
            self.carousel = None;
            ui.ctx().request_repaint();
        }
        let is_focused = (search.has_focus() || escape_stage == 1) && escape_stage != 2;
        self.find_was_focused = is_focused;

        if let Some((kind, label, dir)) = carousel_btn_dir
            && let Some(carousel) = &mut self.carousel
            && carousel.kind == kind
            && carousel.label == label
            && !carousel.instances.is_empty()
        {
            let len = carousel.instances.len() as isize;
            carousel.index = ((carousel.index as isize + dir).rem_euclid(len)) as usize;
            let loc = carousel.instances[carousel.index].clone();
            self.focus_find = true;
            self.visit(loc.clone());
            rw_theme::register_foreground_popup(ui.ctx(), card_rect);
            return Some(loc);
        }

        if let Some(loc) = carousel_jump {
            self.visit(loc.clone());
            rw_theme::register_foreground_popup(ui.ctx(), card_rect);
            return Some(loc);
        }

        let clicked_outside = ui.input(|input| {
            input.pointer.any_click()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !card_rect.contains(pos))
        });
        if clicked_outside && chosen_index.is_none() {
            self.show_find_results = false;
            self.selected_find = None;
            self.carousel = None;
            self.focus_request = None;
            self.find_was_focused = false;
            search.surrender_focus();
            return None;
        }
        let _ = area_resp;
        rw_theme::register_foreground_popup(ui.ctx(), card_rect);

        let item = chosen_index
            .and_then(|idx| self.find_cache.visible.get(idx))
            .map(|&row| &items[self.find_cache.rows[row].item])?;
        if item.instances.is_empty()
            && matches!(item.kind, FindKind::Variable | FindKind::List)
        {
            self.focus_find = true;
            self.carousel = Some(FindCarousel {
                kind: item.kind,
                label: item.label.clone(),
                instances: Vec::new(),
                index: 0,
            });
            return None;
        }
        if item.instances.len() > 1 {
            self.focus_find = true;
            if let Some(carousel) = &mut self.carousel
                && carousel.kind == item.kind
                && carousel.label == item.label
            {
                carousel.index = (carousel.index + 1) % carousel.instances.len();
                let loc = carousel.instances[carousel.index].clone();
                self.visit(loc.clone());
                return Some(loc);
            }
            let loc = item.instances[0].clone();
            self.carousel = Some(FindCarousel {
                kind: item.kind,
                label: item.label.clone(),
                instances: item.instances.clone(),
                index: 0,
            });
            self.visit(loc.clone());
            return Some(loc);
        }

        let location = item.location.clone();
        self.show_find_results = false;
        self.selected_find = None;
        self.carousel = None;
        self.find_was_focused = false;
        search.surrender_focus();
        self.visit(location.clone());
        Some(location)
    }

    /// Rebuild the memoized dropdown rows when their inputs changed.
    ///
    /// Upstream only regenerates the row `<li>`s inside `showDropDown`
    /// (`find-bar/userscript.js:80-115`) and re-filters them when the query text changes
    /// (`prevValue`), so an open, untouched dropdown does no per-frame work. The key below is the
    /// Rust equivalent of those triggers: the project contents, the query and the message table.
    fn ensure_find_cache(&mut self, items: &[FindItem]) -> bool {
        // A repeated frame sees the same `Rc` allocation from `Editor::find_items`, so hashing
        // every item's label again is wasted work (`find_source_key`); reuse the previous key.
        let pointer = (items.as_ptr() as usize, items.len());
        let source = if self.find_cache.source_ptr == pointer
            && self.find_cache.key.is_some()
        {
            self.find_cache.key.as_ref().map_or(0, |key| key.source)
        } else {
            self.find_cache.source_ptr = pointer;
            find_source_key(items)
        };
        let key = FindCacheKey {
            source,
            query: self.find_query.to_lowercase(),
            translations: rw_i18n::revision(),
            focus: self.focus_request.clone(),
        };
        if self.find_cache.key.as_ref() == Some(&key) {
            return false;
        }
        let previous = self.find_cache.key.replace(key.clone());
        let changed_rows = previous
            .as_ref()
            .is_none_or(|prev| prev.source != key.source || prev.translations != key.translations);
        let changed_filter = changed_rows
            || previous
                .as_ref()
                .is_none_or(|prev| prev.query != key.query || prev.focus != key.focus);
        if changed_rows {
            self.find_cache.rows = build_find_rows(items);
        }
        if changed_filter {
            self.find_cache.layouts.clear();
            let query = key.query.clone();
            let focus = key.focus.as_ref();
            self.find_cache.visible = (0..self.find_cache.rows.len())
                .filter(|&index| {
                    let item = &items[self.find_cache.rows[index].item];
                    find_row_matches(&query, &self.find_cache.rows[index], item)
                        && focus.is_none_or(|focus| find_focus_matches(focus, item))
                })
                .collect();
        }
        true
    }

    /// Laid-out label for one row at `width`, measured once and reused across frames.
    ///
    /// Only rows inside the scroll area's painted range get here, so a 3000-block project never
    /// lays out a script name the user cannot see.
    fn find_row_text(
        &mut self,
        ctx: &Context,
        index: usize,
        width: f32,
        style: TextStyle,
    ) -> &FindRowText {
        let key = (index, width.to_bits());
        if !self.find_cache.layouts.contains_key(&key) {
            let row = &self.find_cache.rows[index];
            let display = row.display.clone();
            let layout = text::layout(ctx, &display, style, Overflow::Ellipsis(width));
            // `find-bar/userscript.js:85-105` re-splits the *row's* text around the match, so the
            // highlight range is taken from the elided line the user actually sees.
            let visible = layout
                .lines
                .first()
                .map_or("", |line| line.text.as_str());
            let query = self.find_cache.key.as_ref().map_or("", |key| key.query.as_str());
            let highlight = find_highlight_range(visible, query).map(|(start, end)| {
                (
                    start,
                    end,
                    text::measure_width(ctx, &visible[..start], style),
                    text::measure_width(ctx, &visible[start..end], style),
                )
            });
            self.find_cache
                .layouts
                .insert(key, FindRowText { layout, highlight });
        }
        &self.find_cache.layouts[&key]
    }

    pub fn focus_find(&mut self) {
        self.focus_find = true;
        self.select_all_find = true;
    }

    /// Record the block/variable a modified click asked Find Bar to reveal
    /// (`find-bar/userscript.js:748-824`). The next [`Self::show_find_themed`] frame focuses the
    /// input and selects the matching row.
    pub fn focus_find_on(&mut self, focus: FindFocus) {
        self.focus_request = Some(focus);
        self.focus_find = true;
        self.select_all_find = false;
        self.show_find_results = true;
        self.find_query.clear();
        self.selected_find = None;
        self.carousel = None;
    }

    pub fn find_is_open(&self) -> bool {
        self.show_find_results
    }

    pub fn visit(&mut self, location: Location) {
        if self.history.get(self.history_index) == Some(&location) {
            return;
        }
        self.history.truncate(self.history_index + 1);
        self.history.push(location);
        self.history_index = self.history.len() - 1;
    }

    pub fn find_history(&mut self, ctx: &Context, settings: &SettingsStore) -> Option<Location> {
        if !settings.enabled("find-bar")
            || self.history.len() < 2
            || ctx.text_edit_focused()
        {
            return None;
        }
        let next = ctx.input_mut(|input| {
            if input.consume_key(Modifiers::COMMAND, Key::ArrowLeft)
                || input.consume_key(Modifiers::CTRL, Key::ArrowLeft)
            {
                Some(self.history_index.saturating_sub(1))
            } else if input.consume_key(Modifiers::COMMAND, Key::ArrowRight)
                || input.consume_key(Modifiers::CTRL, Key::ArrowRight)
            {
                Some((self.history_index + 1).min(self.history.len() - 1))
            } else {
                None
            }
        })?;
        if next == self.history_index {
            return None;
        }
        self.history_index = next;
        self.history.get(next).cloned()
    }

    /// Feed shift-click and middle-click on the empty workspace after testing
    /// whether jump-to-definition consumed a block click.
    pub fn open_insert(&mut self, settings: &SettingsStore, screen_position: Pos2) {
        if settings.enabled("middle-click-popup") {
            self.insert_gen = self.insert_gen.wrapping_add(1);
            self.insert = Some(InsertPopup {
                position: screen_position,
                query: String::new(),
                selected: 0,
                autofocus: true,
            });
        }
    }

    pub fn show_insert(
        &mut self,
        ctx: &Context,
        settings: &SettingsStore,
        canvas: Rect,
        choices: &[BlockChoice],
        mut paint_preview: impl FnMut(&egui::Painter, Rect, Id, &BlockChoice, &[(String, String)], f32),
    ) -> Option<InsertBlock> {
        if !settings.enabled("middle-click-popup") {
            self.insert = None;
            return None;
        }
        if self.insert.is_none()
            && !ctx.text_edit_focused()
            && ctx.input_mut(|input| {
                input.consume_key(Modifiers::COMMAND, Key::Space)
                    || input.consume_key(Modifiers::CTRL, Key::Space)
            })
        {
            let pos = ctx
                .input(|input| input.pointer.hover_pos())
                .filter(|pos| canvas.contains(*pos));
            self.open_insert(settings, pos.unwrap_or(canvas.center()));
        }
        if rw_theme::popups_dismissed(ctx) {
            self.insert = None;
            return None;
        }
        let popup = self.insert.as_mut()?;
        // scratch-gui addons/middle-click-popup/userstyle.css:118
        // (`.sa-mcp-preview-block-bg-selection { fill: #7774 }` = `rgba(119, 119, 119, 0.267)`,
        // stored premultiplied: 0x77 * 0x44/255 = 0x1E).
        const MIDDLE_CLICK_SELECTION: Color32 =
            Color32::from_rgba_premultiplied(0x1E, 0x1E, 0x1E, 0x44);
        let opening = popup.autofocus;
        let id = Id::unique("addon-block-insert");
        let viewport = ctx.content_rect();
        // scratch-gui addons/middle-click-popup/userscript.js:122-124 & userstyle.css:9,42
        let width_pct = settings
            .number_setting("middle-click-popup", "popup_width")
            .clamp(1.0, 100.0) as f32;
        let max_height_pct = settings
            .number_setting("middle-click-popup", "popup_max_height")
            .clamp(1.0, 100.0) as f32;
        let scale_pct = settings
            .number_setting("middle-click-popup", "popup_scale")
            .clamp(1.0, 200.0) as f32;
        const POPUP_MIN_WIDTH: f32 = 100.0; // scratch-gui addons/middle-click-popup/userstyle.css:9 (`min-width: 100px`)
        const PREVIEW_LIMIT: usize = 50; // scratch-gui addons/middle-click-popup/userscript.js:12 (`PREVIEW_LIMIT = 50`)
        let width = (viewport.width() * width_pct / 100.0)
            .clamp(POPUP_MIN_WIDTH, (viewport.width() - 16.0).max(POPUP_MIN_WIDTH));
        let max_height = (viewport.height() * max_height_pct / 100.0)
            .clamp(120.0, (viewport.height() - 60.0).max(120.0));
        // scratch-gui addons/middle-click-popup/userscript.js:122.
        let preview_scale = viewport.width() * 0.00005 + scale_pct / 100.0;
        let clamped_pos = pos2(
            popup
                .position
                .x
                .clamp(viewport.left() + 8.0, (viewport.right() - width - 16.0).max(viewport.left() + 8.0)),
            popup
                .position
                .y
                .clamp(viewport.top() + 8.0, (viewport.bottom() - max_height - 48.0).max(viewport.top() + 8.0)),
        );

        let mut chosen: Option<(&BlockChoice, Vec<(String, String)>)> = None;
        let mut closed = false;
        let mut entered_now = false;
        let result = egui::Area::new(id.with(self.insert_gen))
            .order(egui::Order::Foreground)
            .fixed_pos(clamped_pos)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    let search = ui.add(
                        TextEdit::singleline(&mut popup.query)
                            .id(id.with("query"))
                            .desired_width(width)
                            .return_key(None)
                            .lock_focus(true)
                            .hint_text("Start Typing..."),
                    );
                    if popup.autofocus {
                        search.request_focus();
                        popup.autofocus = false;
                    }
                    if search.changed() {
                        popup.selected = 0;
                    }
                    // `userscript.js:403-414`: Escape clears a non-empty query first and closes
                    // only on the next press.
                    if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                        if popup.query.is_empty() {
                            closed = true;
                        } else {
                            popup.query.clear();
                            popup.selected = 0;
                        }
                    }
                    let mut ranked: Vec<RankedChoice<'_>> = choices
                        .iter()
                        .filter_map(|choice| {
                            match_block_choice(&popup.query, choice).map(|m| RankedChoice {
                                choice,
                                score: m.score,
                                args: m.args,
                                preview: m.preview,
                            })
                        })
                        .collect();
                    ranked.sort_by_key(|r| r.score);
                    // userscript.js:156-174 lists every block for an empty query.
                    if !popup.query.trim().is_empty() {
                        ranked.truncate(PREVIEW_LIMIT);
                    }
                    if !ranked.is_empty() {
                        popup.selected = popup.selected.min(ranked.len() - 1);
                    } else {
                        popup.selected = 0;
                    }
                    if search.has_focus() && !ranked.is_empty() {
                        ctx.input_mut(|input| {
                            if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                                popup.selected = (popup.selected + 1) % ranked.len();
                            } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                                popup.selected = (popup.selected + ranked.len() - 1) % ranked.len();
                            }
                            if input.consume_key(Modifiers::NONE, Key::Enter) {
                                let item = &ranked[popup.selected];
                                chosen = Some((item.choice, item.args.clone()));
                                entered_now = true;
                            } else if input.consume_key(Modifiers::NONE, Key::Tab) {
                                popup.query.clone_from(&ranked[popup.selected].preview);
                            }
                        });
                    }
                    let preview_height: f32 = ranked.iter().map(|item| item.choice.preview_height).sum();
                    let target_h = (preview_height * preview_scale).min(max_height);
                    egui::ScrollArea::vertical()
                        .id_salt((id, self.insert_gen, ranked.len()))
                        .min_scrolled_height(target_h)
                        .max_height(max_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_min_width(width);
                            ui.spacing_mut().item_spacing.y = 0.0; // userscript.js:315 advances by getBlockHeight.
                            for (i, item) in ranked.iter().enumerate() {
                                let (row, response) = ui.allocate_exact_size(
                                    vec2(width, item.choice.preview_height * preview_scale),
                                    egui::Sense::click(),
                                );
                                if i == popup.selected {
                                    ui.painter().rect_filled(row, 0.0, MIDDLE_CLICK_SELECTION);
                                }
                                if ui.is_rect_visible(row) {
                                    paint_preview(
                                        ui.painter(),
                                        row,
                                        response.id,
                                        item.choice,
                                        &item.args,
                                        preview_scale,
                                    );
                                }
                                if response.clicked() {
                                    chosen = Some((item.choice, item.args.clone()));
                                }
                            }
                        });
                });
            });
        let screen_position = popup.position;
        let consume = !opening
            && ctx.input(|input| input.pointer.any_click())
            && result.response.clicked_elsewhere();
        // `userscript.js:417-422`: Enter always selects and closes, regardless of Shift. The popup
        // stays open only for a Shift+click mouse selection (`:430-443`).
        let shift_held = ctx.input(|input| input.modifiers.shift);
        let entered = entered_now;
        if closed || consume || (chosen.is_some() && (entered || !shift_held)) {
            self.insert = None;
        } else {
            rw_theme::register_foreground_popup(ctx, result.response.rect);
        }
        let (choice, args) = chosen?;
        Some(InsertBlock {
            opcode: choice.opcode.clone(),
            screen_position,
            args,
        })
    }

    pub fn needs_insert_choices(&self, ctx: &Context) -> bool {
        self.insert.is_some()
            || ctx.input(|input| {
                input.events.iter().any(|ev| {
                    matches!(
                        ev,
                        egui::Event::Key {
                            key: Key::Space,
                            pressed: true,
                            modifiers,
                            ..
                        } if modifiers.command || modifiers.ctrl
                    )
                })
            })
    }
}

pub fn paint_comment_preview(
    ui: &Ui,
    anchor: Rect,
    text: &str,
    opaque: bool,
    settings: &SettingsStore,
) {
    // scratch-gui addons/editor-comment-previews/userstyle.css:10-22,49
    const INNER_WIDTH: f32 = 184.0; // `width: calc(200px - 16px)` (userstyle.css:10)
    const PADDING: f32 = 8.0; // `padding: 8px` (userstyle.css:12)
    const FONT_SIZE: f32 = 12.0; // `font-size: 12px` (userstyle.css:15)
    const CORNER_RADIUS: u8 = 8; // `border-radius: 8px` (userstyle.css:22)
    const DEFAULT_TEXT_COLOR: Color32 = Color32::from_rgb(87, 94, 117); // `color: rgb(87, 94, 117)` (userstyle.css:19)
    // `rgb(255 255 255 / 90%)` = alpha 230 (userstyle.css:20), opaque = 255 (userstyle.css:49)
    let alpha = if opaque { 255 } else { 230 };
    let (fill, text_color, border) = if let Some(fields) = settings.field_colors() {
        let [r, g, b, _] = fields.comment.to_srgba_unmultiplied();
        (
            Color32::from_rgba_unmultiplied(r, g, b, alpha),
            fields.comment_text,
            Some(fields.comment_border),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, alpha), // userstyle.css:20,49
            DEFAULT_TEXT_COLOR,
            None,
        )
    };
    let galley = ui.painter().layout(
        text.to_owned(),
        egui::FontId::proportional(FONT_SIZE),
        text_color,
        INNER_WIDTH,
    );
    // `userscript.js:64-66`: `translate(mouseX + 8, mouseY + 8)`.
    let position = anchor.min + vec2(8.0, 8.0);
    let rect = Rect::from_min_size(position, galley.size() + vec2(PADDING * 2.0, PADDING * 2.0));
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id()));
    painter.rect_filled(rect, CORNER_RADIUS, fill);
    if let Some(border) = border {
        painter.rect_stroke(
            rect,
            CORNER_RADIUS,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }
    painter.galley(position + vec2(PADDING, PADDING), galley, text_color);
}

pub fn flyout_lock_icon(locked: bool) -> egui::Image<'static> {
    if locked {
        egui::Image::from_bytes(
            "bytes://addons/flyout-lock.svg",
            include_bytes!("../assets/icons/flyout-lock.svg").as_slice(),
        )
    } else {
        egui::Image::from_bytes(
            "bytes://addons/flyout-unlock.svg",
            include_bytes!("../assets/icons/flyout-unlock.svg").as_slice(),
        )
    }
}

/// Returns unused local variable/list IDs after the workspace supplies the
/// references from the selected sprite's complete block graph.
pub fn unused_locals<'a>(
    local_ids: impl IntoIterator<Item = &'a str>,
    referenced: &BTreeSet<&str>,
) -> Vec<&'a str> {
    local_ids
        .into_iter()
        .filter(|id| !referenced.contains(id))
        .collect()
}

#[cfg(test)]
struct FindCandidate<'a> {
    item: &'a FindItem,
    display: String,
    is_green_flag: bool,
}

/// Format a Scratch procedure `proccode` into human-readable display text for Find Bar,
/// replacing `%s` / `%n` slots with `(name)` / `()` and `%b` boolean slots with `<name>` / `<>`,
/// while unescaping `%%`, `\%s`, `\%n`, `\%b`, and `\%`.
pub fn format_proccode(proccode: &str, arg_names: &[&str]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut arg_index = 0usize;
    let bytes = proccode.as_bytes();
    let mut i = 0usize;

    let flush_current = |buf: &mut String, out: &mut Vec<String>| {
        for word in buf.split_whitespace() {
            out.push(word.to_owned());
        }
        buf.clear();
    };

    while i < bytes.len() {
        // Scratch escapes literal `%s` / `%b` / `%n` with backslash (`\%s`), and generic `\%`.
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'%' {
            current.push('%');
            i += 2;
            continue;
        }
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'%' => {
                    current.push('%');
                    i += 2;
                    continue;
                }
                b's' | b'n' => {
                    flush_current(&mut current, &mut parts);
                    let name = arg_names.get(arg_index).copied().unwrap_or("").trim();
                    arg_index += 1;
                    if name.is_empty() {
                        parts.push("()".to_owned());
                    } else {
                        parts.push(format!("({name})"));
                    }
                    i += 2;
                    continue;
                }
                b'b' => {
                    flush_current(&mut current, &mut parts);
                    let name = arg_names.get(arg_index).copied().unwrap_or("").trim();
                    arg_index += 1;
                    if name.is_empty() {
                        parts.push("<>".to_owned());
                    } else {
                        parts.push(format!("<{name}>"));
                    }
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        let ch = proccode[i..].chars().next().unwrap();
        current.push(ch);
        i += ch.len_utf8();
    }
    flush_current(&mut current, &mut parts);
    parts.join(" ")
}

/// Format a custom block definition entry using the active locale's `PROCEDURES_DEFINITION`
/// template (`"define %1"` in English, `"定義 %1"` in Japanese, suffix order where applicable).
pub fn format_procedure_define_label(proccode: &str, arg_names: &[&str]) -> String {
    let formatted = format_proccode(proccode, arg_names);
    localize_procedure_definition(&formatted)
}

fn localize_procedure_definition(proccode: &str) -> String {
    let template = rw_i18n::block_msg_or("PROCEDURES_DEFINITION", "define %1");
    if template.contains("%1") {
        template.replace("%1", proccode).trim().to_owned()
    } else if proccode.is_empty() {
        template.trim().to_owned()
    } else {
        format!("{} {proccode}", template.trim())
    }
}

/// Format any `FindItem` into the localized display label shown in the Find Bar dropdown.
pub fn format_find_label(item: &FindItem) -> String {
    match item.kind {
        FindKind::Define => {
            let raw = item
                .label
                .strip_prefix("define ")
                .unwrap_or(&item.label);
            // scratch-gui src/addons/addons/find-bar/userscript.js:264-273 uses getProcCode().
            localize_procedure_definition(raw)
        }
        FindKind::Broadcast => {
            let msg = rw_i18n::addon_msg_args("find-bar/event", &[("name", &item.label)]);
            if msg.is_empty() {
                format!("event {}", item.label)
            } else {
                msg
            }
        }
        FindKind::Variable => {
            let key = if item.detail == "VAR" {
                "find-bar/var-global"
            } else {
                "find-bar/var-local"
            };
            let msg = rw_i18n::addon_msg_args(key, &[("name", &item.label)]);
            if msg.is_empty() {
                format!("{} {}", if item.detail == "VAR" { "VAR" } else { "var" }, item.label)
            } else {
                msg
            }
        }
        FindKind::List => {
            let key = if item.detail == "LIST" {
                "find-bar/list-global"
            } else {
                "find-bar/list-local"
            };
            let msg = rw_i18n::addon_msg_args(key, &[("name", &item.label)]);
            if msg.is_empty() {
                format!("{} {}", if item.detail == "LIST" { "LIST" } else { "list" }, item.label)
            } else {
                msg
            }
        }
        FindKind::Event
        | FindKind::Block
        | FindKind::Costume
        | FindKind::Sound
        | FindKind::Sprite => item.label.clone(),
    }
}

fn is_green_flag_item(item: &FindItem) -> bool {
    if item.kind != FindKind::Event {
        return false;
    }
    let lower = item.label.to_lowercase();
    if lower.contains("green flag") || lower.contains("⚑") {
        return true;
    }
    let localized = rw_i18n::addon_msg("_general/blocks/green-flag");
    !localized.is_empty() && lower.contains(&localized.to_lowercase())
}

fn find_kind_order(item: &FindItem, is_green_flag: bool) -> u8 {
    if is_green_flag {
        return 0;
    }
    match item.kind {
        FindKind::Broadcast => 1,
        FindKind::Event => 2,
        FindKind::Define => 3,
        FindKind::Variable => {
            if item.detail == "VAR" {
                5
            } else {
                4
            }
        }
        FindKind::List => {
            if item.detail == "LIST" {
                7
            } else {
                6
            }
        }
        FindKind::Costume => 8,
        FindKind::Sound => 9,
        FindKind::Block => 10,
        FindKind::Sprite => 11,
    }
}

/// Find the UTF-8 byte range in `text` matching `query` case-insensitively without risking
/// byte-offset mismatches on multi-byte Unicode case folding.
fn find_case_insensitive_range(text: &str, needle: &str) -> Option<(usize, usize)> {
    if needle.is_empty() || text.is_empty() {
        return None;
    }
    if text.is_ascii() && needle.is_ascii() {
        let hay = text.as_bytes();
        let pat = needle.as_bytes();
        if pat.len() > hay.len() {
            return None;
        }
        return (0..=hay.len() - pat.len())
            .find(|&start| hay[start..start + pat.len()].eq_ignore_ascii_case(pat))
            .map(|start| (start, start + pat.len()));
    }
    let needle_lower: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_lower.is_empty() {
        return None;
    }
    let mut lowered_chars: Vec<char> = Vec::new();
    let mut char_byte_starts: Vec<usize> = Vec::new();
    let mut char_byte_ends: Vec<usize> = Vec::new();
    for (byte_idx, ch) in text.char_indices() {
        let byte_end = byte_idx + ch.len_utf8();
        for lower_ch in ch.to_lowercase() {
            lowered_chars.push(lower_ch);
            char_byte_starts.push(byte_idx);
            char_byte_ends.push(byte_end);
        }
    }
    if needle_lower.len() > lowered_chars.len() {
        return None;
    }
    (0..=lowered_chars.len() - needle_lower.len())
        .find(|&i| lowered_chars[i..i + needle_lower.len()] == needle_lower[..])
        .map(|i| (char_byte_starts[i], char_byte_ends[i + needle_lower.len() - 1]))
}

fn find_highlight_range(text: &str, query: &str) -> Option<(usize, usize)> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(range) = find_case_insensitive_range(text, trimmed) {
        return Some(range);
    }
    trimmed
        .split_whitespace()
        .find_map(|term| find_case_insensitive_range(text, term))
}

/// The filtered, sorted dropdown rows for `query`, borrowing the source items.
///
/// This is the non-caching path kept for tests; the live dropdown uses `FindCache` instead.
#[cfg(test)]
fn matching_find<'a>(query: &str, items: &'a [FindItem]) -> Vec<FindCandidate<'a>> {
    let lowered = query.to_lowercase();
    build_find_rows(items)
        .into_iter()
        .filter(|row| find_row_matches(&lowered, row, &items[row.item]))
        .map(|row| FindCandidate {
            item: &items[row.item],
            display: row.display,
            is_green_flag: row.is_green_flag,
        })
        .collect()
}

/// Rows of the Find Bar dropdown, sorted like `find-bar/userscript.js:255-282,745-780`
/// (`BlockItem` order: green flag, broadcasts, events, defines, variables, lists, blocks).
///
/// This is the per-project half of [`matching_find`]: it formats and sorts every item once, so
/// the per-frame renderer only has to walk the already-sorted rows.
fn build_find_rows(items: &[FindItem]) -> Vec<FindRow> {
    let mut keyed: Vec<(FindRow, u8, String)> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let display = format_find_label(item);
            let lower = display.to_lowercase();
            let is_green_flag = is_green_flag_item(item);
            let order = find_kind_order(item, is_green_flag);
            let sort_key = if matches!(item.kind, FindKind::Costume | FindKind::Sound) {
                String::new()
            } else {
                lower.clone()
            };
            (
                FindRow {
                    item: index,
                    display,
                    lower,
                    is_green_flag,
                },
                order,
                sort_key,
            )
        })
        .collect();
    keyed.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));
    keyed.into_iter().map(|(row, _, _)| row).collect()
}

/// Whether `query` (already lower-cased) keeps a row in the dropdown.
///
/// `find-bar/userscript.js:87-115` hides a row whose lower-cased label does not contain the
/// query; the fuzzy pass keeps Scratch Addons' `BlockItem` scoring for the remaining rows.
fn find_row_matches(query: &str, row: &FindRow, item: &FindItem) -> bool {
    let trimmed = query.trim();
    trimmed.is_empty()
        || row.lower.contains(trimmed)
        || match_score(trimmed, [&row.display[..], &item.label[..], &item.detail[..]]).is_some()
}

fn find_focus_matches(focus: &FindFocus, item: &FindItem) -> bool {
    let matches = |location: &Location| match (focus, location) {
        (FindFocus::Block(id), Location::Block { block, .. }) => block == id,
        (FindFocus::Variable(id), Location::Block { block, .. }) => block == id,
        _ => false,
    };
    matches(&item.location) || item.instances.iter().any(matches)
}

fn match_score<'a>(query: &str, values: impl IntoIterator<Item = &'a str>) -> Option<usize> {
    let terms: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    let values: Vec<_> = values.into_iter().map(str::to_lowercase).collect();
    terms
        .iter()
        .map(|term| values.iter().filter_map(|value| value.find(term)).min())
        .sum()
}

fn tokenize_query(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in query.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
                tokens.push(std::mem::take(&mut current));
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

struct ChoiceMatch {
    score: usize,
    args: Vec<(String, String)>,
    preview: String,
}

struct RankedChoice<'a> {
    choice: &'a BlockChoice,
    score: usize,
    args: Vec<(String, String)>,
    preview: String,
}

fn match_block_choice(query: &str, choice: &BlockChoice) -> Option<ChoiceMatch> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Some(ChoiceMatch {
            score: 0,
            args: Vec::new(),
            preview: choice.label.clone(),
        });
    }

    let tokens = tokenize_query(trimmed);
    if tokens.is_empty() {
        return Some(ChoiceMatch {
            score: 0,
            args: Vec::new(),
            preview: choice.label.clone(),
        });
    }

    // 1. Try structured template matching (supports arguments like "move 42", "say hello for 3",
    // "turn right 90", "turn ↻ 90", "set x to -50").
    if !choice.parts.is_empty() {
        // Flatten literals into word-level expectations while keeping Input slots intact.
        enum Slot<'a> {
            Word(String),
            Input {
                name: &'a str,
                options: &'a [String],
            },
        }
        let mut slots: Vec<Slot<'_>> = Vec::new();
        for part in &choice.parts {
            match part {
                ChoicePart::Literal(lit) => {
                    for w in lit.split_whitespace() {
                        slots.push(Slot::Word(w.to_lowercase()));
                    }
                }
                ChoicePart::Input { name, options, .. } => {
                    slots.push(Slot::Input {
                        name: name.as_str(),
                        options: options.as_slice(),
                    });
                }
            }
        }
        let lower_aliases: Vec<String> = choice.aliases.iter().map(|a| a.to_lowercase()).collect();

        let mut token_idx = 0usize;
        let mut slot_idx = 0usize;
        let mut args: Vec<(String, String)> = Vec::new();
        let mut literal_matches = 0usize;
        let mut score = 0usize;

        while token_idx < tokens.len() && slot_idx < slots.len() {
            let tok = &tokens[token_idx];
            let tok_lower = tok.to_lowercase();
            match &slots[slot_idx] {
                Slot::Word(word) => {
                    let alias_hit = (word == "↻" || word == "↺" || word == "green" || word == "flag")
                        && lower_aliases
                            .iter()
                            .any(|a| a == &tok_lower || a.starts_with(&tok_lower));
                    if word == &tok_lower || alias_hit {
                        literal_matches += 1;
                        token_idx += 1;
                        slot_idx += 1;
                    } else if word.starts_with(&tok_lower) {
                        literal_matches += 1;
                        score += 2;
                        token_idx += 1;
                        slot_idx += 1;
                    } else if word.contains(&tok_lower) {
                        literal_matches += 1;
                        score += 5;
                        token_idx += 1;
                        slot_idx += 1;
                    } else {
                        // Allow skipping an optional literal word only if a later slot matches.
                        slot_idx += 1;
                        score += 4;
                    }
                }
                Slot::Input { name, options } => {
                    // Check if this token actually matches the NEXT literal word instead of being an argument
                    let matches_next_word = slots.get(slot_idx + 1).is_some_and(|next| {
                        matches!(next, Slot::Word(w) if w == &tok_lower || w.starts_with(&tok_lower))
                    });
                    if matches_next_word {
                        slot_idx += 1;
                        continue;
                    }
                    // If this is a dropdown with options, resolve prefix/contains match if possible
                    let resolved = if !options.is_empty() {
                        options
                            .iter()
                            .find(|opt| opt.eq_ignore_ascii_case(tok))
                            .or_else(|| {
                                options
                                    .iter()
                                    .find(|opt| opt.to_lowercase().starts_with(&tok_lower))
                            })
                            .or_else(|| {
                                options
                                    .iter()
                                    .find(|opt| opt.to_lowercase().contains(&tok_lower))
                            })
                            .cloned()
                            .unwrap_or_else(|| tok.clone())
                    } else {
                        tok.clone()
                    };
                    args.push(((*name).to_owned(), resolved));
                    token_idx += 1;
                    slot_idx += 1;
                    score += 1;
                }
            }
        }

        // If extra tokens remain after filling a string/text input at the end (e.g. "say hello world"),
        // append them to the last argument if there are no remaining literal words matching them.
        if token_idx < tokens.len() && literal_matches > 0 && !args.is_empty() {
            let last_name = args.last().map(|(n, _)| n.clone());
            if let Some(last_name) = last_name {
                let is_text_input = choice.parts.iter().any(|p| {
                    matches!(p, ChoicePart::Input { name, options, .. } if name == &last_name && options.is_empty())
                });
                if is_text_input {
                    let extra = tokens[token_idx..].join(" ");
                    if let Some((_, val)) = args.last_mut() {
                        val.push(' ');
                        val.push_str(&extra);
                    }
                    token_idx = tokens.len();
                }
            }
        }

        if token_idx == tokens.len() && literal_matches > 0 {
            let preview = format_choice_preview(choice, &args);
            return Some(ChoiceMatch {
                score,
                args,
                preview,
            });
        }
    }

    // 2. Fallback: fuzzy substring match across label, aliases, opcode, and category.
    let mut search_fields: Vec<&str> = vec![
        choice.label.as_str(),
        choice.opcode.as_str(),
        choice.category.as_str(),
    ];
    for alias in &choice.aliases {
        search_fields.push(alias.as_str());
    }
    match_score(trimmed, search_fields).map(|s| ChoiceMatch {
        score: s + 20,
        args: Vec::new(),
        preview: choice.label.clone(),
    })
}

fn format_choice_preview(choice: &BlockChoice, args: &[(String, String)]) -> String {
    if choice.parts.is_empty() || args.is_empty() {
        return choice.label.clone();
    }
    choice
        .parts
        .iter()
        .map(|part| match part {
            ChoicePart::Literal(text) => text.clone(),
            ChoicePart::Input { name, default, .. } => {
                let val = args
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or(default.as_str());
                if val.is_empty() {
                    "()".to_owned()
                } else {
                    format!("({val})")
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub struct ScriptBounds<'a> {
    /// Block id of the top block in workspace order (`Blockly.Workspace.getTopBlocks()`,
    /// `scratch-blocks/core/workspace.js:190-205`).
    pub id: &'a str,
    pub position: Pos2,
    pub size: egui::Vec2,
    /// `Math.max(heightWidth.width, maxWidths[block.id])` from the top-comment pass
    /// (`DevTools.js:338-359`).
    pub width_with_comments: f32,
    pub orphan_reporter: bool,
}

/// What `cleanUp()` did with uncoupled reporter/value blocks.
///
/// `DevTools.js:200-212`: with orphans present and no `makeSpaceForBlock`, TurboWarp asks
/// `confirm(msg("orphaned"))` and either deletes them all or keeps them in their own column.
/// "Make Space" (`doCleanUp(block)`) skips the question and leaves them where they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrphanAction {
    /// `confirm()` was accepted: dispose every orphaned reporter.
    Delete,
    /// `confirm()` was declined: keep them in the leftmost column.
    KeepColumn,
    /// "Make Space" or no orphans: they do not move.
    Leave,
}

pub struct CleanUp<'a> {
    /// Final `(top block id, world position)` for every stack that stays on the canvas.
    pub moves: Vec<(&'a str, Pos2)>,
    /// Orphaned reporter ids the caller must dispose (only when [`OrphanAction::Delete`]).
    pub orphan_reporters: Vec<&'a str>,
    /// Whether the orphans were deleted, or kept as the leftmost column.
    pub orphan_action: OrphanAction,
}

/// Port of `scratch-gui addons/editor-devtools/DevTools.js:194-283` `doCleanUp()`.
///
/// `scripts` must be in `Workspace.getTopBlocks()` order (`DevTools.js:330`); the running column
/// average (`:374-380`) makes column assignment order-dependent, so a different order produces a
/// different layout even though the stacks are the same.
///
/// `make_space_for` mirrors `doCleanUp(block)`: the target stack gets `extraWidth = 380` and
/// `extraHeight = 480` (`:225-226,236`) and orphan reporters are never deleted (`:200`).
pub fn clean_up<'a>(
    scripts: &[ScriptBounds<'a>],
    make_space_for: Option<&str>,
    orphan_action: OrphanAction,
) -> CleanUp<'a> {
    let mut orphans: Vec<&ScriptBounds<'a>> = Vec::new();
    // `DevTools.js:362-364`: `{ x: -999999, count: 0, blocks: [] }`.
    let mut columns: Vec<(f32, usize, Vec<&ScriptBounds<'a>>)> = Vec::new();
    for script in scripts {
        if script.orphan_reporter {
            // `DevTools.js:376-379` (`separateOrphans && isBlockAnOrphan`).
            orphans.push(script);
            continue;
        }
        let x = script.position.x;
        // `DevTools.js:371-390`: the *nearest* column, but only if its centre is within
        // `TOLERANCE = 256` (`:368`). The loop keeps `<` (`:386`) and starts `bestError` at
        // TOLERANCE, so a tie keeps the earlier column.
        let mut best: Option<usize> = None;
        let mut best_error = 256.0;
        for (index, (center, _, _)) in columns.iter().enumerate() {
            let error = (x - *center).abs();
            if error < best_error {
                best_error = error;
                best = Some(index);
            }
        }
        if let Some(index) = best {
            // `DevTools.js:375-381`: `col.x = (col.x * col.count + position.x) / ++col.count`.
            let (center, count, column) = &mut columns[index];
            *count += 1;
            *center = (*center * (*count as f32 - 1.0) + x) / *count as f32;
            column.push(script);
        } else {
            columns.push((x, 1, vec![script]));
        }
    }
    // `DevTools.js:403`: `cols.sort((a, b) => a.x - b.x)`.
    columns.sort_by(|a, b| a.0.total_cmp(&b.0));
    // `DevTools.js:404-406`: `col.blocks.sort(... y ...)` inside each column.
    let columns: Vec<Vec<&ScriptBounds<'a>>> = columns
        .into_iter()
        .map(|(_, _, mut column)| {
            column.sort_by(|a, b| a.position.y.total_cmp(&b.position.y));
            column
        })
        .collect();

    // `DevTools.js:200-212`. Whether the orphans are deleted or kept is the caller's confirm()
    // result; the layout only needs to know whether they occupy the leading column.
    let mut moves: Vec<(&'a str, Pos2)> = Vec::with_capacity(scripts.len());
    let mut x = 48.0; // `DevTools.js:216` (`let cursorX = 48`)
    // `DevTools.js:212` unshifts the orphan pseudo-column *after* the real columns are sorted,
    // so it is always leftmost and its blocks keep `getTopBlocks()` order.
    let orphan_column = matches!(orphan_action, OrphanAction::KeepColumn);
    let columns = if orphan_column {
        std::iter::once(orphans.clone())
            .chain(columns.into_iter())
            .collect()
    } else {
        columns
    };
    for column in columns {
        let mut y = 64.0; // `DevTools.js:221` (`let cursorY = 64`)
        let mut width: f32 = 0.0;
        for script in column {
            let space = Some(script.id) == make_space_for;
            moves.push((script.id, pos2(x, y)));
            y += script.size.y + if space { 480.0 } else { 72.0 }; // `DevTools.js:230-231`
            let extra_width = if space { 380.0 } else { 0.0 }; // `DevTools.js:225`
            width = width.max((script.size.x + extra_width).max(script.width_with_comments));
        }
        x += width + 96.0; // `DevTools.js:238` (`cursorX += maxWidth + 96`)
    }
    let orphan_reporters = if matches!(orphan_action, OrphanAction::Delete) {
        orphans.into_iter().map(|script| script.id).collect()
    } else {
        Vec::new()
    };
    CleanUp {
        moves,
        orphan_reporters,
        orphan_action,
    }
}

/// Draw below the Scratch hue, saturation and brightness controls. The caller
/// applies the returned input with the same change event as a slider edit.
pub fn hex_color_input(
    ui: &mut Ui,
    settings: &SettingsStore,
    id: Id,
    color: Color32,
    theme: &Theme,
) -> Option<Color32> {
    if !settings.enabled("color-picker") {
        return None;
    }
    // scratch-gui addons/color-picker/style.css:5-7,14-32,35-49.
    const SIDE_MARGIN: f32 = 8.0;
    const SWATCH_WIDTH: f32 = 48.0;
    const HEIGHT: f32 = 32.0;
    const ROW_WIDTH: f32 = 150.0;
    const RADIUS: u8 = 16;
    let rtl = rw_i18n::is_rtl();
    let (row, _) = ui.allocate_exact_size(
        vec2(ROW_WIDTH + 2.0 * SIDE_MARGIN, HEIGHT + 2.0 * SIDE_MARGIN),
        egui::Sense::hover(),
    );
    let content = row.shrink(SIDE_MARGIN);
    let split = if rtl {
        content.right() - SWATCH_WIDTH
    } else {
        content.left() + SWATCH_WIDTH
    };
    let left = Rect::from_min_max(content.min, pos2(split, content.bottom()));
    let right = Rect::from_min_max(pos2(split, content.top()), content.max);
    let (swatch, input) = if rtl { (right, left) } else { (left, right) };
    let radius = if rtl {
        CornerRadius {
            nw: RADIUS,
            sw: RADIUS,
            ne: 0,
            se: 0,
        }
    } else {
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: RADIUS,
            se: RADIUS,
        }
    };

    // color-picker/style.css:14-25,35-42 leaves the native color input's
    // ButtonFace background in place (Chromium layout_theme.cc).
    let face = match theme.color_scheme {
        Mode::Light => Color32::from_gray(239),
        Mode::Dark => Color32::from_gray(107),
    };
    let swatch_radius = CornerRadius {
        nw: radius.ne,
        sw: radius.se,
        ne: radius.nw,
        se: radius.sw,
    };
    ui.painter().rect_filled(swatch, swatch_radius, face);

    // Chromium's color input swatch has a 1px #777 border. Its 4px
    // vertical inset and the horizontal padding come from style.css:18-20
    // and Chromium's color input swatch wrapper.
    let inset = if rtl { 6.4 } else { 9.6 };
    let swatch = Rect::from_min_size(
        swatch.min + vec2(inset, 4.0),
        vec2(SWATCH_WIDTH - 16.0, HEIGHT - 8.0),
    );
    ui.painter().rect(
        swatch,
        CornerRadius::ZERO,
        color,
        Stroke::new(1.0, Color32::from_gray(119)),
        StrokeKind::Inside,
    );

    // scratch-gui components/forms/input.css:4-22,35-42.
    let focused = ui.memory(|memory| memory.has_focus(id));
    if focused {
        ui.painter().rect_stroke(
            input,
            radius,
            Stroke::new(4.0, theme.looks_transparent),
            StrokeKind::Outside,
        );
    }
    ui.painter().rect(
        input,
        radius,
        theme.input_background,
        Stroke::new(
            1.0,
            if focused || ui.rect_contains_pointer(input) {
                theme.looks_secondary
            } else {
                theme.ui_black_transparent
            },
        ),
        StrokeKind::Inside,
    );
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    let previous_draft = ui.data_mut(|data| data.remove_temp::<String>(id));
    let was_edited = previous_draft.is_some();
    let mut draft = previous_draft.unwrap_or_else(|| format!("#{r:02x}{g:02x}{b:02x}"));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(input));
    let response = child.add(
        TextInput::unframed(
            &mut draft,
            input.shrink2(vec2(13.0, 0.0)),
            TextStyle::gui(10.0).bold(),
            theme.text_primary,
        )
        .id(id)
        // The userscript builds a DOM `<input placeholder="hex color">`
        // (addons/color-picker/code-editor.js:54) and `addons-l10n/en.json:110` is exactly
        // `"hex color"`. A DOM placeholder stays visible while the field is focused, so the hint
        // must not be suppressed once focus lands on the input — that is what made the label
        // disappear as soon as the last hex digit was deleted.
        .hint_text(rw_i18n::addon_msg_or("color-picker/hex", "hex color"))
        .hint_when_focused(),
    );

    // color-picker/code-editor.js:60-64 applies text on change. TextEdit
    // loses focus on both Enter and blur.
    if was_edited || response.changed() {
        let clicked_away = ui.input(|state| {
            state.pointer.any_pressed()
                && state.pointer.interact_pos().is_some_and(|pos| !input.contains(pos))
        });
        if response.lost_focus() || (response.has_focus() && clicked_away) {
            return parse_hex_color(&draft);
        }
        if response.has_focus() {
            ui.data_mut(|data| data.insert_temp(id, draft));
        }
    }
    None
}

fn parse_hex_color(value: &str) -> Option<Color32> {
    let value = value.strip_prefix('#').unwrap_or(value);
    if !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(value, 16).ok()?;
    match value.len() {
        3 => Some(Color32::from_rgb(
            ((rgb >> 8) as u8) * 17,
            (((rgb >> 4) & 15) as u8) * 17,
            ((rgb & 15) as u8) * 17,
        )),
        6 => Some(Color32::from_rgb(
            (rgb >> 16) as u8,
            (rgb >> 8) as u8,
            rgb as u8,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_i18n::test_util::with_locale;

    fn script<'a>(id: &'a str, x: f32, y: f32, w: f32, h: f32, orphan: bool) -> ScriptBounds<'a> {
        ScriptBounds {
            id,
            position: pos2(x, y),
            size: vec2(w, h),
            width_with_comments: w,
            orphan_reporter: orphan,
        }
    }

    /// The cleanup must put the same stacks in the same columns as `DevTools.js:320-406` and lay
    /// each column out exactly like `doCleanUp` (`:214-239`).
    #[test]
    fn clean_up_matches_upstream_column_layout() {
        let scripts = [
            // Column A (x≈0): three stacks, sorted by y.
            script("a", 0.0, 300.0, 120.0, 100.0, false),
            script("b", 20.0, 100.0, 200.0, 150.0, false),
            script("c", -10.0, 500.0, 80.0, 60.0, false),
            // Column B (x≈600).
            script("d", 600.0, 200.0, 320.0, 400.0, false),
            script("e", 640.0, 60.0, 150.0, 90.0, false),
        ];
        let plan = clean_up(&scripts, None, OrphanAction::Leave);
        // Column centres average to ~0 and ~613, both > 256 apart, so they stay two columns.
        assert_eq!(plan.orphan_action, OrphanAction::Leave);
        assert!(plan.orphan_reporters.is_empty());
        let at = |id: &str| {
            plan.moves
                .iter()
                .find(|(move_id, _)| *move_id == id)
                .map(|(_, position)| *position)
                .expect("stack has a target position")
        };
        // Column A starts at `cursorX = 48`, first stack at `cursorY = 64`
        // (`DevTools.js:216,221`), then `y += height + 72` (`:230`).
        assert_eq!(at("b"), pos2(48.0, 64.0));
        assert_eq!(at("a"), pos2(48.0, 64.0 + 150.0 + 72.0));
        assert_eq!(at("c"), pos2(48.0, 64.0 + 150.0 + 72.0 + 100.0 + 72.0));
        // Column B starts after A's widest stack (`max(120,200,80) = 200`) plus 96 (`:238`).
        assert_eq!(at("e"), pos2(48.0 + 200.0 + 96.0, 64.0));
        assert_eq!(at("d"), pos2(48.0 + 200.0 + 96.0, 64.0 + 90.0 + 72.0));
        // Only the five stacks moved.
        assert_eq!(plan.moves.len(), 5);
    }

    /// The column average is order-dependent (`DevTools.js:374-380`), which is why the caller
    /// must pass `getTopBlocks()` order. A stack 200px from both clusters joins whichever one is
    /// visited first, and the resulting columns are laid out differently.
    #[test]
    fn clean_up_column_average_follows_the_input_order() {
        let left = || {
            [
                script("a1", 0.0, 0.0, 100.0, 50.0, false),
                script("a2", 0.0, 80.0, 100.0, 50.0, false),
            ]
        };
        let right = || {
            [
                script("b1", 400.0, 0.0, 100.0, 50.0, false),
                script("b2", 400.0, 80.0, 100.0, 50.0, false),
            ]
        };
        let mid = || [script("m", 200.0, 0.0, 100.0, 50.0, false)];

        let mut left_first: Vec<ScriptBounds> = Vec::new();
        left_first.extend(left());
        left_first.extend(right());
        left_first.extend(mid());
        let mut right_first: Vec<ScriptBounds> = Vec::new();
        right_first.extend(right());
        right_first.extend(left());
        right_first.extend(mid());

        let x_of = |plan: &CleanUp, id: &str| {
            plan.moves
                .iter()
                .find(|(name, _)| *name == id)
                .map(|(_, p)| p.x)
                .expect("stack laid out")
        };
        // Left cluster absorbs `m` first, then the right cluster starts a fresh column at 000.
        let a = clean_up(&left_first, None, OrphanAction::Leave);
        assert!(
            (x_of(&a, "a1") - x_of(&a, "m")).abs() < 0.01,
            "m joins the left column"
        );
        // Reversed input makes `m` join the right cluster instead, moving the whole layout.
        let b = clean_up(&right_first, None, OrphanAction::Leave);
        assert!(
            (x_of(&b, "b1") - x_of(&b, "m")).abs() < 0.01,
            "reversed input makes m join the right column"
        );
        assert_ne!(
            (x_of(&a, "m"), x_of(&a, "b1")),
            (x_of(&b, "m"), x_of(&b, "b1")),
            "the two orders must produce different layouts"
        );
    }

    /// `DevTools.js:200-212`: uncoupled reporters are deleted after `confirm()` accepts, or kept
    /// in a leading column when it declines — never silently left where they were.
    #[test]
    fn clean_up_orphan_reporters_follow_the_confirm_answer() {
        let scripts = [
            script("hat", 100.0, 100.0, 120.0, 80.0, false),
            script("loose1", 400.0, 300.0, 60.0, 40.0, true),
            script("loose2", 700.0, 100.0, 60.0, 40.0, true),
        ];

        let deleted = clean_up(&scripts, None, OrphanAction::Delete);
        assert_eq!(deleted.orphan_action, OrphanAction::Delete);
        assert_eq!(deleted.orphan_reporters, vec!["loose1", "loose2"]);
        // The remaining stack still starts at the canonical origin.
        assert_eq!(deleted.moves, vec![("hat", pos2(48.0, 64.0))]);

        let kept = clean_up(&scripts, None, OrphanAction::KeepColumn);
        assert_eq!(kept.orphan_action, OrphanAction::KeepColumn);
        assert!(kept.orphan_reporters.is_empty());
        // Orphans form the leftmost column in `getTopBlocks()` order (not sorted by y:
        // `DevTools.js:212` unshifts the pseudo-column after the real columns sort).
        assert_eq!(
            kept.moves,
            vec![
                ("loose1", pos2(48.0, 64.0)),
                ("loose2", pos2(48.0, 64.0 + 40.0 + 72.0)),
                ("hat", pos2(48.0 + 60.0 + 96.0, 64.0)),
            ]
        );

        // "Make Space" (`doCleanUp(block)`) never asks: the orphans stay in place.
        let made_space = clean_up(&scripts, Some("hat"), OrphanAction::Leave);
        assert_eq!(made_space.orphan_action, OrphanAction::Leave);
        assert!(made_space.orphan_reporters.is_empty());
        assert_eq!(made_space.moves, vec![("hat", pos2(48.0, 64.0))]);
    }

    /// "Make Space" reserves `extraWidth = 380`/`extraHeight = 480` around the target stack
    /// (`DevTools.js:225-226`).
    #[test]
    fn clean_up_make_space_reserves_extra_room() {
        let scripts = [
            script("first", 0.0, 0.0, 100.0, 60.0, false),
            script("target", 0.0, 200.0, 150.0, 80.0, false),
            script("last", 0.0, 400.0, 90.0, 50.0, false),
        ];
        let plan = clean_up(&scripts, Some("target"), OrphanAction::Leave);
        let at = |id: &str| {
            plan.moves
                .iter()
                .find(|(move_id, _)| *move_id == id)
                .map(|(_, position)| *position)
                .expect("stack has a target position")
        };
        assert_eq!(at("first"), pos2(48.0, 64.0));
        // `64 + 60 + 72` puts the target at the ordinary slot; `480` then pushes `last` down.
        assert_eq!(at("target"), pos2(48.0, 64.0 + 60.0 + 72.0));
        assert_eq!(
            at("last"),
            pos2(48.0, 64.0 + 60.0 + 72.0 + 80.0 + 480.0)
        );
    }

    /// Running the cleanup on its own output must not move anything: this is the "an already
    /// cleaned project moves when run again" report. The reported regression was full-width
    /// stacks plus an orphaned reporter, so cover that shape: delete the orphan on the first run
    /// (the default answer), then run again and assert nothing moves.
    #[test]
    fn clean_up_of_a_cleaned_layout_is_stable() {
        let scripts = [
            script("wide", 0.0, 0.0, 500.0, 900.0, false),
            script("mid", 300.0, 0.0, 320.0, 400.0, false),
            script("tail", 68.0, 1000.0, 380.0, 60.0, false),
            // An uncoupled reporter used to add a phantom leftmost column on every run.
            script("loose", 1200.0, 0.0, 60.0, 40.0, true),
        ];
        let first = clean_up(&scripts, None, OrphanAction::Delete);
        assert_eq!(first.orphan_reporters, vec!["loose"]);
        // Rebuild the cleaned layout (minus the deleted orphan) with the same sizes and order, so
        // the second pass sees exactly what the first one produced.
        let moved: Vec<ScriptBounds> = first
            .moves
            .iter()
            .map(|(id, at)| {
                let source = scripts.iter().find(|s| s.id == *id).expect("known stack");
                script(*id, at.x, at.y, source.size.x, source.size.y, false)
            })
            .collect();
        let second = clean_up(&moved, None, OrphanAction::Leave);
        assert_eq!(
            second.moves, first.moves,
            "a second cleanup must not move an already cleaned layout"
        );
        // And a third run is still a no-op.
        let thrice: Vec<ScriptBounds> = second
            .moves
            .iter()
            .map(|(id, at)| {
                let source = moved.iter().find(|s| s.id == *id).expect("known stack");
                script(*id, at.x, at.y, source.size.x, source.size.y, false)
            })
            .collect();
        assert_eq!(clean_up(&thrice, None, OrphanAction::Leave).moves, first.moves);
    }

    /// Keeping orphaned reporters used to be unconditional, which inserted a phantom leftmost
    /// column and pushed every other stack right on every run; that is what made a cleaned
    /// project move again. Deleting them (the default answer to the prompt) leaves the layout
    /// stable across runs.
    #[test]
    fn orphan_reporters_deleted_once_do_not_shift_columns_on_the_next_run() {
        let with_orphan = [
            script("hat", 0.0, 0.0, 300.0, 200.0, false),
            script("loose", 400.0, 300.0, 60.0, 40.0, true),
        ];
        let deleted = clean_up(&with_orphan, None, OrphanAction::Delete);
        assert_eq!(deleted.orphan_reporters, vec!["loose"]);
        assert_eq!(deleted.moves, vec![("hat", pos2(48.0, 64.0))]);
        // After the orphan is gone the same layout cleans up to the same place.
        let remaining = [script(
            "hat",
            deleted.moves[0].1.x,
            deleted.moves[0].1.y,
            300.0,
            200.0,
            false,
        )];
        let again = clean_up(&remaining, None, OrphanAction::Leave);
        assert_eq!(again.moves, deleted.moves);
    }

    fn dummy_item(label: &str, detail: &str, kind: FindKind) -> FindItem {
        let loc = Location::Block {
            target: "t1".into(),
            block: format!("b_{label}"),
        };
        FindItem {
            label: label.into(),
            detail: detail.into(),
            kind,
            location: loc.clone(),
            instances: vec![loc],
        }
    }

    /// The dropdown rows (formatted label, order, query filter, layout) are memoized, so a
    /// frame-by-frame redraw must not rebuild them, but any real input change must.
    #[test]
    fn find_rows_are_cached_and_invalidated_by_query_source_and_locale() {
        with_locale("en", || {
            let ctx = egui::Context::default();
            Theme::new(Mode::Dark, rw_theme::Accent::Red, BlockTheme::Three).install(&ctx);
            let mut addons = BlockAddons::default();
            let items = vec![
                dummy_item("when green flag clicked", "event", FindKind::Event),
                dummy_item("move 10 steps", "Motion", FindKind::Block),
                dummy_item("turn 15 degrees", "Motion", FindKind::Block),
            ];

            // Empty query: every item is a row, in `BlockItem` order.
            assert!(addons.ensure_find_cache(&items));
            let first_rows = addons.find_cache.rows.len();
            assert_eq!(first_rows, items.len());
            assert_eq!(addons.find_cache.visible.len(), items.len());
            // Repeating with the same inputs is a no-op (no rebuild), which is what makes an idle
            // open dropdown cheap.
            assert!(!addons.ensure_find_cache(&items));

            // Typing filters without rebuilding the row list.
            addons.find_query = "turn".into();
            assert!(addons.ensure_find_cache(&items));
            assert_eq!(addons.find_cache.rows.len(), first_rows);
            assert_eq!(addons.find_cache.visible, vec![2]);

            // Clearing it restores every row.
            addons.find_query.clear();
            assert!(addons.ensure_find_cache(&items));
            assert_eq!(addons.find_cache.visible.len(), items.len());

            // A changed project (different items) rebuilds the rows.
            let more: Vec<FindItem> = items
                .iter()
                .map(|item| dummy_item(&item.label, &item.detail, item.kind))
                .chain(std::iter::once(dummy_item("new hat", "event", FindKind::Event)))
                .collect();
            assert!(addons.ensure_find_cache(&more));
            assert_eq!(addons.find_cache.rows.len(), more.len());

            // Switching language relabels the rows, so the cache must be dropped even though the
            // item list is byte-identical.
            assert!(!addons.ensure_find_cache(&more), "settled before the switch");
            assert!(rw_i18n::set_locale_code("ja"));
            assert!(
                addons.ensure_find_cache(&more),
                "a message-table change must invalidate the row cache"
            );
        });
    }

    /// Only the rows the scroll area paints get a text layout.
    #[test]
    fn find_row_layouts_are_measured_once_per_visible_width() {
        with_locale("en", || {
            let ctx = egui::Context::default();
            Theme::new(Mode::Dark, rw_theme::Accent::Red, BlockTheme::Three).install(&ctx);
            // Fonts only exist after the first frame.
            ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
            let mut addons = BlockAddons::default();
            let items: Vec<FindItem> = (0..200)
                .map(|i| dummy_item(&format!("define block_number_{i} %s"), "define", FindKind::Define))
                .collect();
            addons.ensure_find_cache(&items);
            let style = TextStyle::gui(12.0).bold();

            // First paint measures the requested row.
            let first_w = addons.find_row_text(&ctx, 0, 120.0, style).layout.size.x;
            assert!(first_w <= 120.0 + 0.01);
            assert_eq!(addons.find_cache.layouts.len(), 1);
            // A later frame at the same width reuses the measurement.
            let again_w = addons.find_row_text(&ctx, 0, 120.0, style).layout.size.x;
            assert_eq!(again_w, first_w);
            assert_eq!(
                addons.find_cache.layouts.len(),
                1,
                "the same row at the same width must not be re-measured"
            );
            // A different width (e.g. the carousel appearing) is a separate entry.
            addons.find_row_text(&ctx, 0, 90.0, style);
            assert_eq!(addons.find_cache.layouts.len(), 2);
            // Rows that are never painted never cost a layout.
            assert!(addons.find_cache.layouts.len() < items.len());
        });
    }

    #[test]
    fn find_placeholder_uses_the_browser_color_and_opacity() {
        assert_eq!(
            parse_placeholder_color("rgb(9, 15, 21)", "1"),
            Some(Color32::from_rgb(9, 15, 21))
        );
        assert_eq!(
            parse_placeholder_color("rgba(9, 15, 21, 0.8)", "0.5"),
            Some(Color32::from_rgba_unmultiplied(9, 15, 21, 102)),
        );
    }

    #[test]
    fn format_proccode_single_bool_with_and_without_arg_name() {
        assert_eq!(format_proccode("!!! Shutter %b", &["a"]), "!!! Shutter <a>");
        assert_eq!(format_proccode("!!! Shutter %b", &[]), "!!! Shutter <>");
    }

    #[test]
    fn format_proccode_string_number_boolean_multi_arg() {
        assert_eq!(
            format_proccode(
                "move %n steps to %s if %b",
                &["steps", "target", "fast"]
            ),
            "move (steps) steps to (target) if <fast>"
        );
        assert_eq!(
            format_proccode("move %n steps to %s if %b", &["steps"]),
            "move (steps) steps to () if <>"
        );
        assert_eq!(
            format_proccode("say %s for %n secs", &[]),
            "say () for () secs"
        );
    }

    #[test]
    fn format_proccode_escaped_percents_and_unicode() {
        assert_eq!(
            format_proccode("100%% ready %s", &["go"]),
            "100% ready (go)"
        );
        assert_eq!(
            format_proccode("save 50\\%s and \\%b with %s", &["x"]),
            "save 50%s and %b with (x)"
        );
        assert_eq!(
            format_proccode("日本 %s テスト %b", &["名前", "フラグ"]),
            "日本 (名前) テスト <フラグ>"
        );
        assert_eq!(format_proccode("plain block", &[]), "plain block");
        assert_eq!(format_proccode("trailing %", &[]), "trailing %");
        assert_eq!(
            format_proccode("  spaced   %s   %b  ", &["a", "b"]),
            "spaced (a) <b>"
        );
    }

    #[test]
    fn format_procedure_define_label_localized() {
        with_locale("en", || {
            assert_eq!(
                format_procedure_define_label("!!! Shutter %b", &["a"]),
                "define !!! Shutter <a>"
            );
            let item = dummy_item("define !!! Shutter %s %b", "define", FindKind::Define);
            assert_eq!(format_find_label(&item), "define !!! Shutter %s %b");
        });
        with_locale("ja", || {
            assert_eq!(
                format_procedure_define_label("!!! Shutter %b", &["a"]),
                "定義 !!! Shutter <a>"
            );
            let item = dummy_item("define !!! Shutter %s %b", "define", FindKind::Define);
            assert_eq!(format_find_label(&item), "定義 !!! Shutter %s %b");
        });
    }

    #[test]
    fn green_flag_result_uses_the_green_marker_not_event_yellow() {
        with_locale("en", || {
            let settings = SettingsStore::default();
            let theme = Theme::new(Mode::Light, rw_theme::Accent::Red, BlockTheme::Three);
            let mut item = dummy_item("when flag clicked", "event", FindKind::Event);
            // `.sa-find-flag` (scratch-gui addons/find-bar/userstyle.css:108-116) is applied when
            // the procedure class is `flag`, keyed on the localized green-flag label.
            assert!(
                is_green_flag_item(&item),
                "localized `when flag clicked` must be recognised as the green-flag hat"
            );
            let flag = FindKind::Event.row_colors(true, &settings, &theme);
            assert_eq!(flag.text, Color32::from_rgb(0x4C, 0xBF, 0x56));

            // A non-flag event keeps the category colour, which is not the flag green.
            item.label = "when I receive message1".into();
            assert!(!is_green_flag_item(&item));
            let event = FindKind::Event.row_colors(false, &settings, &theme);
            assert_ne!(event.text, flag.text);
        });
        with_locale("ja", || {
            let item = dummy_item("緑の旗が押されたとき", "event", FindKind::Event);
            assert!(is_green_flag_item(&item));
        });
    }

    #[test]
    fn find_highlight_range_handles_ascii_and_unicode() {
        assert_eq!(
            find_highlight_range("define !!! Shutter <>", "shutte"),
            Some((11, 17))
        );
        let ja = "定義 シャッター <>";
        let range = find_highlight_range(ja, "シャッター").expect("Japanese match");
        assert_eq!(&ja[range.0..range.1], "シャッター");
        // Multi-byte case-folding edge case (Turkish dotted İ -> i + combining dot).
        let tr = "İSTANBUL shutter";
        let range = find_highlight_range(tr, "shutter").expect("after Turkish İ");
        assert_eq!(&tr[range.0..range.1], "shutter");
    }

    #[test]
    fn matching_find_orders_define_before_generic_blocks() {
        with_locale("en", || {
            let items = vec![
                dummy_item("!!! Shutter", "Intro", FindKind::Block),
                dummy_item("define !!! Shutter %b", "define", FindKind::Define),
                dummy_item("when green flag clicked", "event", FindKind::Event),
            ];
            let matches = matching_find("shutte", &items);
            assert_eq!(matches.len(), 2);
            assert_eq!(matches[0].item.kind, FindKind::Define);
            assert_eq!(matches[0].display, "define !!! Shutter %b");
            assert_eq!(matches[1].item.kind, FindKind::Block);
            assert_eq!(matches[1].display, "!!! Shutter");
        });
    }

    #[test]
    fn dropdown_restores_full_height_after_narrow_query_and_escape() {
        let ctx = egui::Context::default();
        let theme = Theme::new(Mode::Dark, rw_theme::Accent::Red, BlockTheme::Three);
        theme.install(&ctx);

        let mut settings = SettingsStore::default();
        settings.force_enabled("find-bar");

        let items: Vec<FindItem> = (0..12)
            .map(|i| dummy_item(&format!("block_{i}"), "Sprite1", FindKind::Block))
            .collect();

        let mut addons = BlockAddons {
            show_find_results: true,
            find_was_focused: true,
            ..BlockAddons::default()
        };

        let run_frame = |addons: &mut BlockAddons, raw: egui::RawInput| -> Option<Rect> {
            rw_theme::begin_frame_popups(&ctx, false);
            ctx.run_ui(raw, |ui| {
                let area = Rect::from_min_size(pos2(320.0, 54.0), vec2(204.8, 32.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                addons.show_find_themed(&mut child, &settings, &theme, &items, true);
            })
            .drop_without_applying_deltas();
            rw_theme::foreground_popups(&ctx)
                .into_iter()
                .next()
                .map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h)))
        };

        let base_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            ..Default::default()
        };

        // Frame 1: unfiltered 12 items -> full height (~330px).
        let full_rect = run_frame(&mut addons, base_input()).expect("full dropdown rect");
        assert!(
            full_rect.height() >= 300.0,
            "expected full dropdown height >= 300px, got {}",
            full_rect.height()
        );

        // Frame 2: 0-match query ("costume1" on Code tab) -> collapses to input-only card (32px, no blank 128px box).
        addons.find_query = "costume1".into();
        let empty_rect = run_frame(&mut addons, base_input()).expect("empty dropdown rect");
        assert!(
            empty_rect.height() <= 36.0,
            "expected 0-match query to collapse to input-only height <= 36px, got {}",
            empty_rect.height()
        );

        // Frame 3: narrow query matching 1 item -> the CSS `min-height: 128px` list keeps the panel
        // at its full-height size (scratch-gui addons/find-bar/userstyle.css:78), like TurboWarp.
        addons.find_query = "block_11".into();
        let narrow_rect = run_frame(&mut addons, base_input()).expect("narrow dropdown rect");
        assert!(
            narrow_rect.height() > 160.0 && narrow_rect.height() <= 172.0,
            "expected 1-match dropdown to keep the 128px list minimum (~166px card), got {}",
            narrow_rect.height()
        );

        // Frame 4: 1st Escape clears query while keeping dropdown open -> MUST restore full height!
        let mut esc_input = base_input();
        esc_input.events.push(egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        let restored_rect = run_frame(&mut addons, esc_input).expect("restored dropdown rect");
        assert!(addons.find_query.is_empty());
        assert!(addons.show_find_results);
        assert!(
            (restored_rect.height() - full_rect.height()).abs() < 1.0,
            "1st Escape left dropdown height clipped: {} vs full {}",
            restored_rect.height(),
            full_rect.height()
        );

        // Frame 5: Costumes tab with 8 costumes grows to >= 220px (unclipped) after narrow query + Escape.
        let costumes: Vec<FindItem> = (0..8)
            .map(|i| FindItem {
                label: format!("costume_{i}"),
                detail: format!("#{}", i + 1),
                kind: FindKind::Costume,
                location: Location::Costume {
                    target: "t1".into(),
                    index: i,
                },
                instances: vec![Location::Costume {
                    target: "t1".into(),
                    index: i,
                }],
            })
            .collect();
        let run_costumes = |addons: &mut BlockAddons, raw: egui::RawInput| -> Option<Rect> {
            rw_theme::begin_frame_popups(&ctx, false);
            ctx.run_ui(raw, |ui| {
                let area = Rect::from_min_size(pos2(320.0, 54.0), vec2(204.8, 32.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                addons.show_find_themed(&mut child, &settings, &theme, &costumes, true);
            })
            .drop_without_applying_deltas();
            rw_theme::foreground_popups(&ctx)
                .into_iter()
                .next()
                .map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h)))
        };
        addons.find_query = "costume_1".into();
        let c_narrow = run_costumes(&mut addons, base_input()).expect("costumes narrow");
        // One match keeps `.sa-find-dropdown`'s 128px `min-height` (find-bar/userstyle.css:78):
        // a ~166px card, shorter than the 8-row list but never the old 1-row ~69px card.
        assert!(
            (160.0..200.0).contains(&c_narrow.height()),
            "got {}",
            c_narrow.height()
        );
        let mut esc2 = base_input();
        esc2.events.push(egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        let c_full = run_costumes(&mut addons, esc2).expect("costumes full");
        assert!(
            c_full.height() >= 220.0,
            "expected 8-costume dropdown >= 220px, got {}",
            c_full.height()
        );
    }

    #[test]
    fn find_input_border_paints_over_its_own_background_in_both_themes() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 24.0));
        // lib/themes/gui/light.js:19,64 and gui/dark.js:16,24.
        for (mode, fill, idle_border) in [
            (Mode::Light, Color32::WHITE, Color32::from_black_alpha(38)),
            (
                Mode::Dark,
                Color32::from_gray(30),
                Color32::from_white_alpha(38),
            ),
        ] {
            let theme = Theme::new(mode, rw_theme::Accent::Red, BlockTheme::Three);
            for active in [false, true] {
                let egui::Shape::Vec(shapes) = find_input_frame(rect, &theme, active) else {
                    panic!("expected separate fill and stroke");
                };
                let [egui::Shape::Rect(background), egui::Shape::Rect(border)] = shapes.as_slice()
                else {
                    panic!("expected a background under a border");
                };
                assert_eq!(background.rect, rect);
                assert_eq!(background.fill, fill);
                assert_eq!(border.rect, rect);
                assert_eq!(border.corner_radius, CornerRadius::same(4));
                assert_eq!(border.stroke_kind, StrokeKind::Inside);
                // forms/input.css:14,16,35-41 and lib/themes/accent/red.js:6.
                let expected = if active {
                    Color32::from_rgb(255, 76, 76)
                } else {
                    idle_border
                };
                assert_eq!(border.stroke, Stroke::new(1.0, expected));
            }
        }
    }

    #[test]
    fn find_bar_click_opens_and_focuses_without_preselection() {
        let ctx = egui::Context::default();
        let theme = Theme::new(Mode::Dark, rw_theme::Accent::Red, BlockTheme::Three);
        theme.install(&ctx);

        let mut settings = SettingsStore::default();
        settings.force_enabled("find-bar");
        let items = vec![dummy_item("when green flag clicked", "event", FindKind::Event)];
        let mut addons = BlockAddons::default();

        let area = Rect::from_min_size(pos2(320.0, 54.0), vec2(204.8, 32.0));
        let click_pos = area.center();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        // Warm-up frame so egui registers the closed find-bar widget rect.
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                addons.show_find_themed(&mut child, &settings, &theme, &items, true);
            },
        )
        .drop_without_applying_deltas();
        for pressed in [true, false] {
            let mut raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            raw.events.push(egui::Event::PointerMoved(click_pos));
            raw.events.push(egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            ctx.run_ui(raw, |ui| {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                addons.show_find_themed(&mut child, &settings, &theme, &items, true);
            })
            .drop_without_applying_deltas();
        }
        assert!(addons.show_find_results, "clicking closed find bar must open dropdown");
        assert_eq!(addons.selected_find, None, "dropdown must not preselect row 0");
        // Verify typing works immediately after clicking without needing a second click.
        let mut type_raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        type_raw.events.push(egui::Event::Text("g".into()));
        ctx.run_ui(type_raw, |ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
            addons.show_find_themed(&mut child, &settings, &theme, &items, true);
        })
        .drop_without_applying_deltas();
        assert_eq!(
            addons.find_query, "g",
            "typing immediately after clicking closed find bar must insert text"
        );
    }

    #[test]
    fn step_number_handles_shift_arrow_up_numeric_strings_and_overflow() {
        let ctx = egui::Context::default();
        let mut settings = SettingsStore::default();
        settings.set_enabled("editor-number-arrow-keys", Some(true)).unwrap();
        settings
            .set_setting("editor-number-arrow-keys", "regular", json!("one"))
            .unwrap();
        settings
            .set_setting("editor-number-arrow-keys", "shift", json!("ten"))
            .unwrap();
        settings
            .set_setting("editor-number-arrow-keys", "alt", json!("tenth"))
            .unwrap();

        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        });
        let mut text = "10".to_string();
        ctx.run_ui(raw, |ui| {
            assert!(settings.step_number(ui, &mut text));
        })
        .drop_without_applying_deltas();
        assert_eq!(text, "20");

        // Also accept numeric string values ("10") persisted in localStorage.
        let raw_settings = SettingsStore::from_local_storage(
            r#"{"editor-number-arrow-keys":{"enabled":true,"regular":"1","shift":"10","alt":"0.1"}}"#,
            Default::default(),
        );
        let mut raw2 = egui::RawInput::default();
        raw2.events.push(egui::Event::Key {
            key: Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        });
        let mut text2 = "10".to_string();
        ctx.run_ui(raw2, |ui| {
            assert!(raw_settings.step_number(ui, &mut text2));
        })
        .drop_without_applying_deltas();
        assert_eq!(text2, "20");

        // Overflow safety: i128::MIN must never panic when stepping.
        let mut huge = "-170141183460469231731687303715884105728".to_string();
        let mut raw_down = egui::RawInput::default();
        raw_down.events.push(egui::Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        ctx.run_ui(raw_down, |ui| {
            let _ = settings.step_number(ui, &mut huge);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn custom_zoom_allows_001_min_zoom() {
        let mut settings = SettingsStore::default();
        settings.set_enabled("custom-zoom", Some(true)).unwrap();
        settings
            .set_setting("custom-zoom", "minZoom", json!(1))
            .unwrap();
        let zoom = settings.custom_zoom().expect("custom-zoom enabled");
        assert!((zoom.min - 0.01).abs() < 1e-4, "got {}", zoom.min);
    }

    #[test]
    fn middle_click_popup_resizes_on_reopen_after_filter_new4() {
        let ctx = egui::Context::default();
        let mut settings = SettingsStore::default();
        settings.set_enabled("middle-click-popup", Some(true)).unwrap();
        let mut addons = BlockAddons::default();
        let choices: Vec<BlockChoice> = (0..12)
            .map(|i| BlockChoice {
                preview_height: 62.0, // middle-click-popup/BlockRenderer.js:136-141 (stack preview)
                opcode: format!("motion_step_{i}"),
                label: format!("move {i} steps"),
                category: "motion".into(),
                parts: Vec::new(),
                aliases: Vec::new(),
            })
            .collect();
        let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));

        let run = |addons: &mut BlockAddons| -> Option<Rect> {
            rw_theme::begin_frame_popups(&ctx, false);
            let raw = egui::RawInput {
                screen_rect: Some(canvas),
                ..Default::default()
            };
            ctx.run_ui(raw, |_ui| {
                let _ = addons.show_insert(&ctx, &settings, canvas, &choices, |_, _, _, _, _, _| {});
            })
            .drop_without_applying_deltas();
            rw_theme::foreground_popups(&ctx)
                .into_iter()
                .next()
                .map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h)))
        };

        addons.open_insert(&settings, pos2(200.0, 200.0));
        let initial_rect = run(&mut addons).expect("initial popup rect");

        addons.insert.as_mut().unwrap().query = "move 11".into();
        let filtered_rect = run(&mut addons).expect("filtered popup rect");
        assert!(filtered_rect.height() < initial_rect.height() - 40.0);

        // Reopening clears query and bumps insert_gen -> height must restore to initial full height.
        addons.open_insert(&settings, pos2(200.0, 200.0));
        let reopened_rect = run(&mut addons).expect("reopened popup rect");
        assert!(
            (reopened_rect.height() - initial_rect.height()).abs() < 2.0,
            "middle-click popup stayed shrunk: {} vs {}",
            reopened_rect.height(),
            initial_rect.height()
        );
    }

    #[test]
    fn find_bar_escape_is_not_stolen_by_paint_or_sound_before_show_find() {
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut settings = SettingsStore::default();
        settings.force_enabled("find-bar");
        let items: Vec<FindItem> = (1..=8)
            .map(|i| dummy_item(&format!("extra_costume_{i}"), &format!("#{i}"), FindKind::Costume))
            .collect();
        let mut addons = BlockAddons::default();
        let area = Rect::from_min_size(pos2(320.0, 54.0), vec2(204.8, 32.0));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));

        // Open Find Bar with narrow query matching 1 of 8 costumes.
        addons.show_find_results = true;
        addons.find_was_focused = true;
        addons.find_query = "extra_costume_1".into();

        let run_frame = |addons: &mut BlockAddons, send_escape: bool| -> Option<Rect> {
            rw_theme::begin_frame_popups(&ctx, false);
            let mut raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            if send_escape {
                raw.events.push(egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
            ctx.run_ui(raw, |ui| {
                // Step 1: App pre-handles Find Bar Escape before tab editors run.
                addons.pre_handle_find_escape(ui.ctx(), &settings, true);
                // Step 2: Simulate Paint/Sound editor eagerly consuming Escape if still present.
                let _ = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                // Step 3: Find Bar renders later in the frame.
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                addons.show_find_themed(&mut child, &settings, &theme, &items, true);
            })
            .drop_without_applying_deltas();
            rw_theme::foreground_popups(&ctx)
                .into_iter()
                .next()
                .map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h)))
        };

        let narrow_rect = run_frame(&mut addons, false).expect("narrow card");
        // The 128px list minimum (find-bar/userstyle.css:78) keeps a single match at the
        // full-height panel instead of collapsing to one 24px row.
        assert!(
            (160.0..200.0).contains(&narrow_rect.height()),
            "expected 1-match panel at the 128px list minimum, got {narrow_rect:?}"
        );

        // 1st Escape: must clear query and restore all 8 costume rows (> 200px tall).
        let restored_rect = run_frame(&mut addons, true).expect("restored card");
        assert!(addons.find_query.is_empty(), "1st Escape must clear find_query");
        assert!(addons.show_find_results, "1st Escape must keep dropdown open");
        assert!(
            restored_rect.height() > 200.0,
            "1st Escape must restore full 8-item height, got {restored_rect:?}"
        );

        // 2nd Escape: closes dropdown cleanly.
        let after_second = run_frame(&mut addons, true);
        assert!(!addons.show_find_results, "2nd Escape must close dropdown");
        assert!(after_second.is_none());
    }

    #[test]
    fn find_bar_escape_keeps_web_text_focus_until_the_closing_press() {
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut settings = SettingsStore::default();
        settings.force_enabled("find-bar");
        let items = vec![dummy_item("title", "function", FindKind::Block)];
        let mut addons = BlockAddons::default();
        let area = Rect::from_min_size(pos2(320.0, 54.0), vec2(204.8, 32.0));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let key = |key: Key, modifiers: Modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let run_frame = |addons: &mut BlockAddons, events: Vec<egui::Event>| {
            rw_theme::begin_frame_popups(&ctx, false);
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    addons.pre_handle_find_escape(ui.ctx(), &settings, true);
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                    addons.show_find_themed(&mut child, &settings, &theme, &items, true);
                },
            );
            let ime = output.platform_output.ime.is_some();
            output.drop_without_applying_deltas();
            ime
        };
        let focus_id = find_input_id();

        // Cmd+F のパスで入力欄を描く時点で focus させ、web の IME output を同じパスへ出す。
        assert!(
            run_frame(&mut addons, vec![key(Key::F, Modifiers::COMMAND)]),
            "Cmd+F frame must keep the hidden web text input focused"
        );
        assert!(addons.show_find_results);
        assert!(ctx.memory(|memory| memory.has_focus(focus_id)));

        // 空なら find-bar/userscript.js:122-131 と同じく1回の Escape で閉じる。
        run_frame(&mut addons, vec![]);
        run_frame(&mut addons, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(
            !addons.show_find_results,
            "empty find bar must close on the first Escape"
        );
        assert!(!ctx.memory(|memory| memory.has_focus(focus_id)));

        // 文字があるときの1回目は消すだけで、web の文字入力 focus を切らない。
        assert!(
            run_frame(
                &mut addons,
                vec![
                    key(Key::F, Modifiers::COMMAND),
                    egui::Event::Text("ti".into()),
                ],
            ),
            "opening and typing in one frame must keep the hidden web text input focused"
        );
        assert_eq!(addons.find_query, "ti");
        assert!(
            run_frame(&mut addons, vec![key(Key::Escape, Modifiers::NONE)]),
            "clearing the query must not turn off IME output for a frame"
        );
        assert!(addons.find_query.is_empty());
        assert!(addons.show_find_results);
        assert!(ctx.memory(|memory| memory.has_focus(focus_id)));

        run_frame(&mut addons, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(
            !addons.show_find_results,
            "second Escape must close after the text is empty"
        );
        assert!(!ctx.memory(|memory| memory.has_focus(focus_id)));
    }

    /// scratch-gui inserts addon menu items at fixed points
    /// (`addons/api.js:170`, `blocks2image/userscript.js:80-86`,
    /// `block-switching/userscript.js:1002-1008`): blocks2image before the editor-devtools
    /// "Make Space" item, which comes before the devtools copy items.
    #[test]
    fn block_context_menu_orders_addons_like_scratch_gui() {
        let mut store = SettingsStore::default();
        store.set_enabled("blocks2image", Some(true)).unwrap();
        store.set_enabled("editor-devtools", Some(true)).unwrap();
        let actions = store.block_menu(Menu::Block {
            is_shadow: false,
            at_root: false,
            is_reporter: false,
        });
        let pos = |action: BlockAction| actions.iter().position(|a| *a == action);
        assert!(
            pos(BlockAction::ExportSelectedSvg) < pos(BlockAction::MakeSpace),
            "blocks2image items come before Make Space: {actions:?}"
        );
        assert!(
            pos(BlockAction::MakeSpace) < pos(BlockAction::CopyAll),
            "devtools' Make Space precedes Copy All: {actions:?}"
        );
        assert_eq!(
            actions,
            vec![
                BlockAction::ExportSelectedSvg,
                BlockAction::ExportSelectedPng,
                BlockAction::MakeSpace,
                BlockAction::CopyAll,
                BlockAction::CopyBlock,
                BlockAction::CutBlock,
            ]
        );
    }

    /// The labels come from scratch-gui's addon l10n (`editor-devtools/make-space`,
    /// `block-switching/control_if`), so the Japanese editor shows the translated text rather
    /// than RustWarp's old English defaults.
    #[test]
    fn addon_block_menu_labels_follow_the_locale() {
        with_locale("ja", || {
            assert_eq!(BlockAction::MakeSpace.label(), "スペースを確保");
            assert_eq!(BlockAction::CopyAll.label(), "すべてコピー");
            assert_eq!(BlockAction::CopyBlock.label(), "ブロックをコピー");
            assert_eq!(BlockAction::CutBlock.label(), "ブロックを切り取り");
            assert_eq!(BlockAction::Paste.label(), "貼り付け");
        });
        with_locale("en", || {
            assert_eq!(BlockAction::MakeSpace.label(), "Make Space");
            assert_eq!(BlockAction::CleanUpPlus.label(), "Clean up Blocks +");
        });
    }

    #[test]
    fn snap_script_rounds_the_delta_to_whole_units() {
        let mut settings = SettingsStore::default();
        assert_eq!(
            settings.snap_script(pos2(13.7, 27.2)),
            pos2(13.7, 27.2),
            "disabled script-snap must not move the block"
        );
        settings.set_enabled("script-snap", Some(true)).unwrap();
        settings
            .set_setting("script-snap", "grid", json!(40))
            .unwrap();
        // block_svg.js:514-522: nearest half-grid, then round the *delta*.
        // x=13.7 -> nearest 20 -> delta 6.3 -> round 6 -> 19.7
        // y=27.2 -> nearest 20 -> delta -7.2 -> round -7 -> 20.2
        let snapped = settings.snap_script(pos2(13.7, 27.2));
        assert!((snapped.x - 19.7).abs() < 1e-4, "got {snapped:?}");
        assert!((snapped.y - 20.2).abs() < 1e-4, "got {snapped:?}");
        // A point already on a half-grid cell with an integral delta does not move.
        let on_grid = settings.snap_script(pos2(60.0, 20.0));
        assert!((on_grid.x - 60.0).abs() < 1e-4, "got {on_grid:?}");
        assert!((on_grid.y - 20.0).abs() < 1e-4, "got {on_grid:?}");
    }

    #[test]
    fn step_number_custom_uses_parse_float_bounds() {
        let ctx = egui::Context::default();
        let mut settings = SettingsStore::default();
        settings.set_enabled("editor-number-arrow-keys", Some(true)).unwrap();
        settings
            .set_setting("editor-number-arrow-keys", "useCustom", json!(true))
            .unwrap();
        settings
            .set_setting("editor-number-arrow-keys", "regularCustom", json!("0.25"))
            .unwrap();
        settings
            .set_setting("editor-number-arrow-keys", "shiftCustom", json!("-3"))
            .unwrap();
        let run = |value: &mut String, modifiers: Modifiers| {
            let mut raw = egui::RawInput::default();
            raw.events.push(egui::Event::Key {
                key: Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
            ctx.run_ui(raw, |ui| {
                let _ = settings.step_number(ui, value);
            })
            .drop_without_applying_deltas();
        };
        // Plain step uses the custom magnitude.
        let mut value = "1".to_string();
        run(&mut value, Modifiers::NONE);
        assert_eq!(value, "1.25");
        // Shift overrides; a negative custom magnitude flips positive (`userscript.js:113-114`).
        let mut value = "5".to_string();
        run(&mut value, Modifiers::SHIFT);
        assert_eq!(value, "8");
    }

    #[test]
    fn custom_block_text_scale_is_identity_at_100() {
        let mut settings = SettingsStore::default();
        settings.set_enabled("custom-block-text", Some(true)).unwrap();
        settings
            .set_setting("custom-block-text", "size", json!(100))
            .unwrap();
        assert_eq!(settings.block_text_scale(), None);
        settings
            .set_setting("custom-block-text", "size", json!(150))
            .unwrap();
        assert_eq!(settings.block_text_scale(), Some(1.5));
        assert_eq!(settings.flyout_label_scale(), Some(1.5));
    }
}
