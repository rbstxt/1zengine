//! TurboWarp's vertical block editor. See the crate README for runtime and addon integration.

mod addon_hooks;
#[cfg(any(target_arch = "wasm32", test))]
mod browser_text;
mod connect;
mod definitions;
mod export;
mod geometry;
mod input;
mod layout;
mod model;
mod parity;
mod render;
mod special_fields;
mod stack_glow;
mod toolbox;
mod widgets;

/// The block workspace data model, exposed for the property tests in `tear/rust`.
///
/// `#[doc(hidden)]` and not part of the editor's API. `tear/rust` is a standalone crate outside
/// this workspace (see `tear/README.md`), so the model's create/move/attach/detach/delete code —
/// otherwise crate-private — has to be reachable from it
/// (`tear/rust/tests/blocks_model.rs`).
#[doc(hidden)]
pub mod blocks_model {
    pub use crate::model::{Block, Field, IngestReport, Input, Socket, Workspace};
}

#[doc(hidden)]
pub use parity::layout_report;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{
    Color32, Context, Id as WidgetId, Key, Painter, PointerButton, Pos2, Rect, Sense, Vec2, pos2,
    vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, Event};
use rw_theme::{Theme, blocks::BlockTheme};
use serde_json::{Value, json};

use connect::Snap;
use definitions::{Definitions, Palette, load_extensions};
use layout::{FieldHit, Layout};
use model::{Id, Workspace, changes};
use render::View;
use rw_addons::blocks::FindFocus;
use toolbox::{CATEGORY_WIDTH, FLYOUT_WIDTH, Flyout, START_SCALE};

/// Default minimum workspace zoom (`scratch-blocks/core/options.js:189`, `minScale: 0.3`).
pub const DEFAULT_MIN_ZOOM: f32 = 0.3;
/// Default maximum workspace zoom (`scratch-blocks/core/options.js:184`, `maxScale: 3`).
pub const DEFAULT_MAX_ZOOM: f32 = 3.0;
/// Default initial workspace zoom (`scratch-gui/src/lib/layout-constants.js:39`,
/// `BLOCKS_DEFAULT_SCALE = 0.675`; `scratch-gui/src/containers/blocks.jsx:785`).
pub const DEFAULT_START_ZOOM: f32 = START_SCALE;
/// Default zoom step multiplier (`scratch-blocks/core/options.js:194`, `scaleSpeed: 1.2`).
pub const DEFAULT_ZOOM_STEP: f32 = 1.2;

/// Workspace options controlled by the application or an addon.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderOptions {
    pub show_grid: bool,
    pub show_zoom_controls: bool,
    pub show_flyout: bool,
    /// カテゴリ列の下の拡張機能ボタンを出す。
    pub show_extension_button: bool,
    /// 選択中のカテゴリをもう一度押すとパレットを畳む。
    pub category_click_collapses_flyout: bool,
    pub high_contrast_blocks: bool,
    pub dark_blocks: bool,
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub start_zoom: f32,
    pub zoom_step: f32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            show_grid: true,
            show_zoom_controls: true,
            show_flyout: true,
            show_extension_button: true,
            category_click_collapses_flyout: false,
            high_contrast_blocks: false,
            dark_blocks: false,
            min_zoom: DEFAULT_MIN_ZOOM,
            max_zoom: DEFAULT_MAX_ZOOM,
            start_zoom: DEFAULT_START_ZOOM,
            zoom_step: DEFAULT_ZOOM_STEP,
        }
    }
}

/// Information about the block under a workspace context menu.
#[derive(Clone)]
pub struct BlockView<'a> {
    pub id: &'a str,
    pub opcode: &'a str,
    pub position: Pos2,
    pub screen_rect: Rect,
    pub field: Option<String>,
}

/// Screen coordinates and camera for an addon drawing over the workspace.
#[derive(Clone, Copy)]
pub struct WorkspaceView {
    pub rect: Rect,
    pub origin: Pos2,
    pub zoom: f32,
}

impl WorkspaceView {
    pub fn screen(self, workspace_point: Pos2) -> Pos2 {
        View {
            origin: self.origin,
            zoom: self.zoom,
        }
        .point(workspace_point)
    }
}

/// Extra menu entry. IDs are returned by [Editor::take_addon_actions].
pub struct MenuItem {
    pub id: String,
    pub label: String,
    pub enabled: bool,
}

/// Addon hooks run on the editor's UI thread.
pub trait Hooks {
    /// 修飾クリックを受けたブロックから定義へ移れるとき true。埋め込み側が移動を予約する。
    fn jump_to_definition(&self, _block: BlockView<'_>) -> bool {
        false
    }
    fn context_menu(&self, _block: Option<BlockView<'_>>, _items: &mut Vec<MenuItem>) {}
    fn overlay(&self, _workspace: WorkspaceView, _painter: &Painter) {}
}

/// An addon action selected on a workspace or block context menu.
pub struct AddonAction {
    pub id: String,
    pub block_id: Option<String>,
    pub position: Pos2,
}

/// A script copied from the workspace to an external drop zone.
pub struct ScriptDrop {
    pub block: String,
    pub block_ids: Vec<String>,
    pub thumbnail: String,
}

/// 掴む前に外した接続だけを戻せる差分。ワークスペース全体の複製の代わりに持つ。
struct GrabPatch {
    /// 接続先の親ブロック（掴む前の姿）。
    parent: Option<(Id, model::Block)>,
    /// 掴んだブロック（掴む前の姿、`next` を含む）。
    root_block: model::Block,
    roots: Vec<Id>,
}

struct Drag {
    root: Id,
    workspace: Workspace,
    layout: Layout,
    before: Option<Workspace>,
    patch: Option<GrabPatch>,
    /// 掴んだときに決まる。ドラッグ中は変わらないので毎フレーム確かめ直さない。
    deletable: bool,
    procedure_blocked: bool,
    offset: Vec2,
    at: Pos2,
    origin_at: Pos2,
    hidden_script: Option<usize>,
    click_to_drop: bool,
    snap: Option<Snap>,
    preview: Option<connect::DragPreview>,
}

impl Drag {
    fn from_workspace(&self) -> bool {
        self.before.is_some() || self.patch.is_some()
    }
}

type PaletteSignature = (
    rw_theme::Mode,
    rw_theme::Accent,
    bool,
    bool,
    rw_i18n::Locale,
    usize,
);

/// LRU cache entry for recently visited sprites so switching back to a 15,000-block sprite
/// restores its tessellated layout & GPU buffers instantaneously (< 1 ms).
struct CachedTarget {
    target: Id,
    palette: PaletteSignature,
    flatten: geometry::Flatten,
    binary_hash: Option<u64>,
    workspace: Workspace,
    layout: Layout,
}

fn hash_bytes(data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = rustc_hash::FxHasher::default();
    data.hash(&mut hasher);
    hasher.finish()
}

enum Press {
    Block {
        id: Id,
        from_flyout: bool,
        at: Pos2,
    },
    Pan {
        start: Pos2,
        pan: Vec2,
    },
    MiddleCandidate {
        start: Pos2,
        pan: Vec2,
    },
    FlyoutScroll {
        start: Pos2,
        scroll: Vec2,
    },
    Scrollbar {
        horizontal: bool,
        flyout: bool,
        start_mouse: f32,
        start_handle: f32,
    },
    Comment {
        id: Id,
        at: Pos2,
        original: Pos2,
    },
    ResizeComment {
        id: Id,
        at: Pos2,
        size: Vec2,
    },
}

#[derive(Clone)]
struct FieldEdit {
    block: Id,
    from_flyout: bool,
    field: FieldHit,
    value: String,
    search: String,
    highlighted: Option<usize>,
    anchor: Rect,
    fresh: bool,
    touch: bool,
    popup_size: Option<Vec2>,
    opened_at: Option<f64>,
    hsv: Option<egui::ecolor::Hsva>,
    eyedropper: bool,
    matrix_painting: Option<bool>,
    cached_options: Option<Vec<(String, String)>>,
    displayed_octave: Option<i32>,
    last_glissando: Option<i32>,
    selection: Option<(usize, usize)>,
}

struct StageColor {
    point: Pos2,
    rgba: [u8; 4],
    image: egui::ColorImage,
    selected: bool,
}

#[derive(Default)]
struct History {
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
}

enum UndoEntry {
    Workspace(Workspace),
    Broadcast(u64),
}

impl History {
    fn record(&mut self, old: Workspace) {
        let limit = (80_000 / old.blocks.len().max(1)).clamp(4, 64);
        self.push_undo(UndoEntry::Workspace(old), limit);
    }

    fn push_undo(&mut self, entry: UndoEntry, limit: usize) {
        self.undo.push(entry);
        if self.undo.len() > limit {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}

/// Editable block workspace connected through [Runtime].
pub struct Editor {
    base_options: RenderOptions,
    options: RenderOptions,
    addon_settings: Option<Arc<rw_addons::SettingsStore>>,
    /// `flyoutLock`: the palette is pinned open until the lock button is clicked again
    /// (scratch-gui/src/addons/addons/hide-flyout/userscript.js:9).
    flyout_lock: Option<bool>,
    /// `sa-flyoutClose` is *not* on the flyout: the palette is logically open
    /// (userscript.js:72-73 add/remove the class).
    flyout_visible: bool,
    /// Animated fraction of the flyout's `margin` transition, `1` == fully open, `0` == the
    /// closed `margin-left: calc(0px - var(--sa-flyout-width) - 10px)` position (style.css:38-45).
    flyout_progress: f32,
    /// In-flight CSS `margin` transition (`transition-property: margin`, style.css:33-36).
    flyout_slide: Option<addon_hooks::FlyoutSlide>,
    /// `closeOnMouseUp`: the palette stays open while a block is being dragged and closes on
    /// the mouseup that ends the drag (userscript.js:10, 84-87, 134-139).
    flyout_close_on_release: bool,
    /// Previous-frame "pointer is over the toolbox / flyout / placeholder" state, so the
    /// mouseenter/mouseleave handlers (userscript.js:281-296) fire once per crossing.
    flyout_hover_inside: bool,
    /// `toggle` setting of the previous frame along with `lockLoad` and the speed, so the addon's
    /// settings-change handler can re-run its mode setup (userscript.js:155-179).
    flyout_settings: Option<addon_hooks::FlyoutSettings>,
    /// `toggle`: "category click" mode's open/closed flag (userscript.js:8, 181-202).
    flyout_category_toggle: bool,
    /// Mirrors `Blockly.Toolbox.Category.prototype.setSelected` — `false` removes the selected
    /// category highlight (`item.setSelected(false)`, userscript.js:145, 149, 165, 195).
    flyout_category_selected: bool,
    /// `selectedItem_`: the last category the toolbox selected, deselected or not.
    flyout_selected_category: Option<String>,
    /// `scrollAnimation = false`: skip the flyout's scroll easing for the category-click open
    /// (userscript.js:11, 198, 212-222).
    flyout_skip_scroll_animation: bool,
    /// Set when a new frame's tab is the code tab while the previous one was not — the
    /// `scratch-gui/navigation/ACTIVATE_TAB` reducer action (userscript.js:115-127).
    flyout_tab_activated: bool,
    /// Whether the current frame is on the code tab; the previous value decides the transition.
    flyout_tab_was_code: bool,
    /// The last frame's `InputState::time`, so input handlers can continue an in-flight
    /// CSS transition in the same clock domain (`refresh_addon_options` runs earlier in the frame).
    flyout_clock: f64,
    /// Seconds elapsed inside the current (or most recent) `margin` transition, measured at
    /// `flyout_clock`. Published with the progress so the Verify suite can pair value and time
    /// even when a CI software GPU gives the wasm app ~200 ms frames.
    flyout_elapsed: f64,
    /// Increments when a new `margin` transition starts, so the suite can tell the current
    /// transition's samples apart from the previous one's.
    flyout_seq: u64,
    /// The flyout's fully open rectangle, for hit-testing and the "Palette area hover" area.
    hide_flyout_open_rect: Rect,
    hide_flyout_active: bool,
    hide_flyout_origin_offset: Vec2,
    zoom_settle_at: f64,
    zoom_controls_alpha: f32,
    pending_copy_report: Option<Id>,
    pending_clipboard_text: Option<String>,
    report_copy_rect: Option<Rect>,
    insert_at: Option<Pos2>,
    /// A modified click asked Find Bar to reveal this block/variable
    /// (`find-bar/userscript.js:748-824`); rw-app hands it to `BlockAddons::focus_find_on`.
    find_focus: Option<FindFocus>,
    comment_hover: Option<(Id, f64)>,
    /// `editor-comment-previews` `doNotShowUntilMoveMouse`: cleared on mousedown, re-armed on the
    /// next mouse move (`userscript.js:26,135-137,141-150`).
    comment_preview_armed: bool,
    format: Option<wgpu::TextureFormat>,
    hooks: Option<Arc<dyn Hooks>>,
    addon_actions: Vec<AddonAction>,
    target: Option<String>,
    pending: BTreeMap<Id, Workspace>,
    pending_binary: BTreeMap<Id, (u64, Vec<u8>)>,
    binary_hash: Option<u64>,
    workspace: Workspace,
    history: History,
    /// 埋め込み側が undo/redo を受け持つとき、内部履歴の操作を止める。
    external_history: bool,
    local_edit: Option<bool>,
    field_preview: Option<(Id, String, String)>,
    definitions: Definitions,
    extension_definitions: BTreeMap<Id, Definitions>,
    last_blocks_json: String,
    /// Bumped every time `layout` is rebuilt (so whenever the workspace or definitions change),
    /// letting `find_items` memoize its scan over every script and block.
    search_generation: u64,
    /// Memoized Find Bar items: `(key, items)`.
    find_cache: Option<(u64, std::rc::Rc<Vec<rw_addons::blocks::FindItem>>)>,
    extension_xml: String,
    toolbox_target: Option<Id>,
    flyout: Flyout,
    flyout_fields: BTreeMap<(Id, String), model::Field>,
    defaults: Option<toolbox::Defaults>,
    custom_toolbox_xml: Option<String>,
    layout: Layout,
    palette_signature: Option<PaletteSignature>,
    /// Whether the debugger addon's block appearance patches apply (`api.js:509-534`).
    debugger_blocks: bool,
    target_cache: Vec<CachedTarget>,
    layout_dirty: bool,
    /// フィールド値だけが変わったブロック。次の再配置でそのスクリプトだけ測り直す。
    pending_changed_blocks: Vec<Id>,
    flyout_dirty: bool,
    monitor_specs: BTreeMap<Id, Id>,
    monitors: BTreeSet<Id>,
    pan: Vec2,
    zoom: f32,
    /// `zoom × pixels_per_point` the cached `layout` and `flyout.layout` were baked at
    /// (`geometry::Flatten`). Curves are re-triangulated only when this leaves its bucket, so
    /// zooming re-rasterizes arcs at the new on-screen radius instead of keeping one polygon.
    flatten: geometry::Flatten,
    /// `BLOCKS_DEFAULT_SCALE × pixels_per_point` the cached `flyout.layout` was baked at.
    flyout_flatten: geometry::Flatten,
    positions: BTreeMap<Id, (Vec2, f32)>,
    flyout_scroll: f32,
    flyout_scroll_x: f32,
    flyout_scroll_target: Option<f32>,
    flyout_scroll_start: Option<(f64, f32)>,
    /// アプリ固有のカテゴリクリック操作で畳んだ状態。
    palette_collapsed: bool,
    category_scroll: f32,
    category_row_heights: Vec<f32>,
    last_added_category: Option<String>,
    selected_block: Option<Id>,
    context_at: Pos2,
    context_block: Option<Id>,
    context_from_flyout: bool,
    capture_state: Option<String>,
    capture_context: Option<Pos2>,
    drag: Option<Drag>,
    script_drop_zone: Option<Rect>,
    script_drop: Option<ScriptDrop>,
    workspace_rect: Rect,
    scroll_view_rect: Rect,
    press: Option<Press>,
    field: Option<FieldEdit>,
    editing_comment: Option<Id>,
    editing_comment_before: Option<Workspace>,
    stage_color: Option<StageColor>,
    dialog: Option<widgets::Dialog>,
    sequence: u64,
    instance_key: String,
    clipboard: Option<(Workspace, Id, Pos2, bool)>,
    script_glows: BTreeSet<Id>,
    drag_shadow_texture: Option<stack_glow::StackGlow>,
    /// 背の高い塊の影は小分けにして作り置く。平行移動だけで描くための置き場所と範囲。
    drag_shadow_tiles: Vec<Option<stack_glow::StackGlow>>,
    drag_shadow_tile_bounds: Vec<Rect>,
    stack_glow_textures: BTreeMap<Id, stack_glow::SceneGlow>,
    block_glows: BTreeSet<Id>,
    executing_blocks: Vec<Id>,
    flash: Option<(Id, f64)>,
    flash_pending: Option<Id>,
    tinted_solid: Option<layout::TintedSolid>,
    stepping_textures: BTreeMap<Id, stack_glow::SceneGlow>,
    report: Option<(Id, String)>,
    /// Serial bumped for every `VISUAL_REPORT`, so a repeat click on the same reporter restarts the
    /// drop-down's `transform` transition (scratch-blocks core/dropdowndiv.js:254-256).
    report_serial: u64,
    /// `(serial, egui time)` of the transition currently animating the report bubble.
    report_anim: Option<(u64, f64)>,
    /// Last painted report-bubble rect, so a press inside it is not a workspace gesture.
    report_rect: Option<Rect>,
    flyout_report_map: BTreeMap<Id, Id>,
    last_motion_xy: Option<(i32, i32)>,
    pending_alerts: Vec<String>,
    /// Bumped on `ProjectLoaded`. The ingest repair notice is shown once per value.
    load_generation: u64,
    /// `load_generation` that already queued the repair/truncation notice.
    ingest_notice_generation: Option<u64>,
    /// Per-device-pixel coverage of the category bubble disc (see `widgets::BubbleRaster`).
    bubble_raster: widgets::BubbleRaster,
    /// Live `Blockly.BlockAnimations.disposeUiEffect` clones
    /// (scratch-blocks/core/block_animations.js:35-79). Each entry is a snapshot workspace laid
    /// out around the removed stack's origin; `lib.rs` paints it shrinking and sliding down for
    /// 150 ms, exactly like the SVG clone the reference appends to the parent SVG.
    disposing: Vec<Disposing>,
    /// 1z の関数出力名を手続きダイアログで編集する。
    procedure_outputs_enabled: bool,
    /// `input.time` of the last `show`, so an interaction handler can stamp an animation start
    /// the way `new Date` does inside `BlockAnimations.disposeUiEffect`
    /// (scratch-blocks/core/block_animations.js:49).
    last_time: f64,
}

/// One `disposeUiEffect` clone: a block stack on its way to the trash.
pub(crate) struct Disposing {
    /// The removed stack, re-rooted at `Pos2::ZERO`, painted through a `View` whose origin is
    /// the clone's animated `translate()`.
    pub workspace: Workspace,
    /// Specs built on first paint (and reused until the 150 ms animation ends) so the clone's
    /// labels match the frame it was deleted from.
    pub layout: Option<Layout>,
    /// `clone.translateX_` / `translateY_` in workspace units — the block's
    /// `getSvgXY()` at dispose time (`core/block_animations.js:40-45`).
    pub origin: Pos2,
    /// `rtl` decides which way the clone drifts horizontally (`core/block_animations.js:70-71`).
    pub rtl: bool,
    /// `clone.bBox_.width` / `height` in workspace units (`core/block_animations.js:47,70-72`).
    pub bbox: Vec2,
    /// `workspaceScale` captured at dispose time (`core/block_animations.js:49-50`): the block's
    /// own zoom, not the live one, because the clone is detached from the workspace transform.
    pub scale: f32,
    /// `new Date` of the animation start (`core/block_animations.js:49`), in egui seconds.
    pub started: f64,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Editor {
    /// Pass the eframe render state's target format to enable the GPU renderer.
    pub fn new(format: Option<wgpu::TextureFormat>) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static EDITORS: AtomicU32 = AtomicU32::new(0);
        let instance = EDITORS.fetch_add(1, Ordering::Relaxed);
        #[cfg(not(target_arch = "wasm32"))]
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;
        #[cfg(target_arch = "wasm32")]
        let time = (js_sys::Date::now() as u64) ^ (js_sys::Math::random() * u32::MAX as f64) as u64;
        Self {
            base_options: RenderOptions::default(),
            options: RenderOptions::default(),
            addon_settings: None,
            flyout_lock: None,
            flyout_visible: false,
            flyout_progress: 1.0,
            flyout_slide: None,
            flyout_close_on_release: false,
            flyout_hover_inside: false,
            flyout_settings: None,
            flyout_category_toggle: false,
            flyout_category_selected: true,
            flyout_selected_category: None,
            flyout_skip_scroll_animation: false,
            flyout_tab_activated: false,
            flyout_tab_was_code: true,
            flyout_clock: 0.0,
            flyout_elapsed: 0.0,
            flyout_seq: 0,
            hide_flyout_open_rect: Rect::NOTHING,
            hide_flyout_active: false,
            hide_flyout_origin_offset: Vec2::ZERO,
            zoom_settle_at: 0.0,
            zoom_controls_alpha: 1.0,
            pending_copy_report: None,
            pending_clipboard_text: None,
            report_copy_rect: None,
            insert_at: None,
            find_focus: None,
            comment_hover: None,
            comment_preview_armed: true,
            format,
            hooks: None,
            addon_actions: Vec::new(),
            target: None,
            pending: BTreeMap::new(),
            pending_binary: BTreeMap::new(),
            binary_hash: None,
            workspace: Workspace::default(),
            history: History::default(),
            external_history: false,
            local_edit: None,
            field_preview: None,
            definitions: Definitions::default(),
            extension_definitions: BTreeMap::new(),
            last_blocks_json: String::new(),
            search_generation: 0,
            find_cache: None,
            extension_xml: String::new(),
            toolbox_target: None,
            flyout: Flyout::default(),
            flyout_fields: BTreeMap::new(),
            defaults: None,
            custom_toolbox_xml: None,
            layout: Layout::default(),
            palette_signature: None,
            debugger_blocks: false,
            target_cache: Vec::new(),
            layout_dirty: true,
            pending_changed_blocks: Vec::new(),
            flyout_dirty: true,
            monitor_specs: BTreeMap::new(),
            monitors: BTreeSet::new(),
            pan: Vec2::ZERO,
            zoom: START_SCALE,
            flatten: geometry::Flatten::CANONICAL,
            flyout_flatten: geometry::Flatten::CANONICAL,
            positions: BTreeMap::new(),
            flyout_scroll: 0.0,
            flyout_scroll_x: 0.0,
            flyout_scroll_target: None,
            flyout_scroll_start: None,
            palette_collapsed: false,
            category_scroll: 0.0,
            category_row_heights: Vec::new(),
            last_added_category: None,
            selected_block: None,
            context_at: Pos2::ZERO,
            context_block: None,
            context_from_flyout: false,
            capture_state: None,
            capture_context: None,
            drag: None,
            script_drop_zone: None,
            script_drop: None,
            workspace_rect: Rect::NOTHING,
            scroll_view_rect: Rect::NOTHING,
            press: None,
            field: None,
            editing_comment: None,
            editing_comment_before: None,
            stage_color: None,
            dialog: None,
            sequence: 0,
            instance_key: format!("rw-{time:x}-{instance:x}"),
            clipboard: None,
            script_glows: BTreeSet::new(),
            drag_shadow_texture: None,
            drag_shadow_tiles: Vec::new(),
            drag_shadow_tile_bounds: Vec::new(),
            stack_glow_textures: BTreeMap::new(),
            block_glows: BTreeSet::new(),
            executing_blocks: Vec::new(),
            flash: None,
            flash_pending: None,
            tinted_solid: None,
            stepping_textures: BTreeMap::new(),
            report: None,
            report_serial: 0,
            report_anim: None,
            report_rect: None,
            flyout_report_map: BTreeMap::new(),
            last_motion_xy: None,
            pending_alerts: Vec::new(),
            load_generation: 0,
            ingest_notice_generation: None,
            bubble_raster: widgets::BubbleRaster::default(),
            disposing: Vec::new(),
            procedure_outputs_enabled: false,
            last_time: 0.0,
        }
    }

    pub fn render_options(&self) -> &RenderOptions {
        &self.base_options
    }

    pub fn set_render_options(&mut self, options: RenderOptions) {
        self.base_options.clone_from(&options);
        self.options = options;
        self.zoom = self.zoom.clamp(self.min_zoom(), self.max_zoom());
    }

    /// 拡張機能を持たないアプリが、カテゴリ列の下のボタンを隠す。
    pub fn set_extension_button_visible(&mut self, visible: bool) {
        self.base_options.show_extension_button = visible;
        self.options.show_extension_button = visible;
    }

    /// 選択中のカテゴリをもう一度押したときに、パレットを畳めるようにする。
    pub fn set_category_click_collapses_flyout(&mut self, enabled: bool) {
        self.base_options.category_click_collapses_flyout = enabled;
        self.options.category_click_collapses_flyout = enabled;
        if !enabled {
            self.palette_collapsed = false;
        }
    }

    /// 組み込みの Scratch パレットの代わりに、指定した XML 全体をパレットにする。
    /// `None` に戻すと Scratch のテンプレートを使う。
    pub fn set_toolbox_xml(&mut self, xml: Option<String>) {
        if self.custom_toolbox_xml != xml {
            self.custom_toolbox_xml = xml;
            self.defaults = None;
            self.flyout_dirty = true;
        }
    }

    /// 現在のワークスペース。埋め込み側からの読み取り専用。
    pub fn workspace(&self) -> &blocks_model::Workspace {
        &self.workspace
    }

    pub fn flyout_workspace(&self) -> &blocks_model::Workspace {
        &self.flyout.workspace
    }

    /// 選択中のワークスペースブロック。
    pub fn selected_block(&self) -> Option<&str> {
        self.selected_block.as_deref()
    }

    /// 開いているインライン入力またはメニューのブロックと欄名。
    pub fn editing_field(&self) -> Option<(&str, &str)> {
        self.field
            .as_ref()
            .map(|edit| (edit.block.as_str(), edit.field.arg.name.as_str()))
    }

    /// キャンバスの位置と倍率。埋め込み側が再読み込みの前後で保てるようにする。
    pub fn pan_zoom(&self) -> (Vec2, f32) {
        (self.pan, self.zoom)
    }

    /// キャンバスの位置と倍率を戻す。
    pub fn set_pan_zoom(&mut self, pan: Vec2, zoom: f32) {
        self.pan = pan;
        self.zoom = zoom.clamp(self.min_zoom(), self.max_zoom());
    }

    /// 移動ドラッグで脚本が外れる前のワークスペース。
    pub fn drag_before_workspace(&self) -> Option<&Workspace> {
        self.drag.as_ref().and_then(|drag| drag.before.as_ref())
    }

    /// 外部のドラッグ中だけ、配置済みの入力欄に仮の文字を重ねる。
    pub fn preview_field(&mut self, block: Id, name: String, value: String) {
        self.field_preview = Some((block, name, value));
    }

    pub fn clear_field_preview(&mut self) {
        self.field_preview = None;
    }

    /// 履歴と変更通知を作らずに表示値だけを直す。外側の文書が正本の埋め込み向け。
    pub fn patch_workspace(&mut self, update: impl FnOnce(&mut blocks_model::Workspace)) {
        update(&mut self.workspace);
        self.layout_dirty = true;
    }

    /// ワークスペースを 1 回の undo 単位として書き換える。
    pub fn update_workspace(
        &mut self,
        rt: &mut dyn Runtime,
        update: impl FnOnce(&mut blocks_model::Workspace),
    ) {
        let before = self.workspace.clone();
        update(&mut self.workspace);
        self.finish(before, rt);
    }

    pub fn set_hooks(&mut self, hooks: Option<Arc<dyn Hooks>>) {
        self.hooks = hooks;
    }

    /// undo/redo を埋め込み側に任せる。キーは消費せず、右クリックの履歴項目も出さない。
    pub fn set_external_history(&mut self, external: bool) {
        self.external_history = external;
    }

    /// 手続きダイアログに 1z 固有の出力名欄を足す。
    pub fn set_procedure_outputs_enabled(&mut self, enabled: bool) {
        self.procedure_outputs_enabled = enabled;
    }

    /// 今のワークスペースにある定義の編集ダイアログを開く。
    pub fn edit_procedure_definition(&mut self, id: &str) -> bool {
        let mutation = self
            .workspace
            .blocks
            .get(id)
            .filter(|block| block.opcode == "procedures_definition")
            .and_then(|block| block.inputs.get("custom_block"))
            .and_then(|input| input.visible())
            .and_then(|prototype| self.workspace.blocks.get(prototype))
            .and_then(|prototype| prototype.mutation.clone());
        if let Some(mutation) = mutation {
            self.dialog = Some(widgets::Dialog::Procedure(
                widgets::Procedure::from_mutation(&mutation),
            ));
            true
        } else {
            false
        }
    }

    /// モデルを直接読むエディターでは、VM 用の XML と JSON の生成を省く。
    pub fn enable_local_edits(&mut self) {
        self.local_edit = Some(false);
    }

    pub fn take_local_edit(&mut self) -> bool {
        self.local_edit.as_mut().is_some_and(std::mem::take)
    }

    pub fn take_addon_actions(&mut self) -> Vec<AddonAction> {
        std::mem::take(&mut self.addon_actions)
    }

    pub fn set_script_drop_zone(&mut self, rect: Option<Rect>) {
        self.script_drop_zone = rect;
    }

    pub fn take_script_drop(&mut self) -> Option<ScriptDrop> {
        self.script_drop.take()
    }

    /// Drain a Find Bar reveal request made by a modified click
    /// (`find-bar/userscript.js:748-824`). rw-app forwards it to
    /// [`rw_addons::blocks::BlockAddons::focus_find_on`] before drawing the Find Bar.
    pub fn take_find_focus(&mut self) -> Option<FindFocus> {
        self.find_focus.take()
    }

    pub fn dragging_script(&self) -> bool {
        self.drag.as_ref().is_some_and(Drag::from_workspace)
    }

    pub fn workspace_drop(&self, pointer: Pos2) -> Option<(Rect, Pos2)> {
        self.workspace_rect.contains(pointer).then(|| {
            (self.workspace_rect, self.view(self.workspace_rect).world(pointer))
        })
    }

    /// Mark a running script with the Scratch stack-glow color.
    pub fn set_highlight(&mut self, block_id: &str, enabled: bool) {
        if enabled {
            self.script_glows.insert(block_id.to_owned());
        } else {
            self.script_glows.remove(block_id);
        }
    }

    /// Mark a single running block with its secondary-color block glow.
    pub fn set_block_glow(&mut self, block_id: &str, enabled: bool) {
        if enabled {
            self.block_glows.insert(block_id.to_owned());
        } else {
            self.block_glows.remove(block_id);
        }
    }

    pub fn set_executing_blocks(&mut self, ids: &[String]) {
        if self.executing_blocks != ids {
            self.executing_blocks.clear();
            self.executing_blocks.extend_from_slice(ids);
        }
    }

    pub fn block_count(&self) -> usize {
        self.workspace.blocks.values().filter(|b| !b.shadow).count()
            + self
                .drag
                .as_ref()
                .filter(|drag| drag.from_workspace())
                .map_or(0, |drag| {
                    drag.workspace.blocks.values().filter(|b| !b.shadow).count()
                })
    }

    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::StageColorSampled {
                x,
                y,
                width,
                height,
                rgba,
                pixels,
                selected,
            } => {
                if self.field.as_ref().is_some_and(|field| field.eyedropper)
                    && width
                        .checked_mul(*height)
                        .and_then(|area| area.checked_mul(4))
                        == Some(pixels.len())
                {
                    self.stage_color = Some(StageColor {
                        point: pos2(*x, *y),
                        rgba: *rgba,
                        image: egui::ColorImage::from_rgba_unmultiplied([*width, *height], pixels),
                        selected: *selected,
                    });
                }
            }
            Event::StageEyedropperEnded => {
                if !self
                    .stage_color
                    .as_ref()
                    .is_some_and(|sample| sample.selected)
                {
                    self.stage_color = None;
                    if let Some(field) = &mut self.field {
                        field.eyedropper = false;
                    }
                }
            }
            Event::ProjectLoaded => {
                self.cancel_drag();
                // Detached `<g>` clones live on the parent SVG and are dropped with it when a new
                // project loads, so no animation may survive the load.
                self.disposing.clear();
                self.history = History::default();
                self.positions.clear();
                self.target_cache.clear();
                self.pending.clear();
                self.pending_binary.clear();
                self.binary_hash = None;
                self.workspace = Workspace::default();
                self.definitions = Definitions::default();
                self.extension_definitions.clear();
                self.last_blocks_json.clear();
                self.extension_xml.clear();
                self.toolbox_target = None;
                self.flyout_fields.clear();
                self.layout_dirty = true;
                self.flyout_dirty = true;
                self.search_generation = self.search_generation.wrapping_add(1);
                self.zoom = self.default_zoom();
                self.pan = Vec2::ZERO;
                // The flyout keeps its scroll position across project loads: upstream's
                // `onWorkspaceUpdate` rebuilds the toolbox through `updateToolbox` →
                // `Flyout.show`, which re-lays-out the same blocks and leaves the scrollbar's
                // handle where it was (`containers/blocks.jsx:465-510`,
                // `core/flyout_base.js:469-604`, `core/flyout_vertical.js:496-540`); only a
                // category click scrolls it (`Toolbox.setSelectedItem(item, false)`). Resetting
                // to 0 here jumped the palette to the top whenever a project finished loading
                // (bug #1208). `clamp_scroll` still bounds it to the new content.
                self.flyout_scroll_target = None;
                self.last_added_category = None;
                self.field = None;
                self.editing_comment = None;
                self.editing_comment_before = None;
                self.stage_color = None;
                self.context_block = None;
                self.context_from_flyout = false;
                self.dialog = None;
                self.script_glows.clear();
                self.block_glows.clear();
                self.flash = None;
                self.flash_pending = None;
                self.report = None;
                self.flyout_report_map.clear();
                self.last_motion_xy = None;
                self.pending_alerts.clear();
                self.load_generation = self.load_generation.wrapping_add(1);
                self.ingest_notice_generation = None;
                self.monitor_specs.clear();
                self.monitors.clear();
            }
            Event::WorkspaceUpdate { target, xml } => {
                if let Ok((workspace, report)) = Workspace::parse_reported(xml) {
                    if let Some(notice) = report.notice() {
                        // One alert per load, and only when the editor had to repair the payload
                        // (hostile or corrupt scripts). A clean load stays silent.
                        self.queue_ingest_notice(notice);
                    }
                    self.pending_binary.remove(target);
                    self.pending.insert(target.clone(), workspace);
                }
            }
            Event::WorkspaceBinary { target, data } => {
                self.pending.remove(target);
                self.pending_binary
                    .insert(target.clone(), (hash_bytes(data), data.clone()));
            }
            Event::ToolboxUpdate {
                target,
                xml,
                blocks_json,
            } => {
                if *blocks_json != self.last_blocks_json {
                    self.last_blocks_json.clone_from(blocks_json);
                    if let Some(definitions) = load_extensions(blocks_json) {
                        self.definitions = definitions;
                        for extension in self.extension_definitions.values() {
                            for (opcode, definition) in extension {
                                self.definitions
                                    .entry(opcode.clone())
                                    .or_insert_with(|| definition.clone());
                            }
                        }
                        self.target_cache.clear();
                        self.layout_dirty = true;
                        self.flyout_dirty = true;
                    }
                }
                let xml_changed = self.extension_xml != *xml || self.toolbox_target != *target;
                if xml_changed {
                    self.extension_xml.clone_from(xml);
                    self.toolbox_target.clone_from(target);
                    self.flyout_dirty = true;
                    self.flyout_fields.clear();
                    self.monitor_specs.clear();
                }
            }
            Event::ExtensionAdded { id, category_json }
            | Event::BlocksInfoUpdate { id, category_json } => {
                if let Some(definitions) = definitions::category_definitions(category_json) {
                    self.definitions.extend(definitions.clone());
                    self.extension_definitions.insert(id.clone(), definitions);
                    self.target_cache.clear();
                    self.layout_dirty = true;
                    self.flyout_dirty = true;
                }
            }
            Event::ScriptGlow { id, active } => self.set_highlight(id, *active),
            Event::BlockGlow { id, active } => self.set_block_glow(id, *active),
            Event::ProcedureReturnsEnabled => {
                self.flyout_dirty = true;
            }
            Event::VisualReport { id, value } => {
                if self.pending_copy_report.as_deref() == Some(id.as_str()) {
                    self.pending_copy_report = None;
                    self.pending_clipboard_text = Some(value.clone());
                } else {
                    self.report = Some((id.clone(), value.clone()));
                    self.report_serial = self.report_serial.wrapping_add(1);
                }
            }
            Event::MonitorsUpdate { monitors_json } => {
                if let Ok(entries) = serde_json::from_str::<Vec<Value>>(monitors_json) {
                    self.monitors = entries
                        .iter()
                        .filter(|m| m["visible"] == true)
                        .filter_map(|m| m["id"].as_str().map(str::to_owned))
                        .collect();
                }
            }
            _ => {}
        }
    }

    /// Queue the ingest repair notice once for this project load.
    ///
    /// `pending_alerts` is emptied every frame, so comparing the text only collapses duplicates
    /// that arrive before the next paint. A changed binary snapshot of the same oversized
    /// workspace would otherwise raise the truncation notice again.
    fn queue_ingest_notice(&mut self, notice: String) {
        if self.ingest_notice_generation == Some(self.load_generation) {
            return;
        }
        self.ingest_notice_generation = Some(self.load_generation);
        self.pending_alerts.push(notice);
    }

    fn synchronize(&mut self, state: &mut AppState, rt: &mut dyn Runtime) {
        for msg in self.pending_alerts.drain(..) {
            state.modals.alert(rw_core::Alert::warn(msg));
        }
        let shared_palette = self.local_edit.is_some() && self.custom_toolbox_xml.is_some();
        if self.target != state.editing_target {
            self.cancel_drag();
            self.cancel_field(rt);
            self.editing_comment = None;
            self.editing_comment_before = None;
            self.last_motion_xy = None;
            if let Some(old) = self.target.take() {
                self.positions.insert(old.clone(), (self.pan, self.zoom));
                if !self.layout_dirty
                    && !self.workspace.blocks.is_empty()
                    && let Some(palette) = self.palette_signature
                {
                    let workspace = std::mem::take(&mut self.workspace);
                    let layout = std::mem::take(&mut self.layout);
                    let binary_hash = self.binary_hash.take();
                    self.target_cache.retain(|entry| entry.target != old);
                    self.target_cache.push(CachedTarget {
                        target: old,
                        palette,
                        flatten: self.flatten,
                        binary_hash,
                        workspace,
                        layout,
                    });

                }
            }
            self.target.clone_from(&state.editing_target);
            self.zoom_settle_at = 0.0;
            self.history = History::default();
            self.pending
                .retain(|id, _| self.target.as_ref() == Some(id));
            self.pending_binary
                .retain(|id, _| self.target.as_ref() == Some(id));
            (self.pan, self.zoom) = state
                .editing_target
                .as_ref()
                .and_then(|id| self.positions.get(id))
                .copied()
                .unwrap_or_else(|| (Vec2::ZERO, self.default_zoom()));
            self.highlight_reset();
            let restored = self
                .target
                .as_deref()
                .and_then(|id| {
                    self.palette_signature.and_then(|sig| {
                        self.target_cache
                            .iter()
                            .position(|entry| entry.target == id && entry.palette == sig)
                    })
                })
                .map(|idx| self.target_cache.remove(idx));
            if self.target_cache.len() > 6 {
                self.target_cache.remove(0);
            }
            if let Some(cached) = restored {
                self.workspace = cached.workspace;
                self.layout = cached.layout;
                self.flatten = cached.flatten;
                self.binary_hash = cached.binary_hash;
                self.layout_dirty = false;
                self.search_generation = self.search_generation.wrapping_add(1);
            } else {
                self.workspace = Workspace::default();
                self.layout = Layout::default();
                self.binary_hash = None;
                self.layout_dirty = true;
            }
            self.flyout_dirty |= !shared_palette;
            if !shared_palette && self.toolbox_target != self.target {
                rt.send(Command::GetToolbox {
                    target: self.target.clone(),
                });
            }
        }
        if let Some((hash, data)) = self
            .target
            .as_ref()
            .and_then(|target| self.pending_binary.remove(target))
            && self.binary_hash != Some(hash)
            && let Some((mut next, report)) = Workspace::from_binary_reported(&data)
        {
            if let Some(notice) = report.notice() {
                // Same one-alert path as `WorkspaceUpdate`. The pending-alert vec is drained
                // every frame, so a later binary snapshot of this load must not raise it again.
                self.queue_ingest_notice(notice);
            }
            self.binary_hash = Some(hash);
            next.restore_prototype_arguments();
            if self.workspace != next {
                self.cancel_drag();
                self.workspace = next;
                self.layout_dirty = true;
                self.flyout_dirty = true;
                self.context_block = None;
                self.editing_comment = None;
                self.editing_comment_before = None;
                self.cancel_field(rt);
                self.drop_stale_dialog();
            }
        }
        if let Some(next) = self
            .target
            .as_ref()
            .and_then(|target| self.pending.remove(target))
            && self.workspace != next
        {
            self.binary_hash = None;
            self.cancel_drag();
            self.workspace = next;
            self.layout_dirty = true;
            self.flyout_dirty |= !shared_palette;
            self.context_block = None;
            self.editing_comment = None;
            self.editing_comment_before = None;
            self.cancel_field(rt);
            self.drop_stale_dialog();
        }
        if !shared_palette && !state.procedure_returns_enabled
            && self.workspace.blocks.values().any(|b| {
                b.opcode == "procedures_return"
                    || (b.opcode == "procedures_call"
                        && b.mutation
                            .as_ref()
                            .and_then(|m| m.attr("return"))
                            .is_some())
            })
        {
            state.procedure_returns_enabled = true;
            self.flyout_dirty = true;
        }
    }

    fn drop_stale_dialog(&mut self) {
        let stale = match &self.dialog {
            Some(widgets::Dialog::DeleteVariable(id)) => !self.workspace.variables.contains_key(id),
            Some(widgets::Dialog::Procedure(procedure)) => {
                procedure.editing.as_deref().is_some_and(|old| {
                    !self.workspace.blocks.values().any(|block| {
                        block.opcode == "procedures_prototype"
                            && block.mutation.as_ref().and_then(|m| m.attr("proccode")) == Some(old)
                    })
                })
            }
            _ => false,
        };
        if stale {
            self.dialog = None;
        }
    }

    fn cancel_field(&mut self, rt: &mut dyn Runtime) {
        if self.field.take().is_some_and(|edit| edit.eyedropper) {
            raw(rt, "stageEyedropper.cancel", json!([]));
        }
        self.stage_color = None;
    }

    fn highlight_reset(&mut self) {
        self.selected_block = None;
        self.context_block = None;
        self.context_from_flyout = false;
        self.field = None;
        self.dialog = None;
        self.script_glows.clear();
        self.block_glows.clear();
    }

    fn layout_after_edit(
        &self, ctx: &Context, state: &AppState, palette: Palette, changed: [Option<&str>; 2],
    ) -> Layout {
        let previous = (self.local_edit.is_some()
            && (!self.layout_dirty || !self.pending_changed_blocks.is_empty()))
        .then(|| (&self.layout, changed.map(|id| id.and_then(|id| self.layout.script_index_of(id)))));
        Layout::build_reusing(
            ctx, &self.workspace, &self.definitions, palette, None,
            |b, a| toolbox::menu_options(&self.workspace, state, b, a),
            None, self.flatten, previous,
        )
    }

    /// Rebuild the workspace layout from the current model and invalidate dependents.
    ///
    /// Every place that assigns a fresh `Layout::build` must go through here: the Find Bar item
    /// memo keys on `search_generation`, so a rebuild that skips the bump leaves the dropdown
    /// listing blocks that no longer exist (or missing new ones). Centralising it makes that
    /// impossible to forget.
    fn rebuild_layout(&mut self, ctx: &Context, state: &AppState, palette: Palette) {
        self.layout = Layout::build_with_flatten(
            ctx,
            &self.workspace,
            &self.definitions,
            palette,
            None,
            |block, arg| toolbox::menu_options(&self.workspace, state, block, arg),
            None,
            self.flatten,
        );
        self.pending_changed_blocks.clear();
        self.layout_dirty = false;
        self.search_generation = self.search_generation.wrapping_add(1);
    }

    /// Adopt a layout that was built separately (drag/snap paths translate an existing one for
    /// the GPU fast path), still invalidating the Find Bar memo.
    fn adopt_layout(&mut self, layout: Layout) {
        self.layout = layout;
        self.pending_changed_blocks.clear();
        self.layout_dirty = false;
        self.search_generation = self.search_generation.wrapping_add(1);
    }

    fn rebuild(&mut self, ctx: &Context, state: &AppState, theme: &Theme, palette: Palette) {
        let locale = rw_i18n::locale();
        // The locale code alone cannot tell when a lazily fetched wasm locale
        // pack finished loading, so keep the table revision in the signature too.
        let translations = rw_i18n::revision();
        let signature = (
            theme.mode,
            theme.accent,
            self.options.dark_blocks || theme.blocks == BlockTheme::Dark,
            self.options.high_contrast_blocks || theme.blocks == BlockTheme::HighContrast,
            locale,
            translations,
        );
        if self.palette_signature != Some(signature) {
            if self
                .palette_signature
                .is_some_and(|prev| prev.4 != locale || prev.5 != translations)
            {
                self.target_cache.clear();
                self.flyout_fields.clear();
                if let Some(field) = &mut self.field {
                    field.cached_options = None;
                }
            }
            self.palette_signature = Some(signature);
            self.layout_dirty = true;
            self.flyout_dirty = true;
        }
        // 操作中は既存の頂点を拡大し、字形を更新する時刻に輪郭の精度も合わせる。
        let flatten = geometry::Flatten::new(self.zoom, ctx.pixels_per_point());
        if flatten != self.flatten {
            if !self.layout_dirty && self.last_time < self.zoom_settle_at {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                    self.zoom_settle_at - self.last_time,
                ));
            } else {
                self.flatten = flatten;
                self.layout_dirty = true;
            }
        }
        let flyout_flatten = geometry::Flatten::new(START_SCALE, ctx.pixels_per_point());
        if flyout_flatten != self.flyout_flatten {
            self.flyout_flatten = flyout_flatten;
            self.flyout_dirty = true;
        }
        layout::set_context_flatten(ctx, self.zoom, ctx.pixels_per_point());
        // 共通パレットの XML は set_toolbox_xml で変更時にだけ破棄する。
        if self.defaults.is_none() || self.local_edit.is_none() || self.custom_toolbox_xml.is_none() {
            let mut defaults = toolbox::Defaults::new(state);
            defaults.set_xml_override(self.custom_toolbox_xml.clone());
            if self.defaults.as_ref() != Some(&defaults) {
                self.defaults = Some(defaults);
                self.flyout_fields.clear();
                self.flyout_dirty = true;
            }
        }
        // `api.js:509-534` patches the addon-block colours/names only after the first `addBlock`
        // call, which the debugger addon makes; with the addon disabled TurboWarp draws those
        // procedure calls like any other custom block.
        let debugger_blocks = self
            .addon_settings
            .as_deref()
            .is_some_and(|settings| settings.enabled("debugger"));
        if self.debugger_blocks != debugger_blocks {
            self.debugger_blocks = debugger_blocks;
            self.target_cache.clear();
            self.layout_dirty = true;
            self.flyout_dirty = true;
        }
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("rw-addon-debugger-blocks"), debugger_blocks)
        });
        let motion_xy = (!state.running)
            .then(|| state.editing().filter(|t| !t.is_stage))
            .flatten()
            .map(|t| (t.x.round() as i32, t.y.round() as i32));
        if self.layout_dirty {
            if !self.pending_changed_blocks.is_empty() && self.pending_changed_blocks.len() <= 2 {
                let changed = self.pending_changed_blocks.clone();
                let layout = self.layout_after_edit(
                    ctx,
                    state,
                    palette,
                    [changed.first().map(String::as_str), changed.get(1).map(String::as_str)],
                );
                self.adopt_layout(layout);
            } else {
                self.pending_changed_blocks.clear();
                self.rebuild_layout(ctx, state, palette);
            }
            if let Some(drag) = &mut self.drag {
                // The rebuilt layout omits the dragged stack. A temporary marker produced
                // against the previous layout also needs new script indices.
                drag.hidden_script = None;
                if drag.preview.take().is_some() {
                    drag.snap = None;
                    ctx.request_repaint();
                }
            }
        }
        if self.flyout_dirty {
            if let Some(defaults) = self.defaults.as_ref() {
                let prev_categories: BTreeSet<String> = self
                    .flyout
                    .categories
                    .iter()
                    .map(|c| c.id.clone())
                    .collect();
                self.flyout = Flyout::build(
                    ctx,
                    defaults,
                    &self.extension_xml,
                    &self.workspace,
                    &self.definitions,
                    palette,
                    state,
                    &self.flyout_fields,
                );
                self.category_row_heights =
                    toolbox::category_row_heights(ctx, &self.flyout.categories);
                if !prev_categories.is_empty()
                    && let Some(added) = self
                        .flyout
                        .categories
                        .iter()
                        .rev()
                        .find(|c| !prev_categories.contains(&c.id))
                {
                    self.last_added_category = Some(added.id.clone());
                }
                self.last_motion_xy = motion_xy;
                self.flyout_dirty = false;
            }
        } else if let Some((x, y)) = motion_xy
            && self.last_motion_xy != Some((x, y))
        {
            self.last_motion_xy = Some((x, y));
            if self.flyout.set_motion_xy(x, y)
                && let Some(defaults) = self.defaults.as_ref()
            {
                self.flyout = Flyout::build(
                    ctx,
                    defaults,
                    &self.extension_xml,
                    &self.workspace,
                    &self.definitions,
                    palette,
                    state,
                    &self.flyout_fields,
                );
                self.category_row_heights =
                    toolbox::category_row_heights(ctx, &self.flyout.categories);
            }
        }
    }

    pub(crate) fn category_row_height_at(&self, index: usize) -> f32 {
        self.category_row_heights
            .get(index)
            .copied()
            .filter(|h| *h > 0.0)
            .unwrap_or(input::CATEGORY_ROW)
    }

    /// Scroll the flyout and category rail directly to `category_id` (`WP-7`).
    pub(crate) fn select_category(
        &mut self,
        category_id: &str,
        flyout: Rect,
        categories: Rect,
    ) -> bool {
        let compact = self
            .addon_settings
            .as_deref()
            .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
        let columns = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("columns"));
        let ext_h = if columns {
            input::columns_footer_height(&self.flyout.categories)
        } else if compact.active {
            compact.toolbox_ext_btn_height
        } else {
            input::EXTENSION_HEIGHT
        };
        let (row_heights, fallback_row_h): (&[f32], f32) = if columns {
            (&[], input::columns_row_height(compact))
        } else if compact.active {
            (&[], 36.0)
        } else {
            (&self.category_row_heights, input::CATEGORY_ROW)
        };
        let rail_h = (categories.height() - ext_h).max(0.0);
        let Some((flyout_scroll, category_scroll)) = self.flyout.category_scroll_target(
            category_id,
            flyout.height(),
            rail_h,
            row_heights,
            fallback_row_h,
            self.category_scroll,
        ) else {
            return false;
        };
        self.flyout_scroll = flyout_scroll.min(self.flyout_limit(flyout));
        self.flyout_scroll_target = None;
        if columns {
            if let Some(idx) = self
                .flyout
                .categories
                .iter()
                .position(|c| c.id == category_id)
            {
                let (rows, _) = self.category_rects(categories);
                let row = rows[idx];
                let visible_top = categories.top();
                let visible_bottom = visible_top + rail_h;
                self.category_scroll += (row.bottom() - visible_bottom).max(0.0)
                    + (row.top() - visible_top).min(0.0);
            }
        } else {
            self.category_scroll = category_scroll;
        }
        true
    }

    /// Consume `AppState::pending_select_category` once the requested category (or newly added
    /// custom extension for `"*"`) is present in `self.flyout.categories` (`WP-7`).
    pub(crate) fn apply_pending_select_category(
        &mut self,
        state: &mut AppState,
        flyout: Rect,
        categories: Rect,
    ) {
        let Some(requested) = state.pending_select_category.clone() else {
            return;
        };
        let target = if requested == "*" {
            let Some(added) = self.last_added_category.clone() else {
                return;
            };
            added
        } else {
            requested
        };
        if self.select_category(&target, flyout, categories) {
            state.pending_select_category = None;
            if self.last_added_category.as_deref() == Some(target.as_str()) {
                self.last_added_category = None;
            }
        }
        // `Blockly.Toolbox.prototype.selectCategoryById` is wrapped by the addon to ignore every
        // programmatic re-selection while the palette is closed in "category click" mode
        // (scratch-gui/src/addons/addons/hide-flyout/userscript.js:204-210).
        if self.hide_flyout_active
            && self.flyout_settings.map(|(toggle, _, _)| toggle)
                == Some(addon_hooks::FlyoutToggle::Category)
            && !self.flyout_category_toggle
        {
            self.flyout_category_selected = false;
        }
    }

    /// Select the toolbox category, dialog, or context menu for a capture.
    pub fn test_state(&mut self, name: &str) {
        self.capture_state = Some(name.to_owned());
        self.capture_context = None;
        self.dialog = None;
        self.field = None;
        self.flyout_scroll = 0.0;
        self.flyout_scroll_target = None;
        self.category_scroll = 0.0;
    }

    fn apply_capture_state(&mut self, workspace: Rect, flyout: Rect, rt: &mut dyn Runtime) {
        let Some(name) = self.capture_state.take() else {
            return;
        };
        let category = match name.as_str() {
            "modal-variable" | "modal-list" => Some("variables"),
            "modal-make-a-block" => Some("my-blocks"),
            name => name.strip_prefix("code-"),
        };
        if let Some(index) = category.and_then(|category| {
            [
                "motion",
                "looks",
                "sound",
                "events",
                "control",
                "sensing",
                "operators",
                "variables",
                "my-blocks",
            ]
            .iter()
            .position(|name| *name == category)
        }) && let Some(category) = self.flyout.categories.get(index)
        {
            self.flyout_scroll = self
                .flyout
                .scroll_to_category_y(category.y, toolbox::flyout_view_height(flyout.height()));
        }
        self.dialog = match name.as_str() {
            "modal-variable" | "modal-list" => Some(widgets::Dialog::Variable {
                request: None,
                kind: if name == "modal-list" {
                    "list".into()
                } else {
                    String::new()
                },
                id: None,
                value: String::new(),
                local: false,
                cloud: false,
                target_block: None,
            }),
            "modal-make-a-block" => Some(widgets::Dialog::Procedure(Default::default())),
            _ => None,
        };
        match name.as_str() {
            "context-workspace" => {
                let point = pos2(workspace.left() + 60.0, workspace.top() + 60.0);
                self.context_at = self.view(workspace).world(point);
                self.context_block = None;
                self.capture_context = Some(point);
            }
            "context-block" => {
                if let Some(source) = self.flyout.workspace.roots.first().cloned()
                    && let Some(block) = self.flyout.layout.block(&source)
                {
                    let before = self.workspace.clone();
                    let point = pos2(workspace.right() - 138.0, workspace.top() + 157.0);
                    let view = self.flyout_view(flyout);
                    let picked = view.rect(block.bounds).center().floor();
                    let offset = picked - view.point(block.at);
                    let at = self.view(workspace).world(point - offset);
                    let seed = self.new_id();
                    let mut index = 0;
                    self.context_block =
                        self.workspace
                            .import(&self.flyout.workspace, &source, at, true, || {
                                index += 1;
                                format!("{seed}-{index}")
                            });
                    self.finish(before, rt);
                    self.context_at = at;
                    self.capture_context = Some(point);
                }
            }
            _ => {}
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut AppState,
        rt: &mut dyn Runtime,
        theme: &Theme,
    ) {
        let size = ui.available_size();
        if !size.x.is_finite() || !size.y.is_finite() || size.min_elem() <= 0.0 {
            return;
        }
        // `procedures_definition`/save handlers spawn animations outside `input`, so the frame time
        // has to be published before any of them can run.
        self.last_time = ui.input(|input| input.time);
        // Publish the workspace zoom for chrome painters that must match Blink's text
        // antialiasing mode (see `rw_theme::text::lcd_text_enabled`).
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("rw_workspace_zoom"),
                self.zoom,
            )
        });
        if let Some(text) = self.pending_clipboard_text.take() {
            rw_addons::blocks::copy_text_to_clipboard(ui.ctx(), &text);
        }
        let (outer, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let rtl = rw_i18n::is_rtl();
        // The SVG workspace sits one pixel inside the injection div's border.
        let rect = outer.translate(Vec2::splat(1.0));
        let active_addons = rw_addons::Addons::settings_for(ui.ctx());
        let columns_enabled = active_addons
            .as_deref()
            .is_some_and(|s| s.enabled("columns"));
        let hide_flyout_enabled = active_addons
            .as_deref()
            .is_some_and(|s| s.enabled("hide-flyout"));
        let compact = active_addons
            .as_deref()
            .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
        let (categories, flyout_full) = if columns_enabled {
            // scratch-gui/src/addons/addons/columns/style.css:2 (width: 310px),
            // userscript.js:68 (flyout width += 60px category rail)
            let col_w = (CATEGORY_WIDTH + FLYOUT_WIDTH).min(rect.width());
            let cat_h = input::columns_menu_height(&self.flyout.categories, compact)
                + input::columns_footer_height(&self.flyout.categories);
            if rtl {
                let categories = Rect::from_min_max(
                    pos2((rect.right() - col_w).max(rect.left()), rect.top()),
                    pos2(rect.right(), (rect.top() + cat_h).min(outer.bottom())),
                );
                let flyout = Rect::from_min_max(
                    pos2(categories.left(), categories.bottom()),
                    pos2(rect.right(), rect.bottom()),
                );
                (categories, flyout)
            } else {
                let categories = Rect::from_min_max(
                    rect.min,
                    pos2(
                        (rect.left() + col_w).min(rect.right()),
                        (rect.top() + cat_h).min(outer.bottom()),
                    ),
                );
                let flyout = Rect::from_min_max(
                    pos2(rect.left(), categories.bottom()),
                    pos2(categories.right(), rect.bottom()),
                );
                (categories, flyout)
            }
        } else if rtl {
            let categories = Rect::from_min_max(
                pos2((rect.right() - CATEGORY_WIDTH).max(rect.left()), rect.top()),
                pos2(rect.right(), outer.bottom()),
            );
            let flyout = Rect::from_min_max(
                pos2(
                    (categories.left() - FLYOUT_WIDTH).max(rect.left()),
                    rect.top(),
                ),
                pos2(categories.left(), rect.bottom()),
            );
            (categories, flyout)
        } else {
            let categories = Rect::from_min_max(
                rect.min,
                pos2(
                    (rect.left() + CATEGORY_WIDTH).min(rect.right()),
                    outer.bottom(),
                ),
            );
            let flyout = Rect::from_min_max(
                categories.right_top(),
                pos2(
                    (categories.right() + FLYOUT_WIDTH).min(rect.right()),
                    rect.bottom(),
                ),
            );
            (categories, flyout)
        };
        // `[dir="ltr"] .blocklyFlyout.sa-flyoutClose { margin-left: calc(0px -
        // var(--sa-flyout-width) - 10px) }` (hide-flyout/style.css:38-41): the closed flyout sits
        // its own width *plus 10px* to the left, and the `transition-property: margin` declared on
        // `.blocklyFlyout` / `.blocklyFlyoutScrollbar` (style.css:33-36) slides it there.
        // `scratch-gui/navigation/ACTIVATE_TAB` for the code tab. The addon's reducer listener
        // only fires while the addon is enabled (userscript.js:115-127).
        let tab_is_code = state.tab == rw_core::EditorTab::Code;
        self.flyout_tab_activated = tab_is_code && !self.flyout_tab_was_code;
        self.flyout_tab_was_code = tab_is_code;
        self.hide_flyout_open_rect = flyout_full;
        // `mouseenter`/`mouseleave` fire on the element as the browser laid it out for the event,
        // i.e. with the `margin` the previous frame's transition left in place.
        let hit_flyout =
            self.slid_flyout_frame(flyout_full, rtl, hide_flyout_enabled, self.flyout_progress);
        let hit_flyout = if hide_flyout_enabled {
            hit_flyout.intersect(toolbox::flyout_slide_clip(flyout_full, rtl))
        } else {
            hit_flyout
        };
        self.refresh_addon_options(ui, categories, hit_flyout);
        let flyout =
            self.slid_flyout_frame(flyout_full, rtl, hide_flyout_enabled, self.flyout_progress);
        let workspace = if hide_flyout_enabled {
            // Keep workspace origin constant when hide-flyout is active so scripts never jump.
            if columns_enabled {
                rect
            } else if rtl {
                Rect::from_min_max(rect.min, pos2(categories.left(), rect.bottom()))
            } else {
                Rect::from_min_max(categories.right_top(), rect.max)
            }
        } else if rtl {
            Rect::from_min_max(
                rect.min,
                pos2(
                    if self.options.show_flyout {
                        flyout.left()
                    } else if columns_enabled {
                        rect.right()
                    } else {
                        categories.left()
                    },
                    rect.bottom(),
                ),
            )
        } else {
            Rect::from_min_max(
                if self.options.show_flyout {
                    flyout.right_top()
                } else if columns_enabled {
                    rect.min
                } else {
                    categories.right_top()
                },
                rect.max,
            )
        };
        self.workspace_rect = workspace;
        // scratch-blocks core/workspace_svg.js:2102–2147 excludes the toolbox rail
        // from the scroll viewport. The flyout overlays that viewport.
        self.scroll_view_rect = if columns_enabled {
            rect
        } else if rtl {
            Rect::from_min_max(rect.min, pos2(categories.left(), rect.bottom()))
        } else {
            Rect::from_min_max(categories.right_top(), rect.max)
        };
        // Keep the workspace world origin fixed at the flyout-open left edge when `hide-flyout`
        // slides the flyout off-screen so blocks never jump on hover/open, project load, or target
        // switch (scratch-gui/src/addons/addons/hide-flyout/style.css:38-41).
        self.hide_flyout_origin_offset = if hide_flyout_enabled && !rtl {
            vec2((flyout_full.right() - workspace.min.x).max(0.0), 0.0)
        } else {
            Vec2::ZERO
        };
        let palette = Palette::new(
            theme,
            self.options.dark_blocks || theme.blocks == BlockTheme::Dark,
            self.options.high_contrast_blocks || theme.blocks == BlockTheme::HighContrast,
        );
        self.synchronize(state, rt);
        self.rebuild(ui.ctx(), state, theme, palette);
        if columns_enabled {
            let height = input::columns_menu_height(&self.flyout.categories, compact)
                + input::columns_footer_height(&self.flyout.categories);
            if (rect.top() + height).min(outer.bottom()) != categories.bottom() {
                // Match the addon's toolbox ResizeObserver after rebuilding the category list.
                ui.ctx().request_repaint();
            }
        }
        self.apply_pending_select_category(state, flyout, categories);
        self.apply_capture_state(workspace, flyout, rt);
        state.block_drop_feedback = None;
        if !self.block_gesture(ui, &response, workspace) {
            self.input(
                ui, &response, workspace, flyout, categories, state, rt, palette,
            );
        }
        state.dragging_block = self.drag.is_some();
        self.rebuild(ui.ctx(), state, theme, palette);
        #[cfg(target_arch = "wasm32")]
        let _ = browser_text::capture_palette(self, flyout);
        self.draw(ui, outer, workspace, flyout, categories, state, rt, theme, palette);
        self.draw_dispose_effects(ui, outer, workspace, palette);
        self.context_menu(ui, &response, workspace, flyout, state, rt, palette);
        self.show_field(ui, outer, workspace, flyout, state, rt, theme, palette);
        self.show_dialog(ui, state, rt, theme);
        for msg in self.pending_alerts.drain(..) {
            state.modals.alert(rw_core::Alert::warn(msg));
        }
    }

    /// Unrounded workspace view (matches Blockly's floating-point `scrollX`/`scrollY` used
    /// during zoom pivot calculation so repeated zooms never accumulate rounding drift,
    /// `scratch-blocks/core/workspace_svg.js:1766-1774`).
    fn exact_view(&self, workspace: Rect) -> View {
        View {
            origin: workspace.min + self.hide_flyout_origin_offset + self.pan,
            zoom: self.zoom,
        }
    }

    /// Rendered workspace view with translation rounded via JS `Math.round` (`floor(v + 0.5)`),
    /// matching `Blockly.WorkspaceSvg.prototype.translate` (`scratch-blocks/core/workspace_svg.js:873-874`)
    /// and `Blockly.Grid.prototype.moveTo` (`scratch-blocks/core/grid.js:185-186`).
    fn view(&self, workspace: Rect) -> View {
        let offset = self.hide_flyout_origin_offset + self.pan;
        View {
            origin: workspace.min + vec2(js_round(offset.x), js_round(offset.y)),
            zoom: self.zoom,
        }
    }

    /// World-space rectangle of the visible `rect` at `view`, widened by [`layout::CULL_MARGIN`].
    ///
    /// Painters and hit-tests both clip to the widget, so this is the only region that can be
    /// visible; passing it to the culling helpers keeps per-frame work proportional to what the
    /// user can see instead of to the whole workspace.
    fn viewport(&self, rect: Rect, view: View) -> Rect {
        Rect::from_min_max(view.world(rect.min), view.world(rect.max)).expand(layout::CULL_MARGIN)
    }

    /// Paint every live `disposeUiEffect` clone and retire the finished ones.
    ///
    /// `Blockly.BlockAnimations.disposeUiStep_` (`scratch-blocks/core/block_animations.js:63-79`)
    /// runs on a 10 ms `setTimeout` until `percent = ms / 150` passes 1, and per step applies
    /// `translate(x, y) scale(percent_remaining)` where
    /// `x = clone.translateX_ + (rtl ? -1 : 1) * clone.bBox_.width * workspaceScale / 2 * percent`
    /// and `y = clone.translateY_ + clone.bBox_.height * workspaceScale * percent`.
    ///
    /// The clone is a deep copy of the block's `<g>` appended to the parent SVG, so it lives in
    /// *screen* space at workspace scale: the offsets already include `workspaceScale`, and the
    /// scale it applies is `(1 - percent) * workspaceScale`, i.e. workspace units scaled down from
    /// the fixed original size rather than from the live zoom.
    fn draw_dispose_effects(&mut self, ui: &egui::Ui, outer: Rect, workspace: Rect, palette: Palette) {
        if self.disposing.is_empty() {
            return;
        }
        let now = ui.input(|input| input.time);
        // `percent = ms / 150` (scratch-blocks/core/block_animations.js:66).
        const DURATION: f64 = 0.150;
        self.disposing.retain(|effect| {
            let elapsed = now - effect.started;
            // `if (percent > 1) goog.dom.removeNode(clone)` (`:67-69`).
            elapsed / DURATION <= 1.0
        });
        if self.disposing.is_empty() {
            return;
        }
        // The 10 ms `setTimeout` chain (`:76-77`) repaints continuously while a clone lives.
        ui.ctx().request_repaint();
        let painter = ui
            .painter()
            .with_clip_rect(ui.painter().clip_rect().intersect(outer));
        let view = self.view(workspace);
        for effect in &mut self.disposing {
            // Build the clone's own layout once, from the snapshot workspace left at the origin.
            if effect.layout.is_none() {
                let choices = |block: &model::Block, arg: &definitions::Arg| {
                    toolbox::menu_options(&self.workspace, &AppState::default(), block, arg)
                };
                effect.layout = Some(Layout::build(
                    ui.ctx(),
                    &effect.workspace,
                    &self.definitions,
                    palette,
                    None,
                    choices,
                ));
            }
            let Some(layout) = &effect.layout else {
                continue;
            };
            let percent = ((now - effect.started) / DURATION) as f32;
            let percent = percent.clamp(0.0, 1.0);
            // `disposeUiStep_` (`:70-75`): `translateX_/Y_` is in parent SVG (screen) pixels,
            // while `bBox_` is in workspace units scaled by `workspaceScale`.
            let origin = view.point(effect.origin)
                + vec2(
                    if effect.rtl { -1.0 } else { 1.0 } * effect.bbox.x * effect.scale / 2.0
                        * percent,
                    effect.bbox.y * effect.scale * percent,
                );
            // `scale = (1 - percent) * workspaceScale` (`:73`). The clone shrinks about its own
            // top-left, exactly like the SVG `scale()` in the transform list.
            let scale = (1.0 - percent) * effect.scale;
            if scale <= 0.0 {
                continue;
            }
            render::draw(
                &painter,
                layout,
                outer,
                View { origin, zoom: scale },
                self.format,
                WidgetId::unique((&self.instance_key, "dispose")),
                None,
                &[],
                None,
                None,
                Vec::new(),
            );
        }
    }

    /// The flyout's rectangle after the addon's `margin` transition: `.sa-flyoutClose` moves it
    /// by `calc(0px - var(--sa-flyout-width) - 10px)` (hide-flyout/style.css:38-46).
    pub(crate) fn slid_flyout_frame(&self, flyout: Rect, rtl: bool, enabled: bool, progress: f32) -> Rect {
        if !enabled {
            return flyout;
        }
        let slide = (1.0 - progress) * (flyout.width() + addon_hooks::FLYOUT_HIDDEN_MARGIN);
        if rtl {
            flyout.translate(vec2(slide, 0.0))
        } else {
            flyout.translate(vec2(-slide, 0.0))
        }
    }

    fn visible_flyout(&self, rect: Rect) -> Rect {
        if self.hide_flyout_active {
            rect.intersect(toolbox::flyout_slide_clip(
                self.hide_flyout_open_rect,
                rw_i18n::is_rtl(),
            ))
        } else {
            rect
        }
    }

    fn flyout_view(&self, flyout: Rect) -> View {
        // scratch-blocks/core/flyout_vertical.js:248,300-301 -> WorkspaceSvg.translate (Math.round)
        View {
            origin: flyout.min
                + vec2(
                    -js_round(self.flyout_scroll_x),
                    js_round(toolbox::FLYOUT_SCROLLBAR_PADDING - self.flyout_scroll),
                ),
            zoom: START_SCALE,
        }
    }

    fn new_id(&mut self) -> Id {
        self.sequence += 1;
        format!("{}-{:x}", self.instance_key, self.sequence)
    }

    fn min_zoom(&self) -> f32 {
        self.options.min_zoom.max(0.01)
    }
    fn max_zoom(&self) -> f32 {
        self.options.max_zoom.max(self.min_zoom())
    }

    /// The zoom a fresh workspace starts at.
    ///
    /// Upstream fixes this at inject time from `Blocks.defaultOptions.zoom.startScale`
    /// (scratch-gui/src/containers/blocks.jsx:781-786, `BLOCKS_DEFAULT_SCALE` from
    /// lib/layout-constants.js:39), before any addon can touch the live
    /// `zoomOptions.startScale` (scratch-blocks/core/inject.js:278). `custom-zoom` only rewrites
    /// that option afterwards, so it changes the zoom *reset* button
    /// (scratch-blocks/core/zoom_controls.js:295) and never the starting scale.
    fn default_zoom(&self) -> f32 {
        self.base_options
            .start_zoom
            .clamp(self.min_zoom(), self.max_zoom())
    }

    fn zoom_to(&mut self, point: Pos2, workspace: Rect, zoom: f32) {
        let world = self.exact_view(workspace).world(point);
        self.zoom_settle_at = self.last_time + render::ATLAS_ZOOM_DEBOUNCE_SECS;
        self.zoom = zoom.clamp(self.min_zoom(), self.max_zoom());
        self.pan = point
            - workspace.min
            - self.hide_flyout_origin_offset
            - world.to_vec2() * self.zoom;
    }

    fn finish(&mut self, before: Workspace, rt: &mut dyn Runtime) {
        self.create_default_broadcasts(&before);
        if before == self.workspace {
            return;
        }
        if let Some(edited) = &mut self.local_edit {
            *edited = true;
        } else {
            let group = self.new_id();
            emit_changes(&before, &self.workspace, &group, rt);
        }
        if before.variables != self.workspace.variables
            || procedures_changed(&before, &self.workspace)
        {
            self.flyout_dirty = true;
        }
        // フィールド値だけの変更なら、変わったブロックのスクリプトだけ測り直せる。
        if self.local_edit.is_some() && before.roots == self.workspace.roots {
            let mut changed = Vec::new();
            let mut field_only = before.blocks.len() == self.workspace.blocks.len();
            if field_only {
                for (id, block) in &self.workspace.blocks {
                    match before.blocks.get(id) {
                        Some(old) if old != block => {
                            if old.opcode != block.opcode
                                || old.at != block.at
                                || old.shadow != block.shadow
                                || old.inputs != block.inputs
                                || old.next != block.next
                                || old.mutation != block.mutation
                                || old.attrs != block.attrs
                            {
                                field_only = false;
                                break;
                            }
                            changed.push(id.clone());
                            if changed.len() > 2 {
                                field_only = false;
                                break;
                            }
                        }
                        Some(_) => {}
                        None => {
                            field_only = false;
                            break;
                        }
                    }
                }
            }
            self.pending_changed_blocks = if field_only { changed } else { Vec::new() };
        }
        if !self.external_history {
            self.history.record(before);
        }
        self.binary_hash = None;
        self.layout_dirty = true;
    }

    fn create_default_broadcasts(&mut self, before: &Workspace) {
        let broadcasts: Vec<_> = self
            .workspace
            .blocks
            .iter()
            .filter(|(id, _)| !before.blocks.contains_key(*id))
            .filter_map(|(id, block)| {
                let field = block.fields.get("BROADCAST_OPTION")?;
                (field.id.is_none() && !field.text.is_empty())
                    .then(|| (id.clone(), field.text.clone()))
            })
            .collect();
        for (block_id, name) in broadcasts {
            let existing = self
                .workspace
                .variables
                .iter()
                .find(|(_, variable)| {
                    variable.kind == "broadcast_msg" && variable.name.eq_ignore_ascii_case(&name)
                })
                .map(|(id, _)| id.clone());
            let id = existing.unwrap_or_else(|| {
                let id = self.new_id();
                self.workspace.variables.insert(
                    id.clone(),
                    model::Variable {
                        name: name.clone(),
                        kind: "broadcast_msg".into(),
                        ..model::Variable::default()
                    },
                );
                id
            });
            let field = self
                .workspace
                .blocks
                .get_mut(&block_id)
                .and_then(|b| b.fields.get_mut("BROADCAST_OPTION"))
                .expect("broadcast field exists");
            field.id = Some(id);
            field.variable_type = Some("broadcast_msg".into());
        }
    }

    fn history(&mut self, redo: bool, rt: &mut dyn Runtime) {
        let from = if redo {
            &mut self.history.redo
        } else {
            &mut self.history.undo
        };
        let Some(destination) = from.pop() else {
            return;
        };
        let prior = match destination {
            UndoEntry::Workspace(workspace) => {
                let prior = std::mem::replace(&mut self.workspace, workspace);
                let group = self.new_id();
                emit_changes(&prior, &self.workspace, &group, rt);
                UndoEntry::Workspace(prior)
            }
            UndoEntry::Broadcast(token) => {
                if !rw_addons::blocks::set_broadcast_history(token, redo) {
                    return;
                }
                UndoEntry::Broadcast(token)
            }
        };
        let to = if redo {
            &mut self.history.undo
        } else {
            &mut self.history.redo
        };
        to.push(prior);
        self.selected_block = None;
        self.layout_dirty = true;
        self.flyout_dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn start_drag(
        &mut self,
        ctx: &Context,
        id: Id,
        from_flyout: bool,
        start: Pos2,
        workspace: Rect,
        flyout: Rect,
        state: &AppState,
        palette: Palette,
    ) {
        let source = if from_flyout {
            &self.flyout.workspace
        } else {
            &self.workspace
        };
        let layout = if from_flyout {
            &self.flyout.layout
        } else {
            &self.layout
        };
        let Some(block) = layout.block(&id) else {
            return;
        };
        let Some(src_block) = source.blocks.get(&id) else {
            return;
        };
        let src_opcode = src_block.opcode.clone();
        let src_shadow = src_block.shadow;
        let view = if from_flyout {
            self.flyout_view(flyout)
        } else {
            self.view(workspace)
        };
        let origin_at = block.at;
        let offset = view.world(start) - origin_at;
        let at = self.view(workspace).world(start) - offset;
        let mut floating = Workspace::default();
        let modifiers = ctx.input(|input| input.modifiers);
        let has_parent = source.parent_of(id.as_str()).is_some();
        let behavior = self.addon_settings.as_deref().map(|settings| {
            settings.block_drag(rw_addons::blocks::DragGesture {
                modifiers,
                flyout: from_flyout,
                context_menu_duplicate: false,
                already_duplicating: false,
                procedure_definition: src_opcode == "procedures_definition",
                has_parent,
                shadow: src_shadow,
            })
        });
        let single = behavior.is_some_and(|behavior| behavior.single_block);
        // Scratch duplicates the shadow arguments on a custom block definition.
        let duplicate_argument = src_shadow && src_opcode.starts_with("argument_reporter_");
        let is_duplicate =
            from_flyout || duplicate_argument || behavior.is_some_and(|behavior| behavior.duplicate);
        // 埋め込み側が履歴を受け持つときは全体の複製をせず、戻すための差分だけを持つ。
        let patch_mode = !is_duplicate && self.local_edit.is_some();
        let source = if from_flyout {
            source.duplicate_source(&id)
        } else if patch_mode {
            Workspace::default()
        } else {
            source.clone()
        };
        let (root, before, patch, hidden_script, drag_layout) = if is_duplicate {
            let Some(root) = floating.import(&source, &id, Pos2::ZERO, !single, || self.new_id())
            else {
                return;
            };
            if duplicate_argument && let Some(block) = floating.blocks.get_mut(&root) {
                block.shadow = false;
            }
            // The import positioned everything relative to the root at the origin; store comments in
            // absolute workspace coordinates like a stolen stack so one offset serves both paths.
            for comment in floating.comments.values_mut() {
                comment.at += origin_at.to_vec2();
            }
            (root, None, None, None, None)
        } else {
            let root_script = if !single && !has_parent {
                self.layout.script_index_of(&id)
            } else {
                None
            };
            let patch = patch_mode.then(|| GrabPatch {
                parent: self.workspace.parent_of(id.as_str()).and_then(|socket| {
                    let parent_id = socket.parent().clone();
                    self.workspace
                        .blocks
                        .get(&parent_id)
                        .map(|b| (parent_id.clone(), b.clone()))
                }),
                root_block: self.workspace.blocks.get(&id).cloned().unwrap_or_default(),
                roots: self.workspace.roots.clone(),
            });
            if single {
                self.heal_next(&id);
            }
            let ids = self.workspace.descendants(&id);
            let ids_len = ids.len();
            let comment_source: &Workspace = if patch_mode { &self.workspace } else { &source };
            floating.comments.extend(
                comment_source
                    .comments
                    .iter()
                    .filter(|(_, c)| c.block.as_deref().is_some_and(|cid| ids.contains(cid)))
                    .map(|(cid, c)| (cid.clone(), c.clone())),
            );
            floating.roots.push(id.clone());
            // 塊が今の配置で連続していれば、頂点を共有して切り出す。
            let sliced = if single {
                None
            } else {
                let opacity = self
                    .addon_settings
                    .as_deref()
                    .map_or(1.0, |s| {
                        s.block_opacity(rw_addons::theme::StackAppearance::Dragging)
                    });
                if opacity < 1.0 {
                    None
                } else if let Some(script_idx) = self.layout.script_index_of(&id)
                    && let Some(&(_, root_idx)) = self.layout.block_index.get(&id)
                {
                    let range = root_idx..root_idx + ids_len;
                    let script = &self.layout.scripts[script_idx];
                    if range.end <= script.blocks.len()
                        && script.blocks[range.clone()]
                            .iter()
                            .all(|b| ids.contains(b.id.as_str()))
                    {
                        self.layout.slice_script(
                            script_idx,
                            range,
                            -origin_at.to_vec2(),
                            opacity,
                        )
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if patch_mode {
                // 差分だけ持つときは複製せず、塊をそのまま外へ移す。
                let owned: Vec<Id> = ids.iter().map(|id| (*id).to_owned()).collect();
                for desc_id in &owned {
                    if let Some(b) = self.workspace.blocks.remove(desc_id.as_str()) {
                        floating.blocks.insert(desc_id.clone(), b);
                    }
                }
                self.workspace.comments.retain(|_, c| {
                    c.block
                        .as_deref()
                        .is_none_or(|cid| !owned.iter().any(|o| o == cid))
                });
            } else {
                for desc_id in &ids {
                    if let Some(b) = self.workspace.blocks.get(*desc_id) {
                        floating.blocks.insert((*desc_id).to_owned(), b.clone());
                    }
                }
            }
            if let Some(root_block) = floating.blocks.get_mut(&id) {
                root_block.at = Pos2::ZERO;
            }
            // 塊の配置は、残り側を作り直す前に今の配置から作り置く。
            let drag_layout = sliced.unwrap_or_else(|| {
                Layout::build_reusing(
                    ctx,
                    &floating,
                    &self.definitions,
                    palette,
                    Some(rw_addons::theme::StackAppearance::Dragging),
                    |b, a| toolbox::menu_options(&self.workspace, state, b, a),
                    None,
                    self.flatten,
                    Some((&self.layout, [self.layout.script_index_of(&id), None])),
                )
            });
            self.workspace.remove_tree(&id);
            if root_script.is_none() {
                if self.local_edit.is_some() {
                    let layout = self.layout_after_edit(ctx, state, palette, [Some(&id), None]);
                    self.adopt_layout(layout);
                } else {
                    self.layout_dirty = true;
                }
            }
            (
                id,
                if patch_mode { None } else { Some(source) },
                patch,
                root_script,
                Some(drag_layout),
            )
        };
        self.field = None;
        let layout = drag_layout.unwrap_or_else(|| {
            let previous = if from_flyout {
                &self.flyout.layout
            } else {
                &self.layout
            };
            Layout::build_reusing(
                ctx,
                &floating,
                &self.definitions,
                palette,
                Some(rw_addons::theme::StackAppearance::Dragging),
                |b, a| toolbox::menu_options(&self.workspace, state, b, a),
                None,
                self.flatten,
                Some((previous, [None, None])),
            )
        });
        let deletable = before.as_ref().map_or_else(
            || self.can_delete_stack(&floating, &root, false),
            |before| self.can_delete_stack(before, &root, false),
        );
        let procedure_blocked = before.as_ref().map_or_else(
            || self.is_procedure_blocked(&floating, &root, false),
            |before| self.is_procedure_blocked(before, &root, false),
        );
        self.drag_shadow_texture = None;
        self.drag_shadow_tiles.clear();
        self.drag_shadow_tile_bounds.clear();
        self.drag = Some(Drag {
            root,
            workspace: floating,
            layout,
            before,
            patch,
            deletable,
            procedure_blocked,
            offset,
            at,
            origin_at,
            hidden_script,
            click_to_drop: false,
            snap: None,
            preview: None,
        });
    }

    fn cancel_drag(&mut self) {
        if let Some(mut drag) = self.drag.take() {
            let from_workspace = drag.from_workspace();
            if let Some(old) = drag.before.take() {
                self.workspace = old;
            } else if let Some(patch) = drag.patch.take() {
                // 差分だけ戻す: 外した塊とコメントを戻し、親と根の並びを掴む前の姿にする。
                let root = drag.root.clone();
                for (block_id, block) in std::mem::take(&mut drag.workspace.blocks) {
                    self.workspace.blocks.insert(block_id, block);
                }
                for (comment_id, comment) in std::mem::take(&mut drag.workspace.comments) {
                    self.workspace.comments.insert(comment_id, comment);
                }
                if let Some((parent_id, parent)) = patch.parent {
                    self.workspace.blocks.insert(parent_id, parent);
                }
                if let Some(block) = self.workspace.blocks.get_mut(&root) {
                    *block = patch.root_block;
                }
                self.workspace.roots = patch.roots;
            }
            if from_workspace && drag.hidden_script.is_none() {
                self.layout_dirty = true;
            }
        }
        self.press = None;
    }

    fn ensure_imported_variables(
        &mut self,
        source: &Workspace,
        imported_root: &str,
        is_stage: bool,
    ) {
        let mut remap: BTreeMap<Id, Id> = BTreeMap::new();
        let ids: Vec<Id> = self
            .workspace
            .descendants(imported_root)
            .into_iter()
            .map(str::to_owned)
            .collect();
        for bid in &ids {
            let Some(block) = self.workspace.blocks.get(bid) else {
                continue;
            };
            for field in block.fields.values() {
                let Some(var_id) = field.id.as_ref() else {
                    continue;
                };
                if self.workspace.variables.contains_key(var_id) || remap.contains_key(var_id) {
                    continue;
                }
                let Some(src_var) = source.variables.get(var_id) else {
                    continue;
                };
                if let Some((existing_id, _)) = self.workspace.variables.iter().find(|(_, v)| {
                    v.kind == src_var.kind
                        && if src_var.kind == "broadcast_msg" {
                            v.name.eq_ignore_ascii_case(&src_var.name)
                        } else {
                            v.name == src_var.name
                        }
                }) {
                    remap.insert(var_id.clone(), existing_id.clone());
                } else {
                    let mut cloned = src_var.clone();
                    if is_stage {
                        cloned.local = false;
                    }
                    self.workspace.variables.insert(var_id.clone(), cloned);
                }
            }
        }
        if !remap.is_empty() {
            for bid in &ids {
                if let Some(block) = self.workspace.blocks.get_mut(bid) {
                    for field in block.fields.values_mut() {
                        if let Some(var_id) = field.id.as_ref()
                            && let Some(next_id) = remap.get(var_id)
                        {
                            field.id = Some(next_id.clone());
                        }
                    }
                }
            }
        }
    }

    fn paste_blocks(
        &mut self,
        source: &Workspace,
        id: &str,
        mut at: Pos2,
        include_next: bool,
        is_stage: bool,
        rt: &mut dyn Runtime,
    ) -> Option<Id> {
        // Place a duplicate at the copied coordinates unless a block is already there.
        while self
            .layout
            .scripts
            .iter()
            .flat_map(|script| &script.blocks)
            .any(|block| {
                self.workspace.blocks.contains_key(&block.id)
                    && (at - block.at).abs().max_elem() <= 1.0
            })
        {
            at += vec2(connect::SNAP_RADIUS, connect::SNAP_RADIUS * 2.0);
        }
        let old = self.workspace.clone();
        let mut target = std::mem::take(&mut self.workspace);
        let imported = target.import(source, id, at, include_next, || self.new_id());
        self.workspace = target;
        if let Some(root_id) = imported.as_deref() {
            self.ensure_imported_variables(source, root_id, is_stage);
        }
        self.selected_block = imported.clone();
        self.finish(old, rt);
        imported
    }

    fn is_procedure_blocked(&self, workspace: &Workspace, id: &str, heal: bool) -> bool {
        let Some(root) = workspace.blocks.get(id) else {
            return false;
        };
        if root.shadow || root.attrs.get("deletable").is_some_and(|v| v == "false") {
            return false;
        }
        let heal = if root.opcode == "procedures_definition" {
            false
        } else {
            heal
        };
        let mut deleted = workspace.descendants(id);
        if heal && let Some(next) = root.next.as_deref() {
            let kept = workspace.descendants(next);
            deleted.retain(|block_id| !kept.contains(block_id));
        }
        for &block_id in &deleted {
            let Some(block) = workspace.blocks.get(block_id) else {
                continue;
            };
            if block.opcode != "procedures_definition" {
                continue;
            }
            let Some(proto_id) = block
                .inputs
                .get("custom_block")
                .and_then(model::Input::visible)
            else {
                continue;
            };
            let Some(proccode) = workspace
                .blocks
                .get(proto_id)
                .and_then(|proto| proto.mutation.as_ref())
                .and_then(|mutation| mutation.attr("proccode"))
            else {
                continue;
            };
            let in_use = workspace.blocks.iter().any(|(other_id, other)| {
                !deleted.contains(other_id.as_str())
                    && other.opcode == "procedures_call"
                    && other
                        .mutation
                        .as_ref()
                        .and_then(|m| m.attr("proccode"))
                        == Some(proccode)
            });
            if in_use {
                return true;
            }
        }
        false
    }

    fn can_delete_stack(&self, workspace: &Workspace, id: &str, heal: bool) -> bool {
        let Some(root) = workspace.blocks.get(id) else {
            return false;
        };
        if root.shadow || root.attrs.get("deletable").is_some_and(|v| v == "false") {
            return false;
        }
        !self.is_procedure_blocked(workspace, id, heal)
    }

    fn warn_procedure_used(&mut self) {
        self.pending_alerts.push(
            definitions::block_msg_or(
                "PROCEDURE_USED",
                "To delete a block definition, first remove all uses of the block",
            )
            .into_owned(),
        );
    }

    fn remove_block(&mut self, id: &str, heal: bool, rt: &mut dyn Runtime) {
        let heal = if self
            .workspace
            .blocks
            .get(id)
            .is_some_and(|b| b.opcode == "procedures_definition")
        {
            false
        } else {
            heal
        };
        if !self.can_delete_stack(&self.workspace, id, heal) {
            if self.is_procedure_blocked(&self.workspace, id, heal) {
                self.warn_procedure_used();
            }
            return;
        }
        let old = self.workspace.clone();
        // `Blockly.BlockSvg.prototype.dispose` unplugs (`healStack`) before `disposeUiEffect`
        // (`core/block_svg.js:876-879`), so only the deleted block/subtree animates away while
        // healed followers remain on the workspace.
        if heal {
            self.heal_next(id);
        }
        self.spawn_dispose_effect(id);
        self.workspace.remove_tree(id);
        self.selected_block = None;
        self.finish(old, rt);
        if let Some(settings) = self.addon_settings.as_deref() {
            settings.play_editor_sound("delete");
        }
    }

    /// `Blockly.BlockAnimations.disposeUiEffect` (scratch-blocks/core/block_animations.js:35-51).
    ///
    /// The reference deep-clones the block's `<g>` into the parent SVG at
    /// `workspace.getSvgXY(svgGroup)` and animates that clone. RustWarp snapshots the doomed stack,
    /// remembers the dispose origin, the clone's `getBBox()` size and the workspace scale, then
    /// `draw_dispose_effects` paints it shrinking and sliding down for 150 ms.
    fn spawn_dispose_effect(&mut self, id: &str) {
        // `getSvgXY(svgGroup)` is the block's `getRelativeToSurfaceXY()`: the top-left of the block
        // in workspace units, which the layout already tracks (`PlacedBlock::at`).
        let Some(origin) = self.layout.block(id).map(|block| block.at) else {
            return;
        };
        // `clone.getBBox()` sizes the clone's ink, not its layout box: the reference's `bBox_`
        // wraps the painted path, which for a stack is its outline (plus the 1wu stroke).
        let Some(bbox) = self.layout.block(id).map(|block| block.bounds.size()) else {
            return;
        };
        let mut doomed = Workspace::default();
        let ids = self.workspace.descendants(id);
        for descendant in &ids {
            if let Some(block) = self.workspace.blocks.get(*descendant) {
                doomed.blocks.insert((*descendant).to_owned(), block.clone());
            }
        }
        doomed.comments.extend(
            self.workspace
                .comments
                .iter()
                .filter(|(_, comment)| {
                    comment
                        .block
                        .as_deref()
                        .is_some_and(|block| ids.contains(block))
                })
                .map(|(comment_id, comment)| (comment_id.clone(), comment.clone())),
        );
        doomed.roots.push(id.to_owned());
        // `placeNewBlock_`/`domToBlock` position a clone at (0, 0); the dispose transform carries
        // the real origin, so the layout must not bake it in twice.
        if let Some(root) = doomed.blocks.get_mut(id) {
            root.at = Pos2::ZERO;
        }
        self.disposing.push(Disposing {
            workspace: doomed,
            layout: None,
            origin,
            rtl: rw_i18n::is_rtl(),
            bbox,
            scale: self.zoom,
            started: self.last_time,
        });
    }

    fn heal_next(&mut self, id: &str) {
        let Some(next) = self.workspace.blocks.get(id).and_then(|block| block.next.clone()) else {
            return;
        };
        let parent = self.workspace.parent_of(id);
        let at = self.layout.block(id).map_or(Pos2::ZERO, |block| block.at);
        self.workspace.detach(&next, at);
        if let Some(parent) = parent {
            self.workspace.detach(id, at);
            self.workspace.connect(&next, &parent, true, at);
        }
    }
}

/// JavaScript `Math.round(v)` (`floor(v + 0.5)`), rounding halves toward +∞,
/// matching `Blockly.WorkspaceSvg.prototype.translate`
/// (`scratch-blocks/core/workspace_svg.js:873-874`) and
/// `Blockly.Grid.prototype.moveTo` (`scratch-blocks/core/grid.js:185-186`).
pub(crate) fn js_round(v: f32) -> f32 {
    (v + 0.5).floor()
}

fn send(rt: &mut dyn Runtime, event: Value) {
    rt.send(Command::BlockEvent {
        json: event.to_string(),
    });
}

fn raw(rt: &mut dyn Runtime, method: &str, args: Value) {
    rt.send(Command::Raw {
        method: method.into(),
        args_json: args.to_string(),
    });
}

fn emit_changes(before: &Workspace, after: &Workspace, group: &str, rt: &mut dyn Runtime) {
    for mut event in changes(before, after) {
        event["group"] = json!(group);
        send(rt, event);
    }
}

fn procedures_changed(before: &Workspace, after: &Workspace) -> bool {
    let prototypes = |workspace: &Workspace| {
        workspace
            .blocks
            .iter()
            .filter(|(_, block)| block.opcode == "procedures_prototype")
            .map(|(id, block)| (id.clone(), block.mutation.clone()))
            .collect::<Vec<_>>()
    };
    prototypes(before) != prototypes(after)
}

#[cfg(test)]
thread_local! {
    static LAYOUT_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static OUTLINE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static GLOW_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static VISIBILITY_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The pure text helpers that block, mutation and toolbox XML are built from.
///
/// Exposed for the out-of-workspace property tests in `tear/rust` (which depend on this crate by
/// path and cannot reach private modules); not part of the editor's API.
#[doc(hidden)]
pub mod text {
    pub use crate::definitions::{darken, parse_color};
    pub use crate::model::{
        ProcPart, escape, escape_proccode_label, is_valid_xml_char, parse_proccode,
    };
    pub use crate::toolbox::flyout_defaults_xml;
    pub use egui::Color32;

    /// [`escape`] into a fresh `String`.
    pub fn escape_text(value: &str) -> String {
        let mut out = String::new();
        escape(&mut out, value);
        out
    }

    /// Parse a `<xml>` workspace payload and re-serialize every script through
    /// [`crate::model::Workspace::block_xml`], the same serializer the editor hands to scratch-vm.
    ///
    /// `None` when the input is not a well-formed workspace document.
    pub fn workspace_xml_roundtrip(xml: &str) -> Option<(String, Vec<String>)> {
        let workspace = crate::model::Workspace::parse(xml).ok()?;
        let mut out = String::from("<xml>");
        let mut ids = Vec::new();
        for root in &workspace.roots {
            let (script, mut script_ids) = workspace.block_xml(root, |_| true);
            out.push_str(&script);
            ids.append(&mut script_ids);
        }
        out.push_str("</xml>");
        Some((out, ids))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RecordingRuntime(Vec<Value>);

    impl Runtime for RecordingRuntime {
        fn send(&mut self, command: Command) {
            if let Command::BlockEvent { json } = command {
                self.0.push(serde_json::from_str(&json).unwrap());
            }
        }

        fn poll(&mut self) -> Vec<Event> {
            Vec::new()
        }

        fn set_stage_rect(&mut self, _: Option<[f32; 4]>) {}
    }

    #[test]
    fn steady_code_pane_frames_reuse_layouts_and_visibility() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(Some(wgpu::TextureFormat::Rgba8Unorm));
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: r#"<xml>
                <block id="hat" type="event_whenflagclicked" x="20" y="50">
                    <next><block id="move" type="motion_movesteps"/></next>
                </block>
                <block id="other" type="motion_turnright" x="20" y="180"/>
            </xml>"#.into(),
        });
        let mut frame = |editor: &mut Editor, events: &[Event]| {
            for event in events {
                state.apply(event);
                editor.on_event(event);
            }
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0))),
                    ..Default::default()
                },
                |ui| editor.show(ui, &mut state, &mut runtime, &theme),
            )
            .drop_without_applying_deltas();
        };
        let take_counts = || {
            (
                LAYOUT_BUILDS.replace(0),
                OUTLINE_BUILDS.replace(0),
                VISIBILITY_BUILDS.replace(0),
                GLOW_WALKS.replace(0),
            )
        };

        take_counts();
        frame(&mut editor, &[]);
        let (layouts, outlines, visibility, _) = take_counts();
        assert!(layouts >= 2 && outlines >= 3 && visibility >= 2);
        assert_eq!(editor.layout.scripts.len(), 2);
        assert!(!editor.flyout.layout.scripts.is_empty());

        for _ in 0..120 {
            frame(&mut editor, &[]);
        }
        assert_eq!(take_counts(), (0, 0, 0, 0));

        frame(
            &mut editor,
            &[
                Event::RunningChanged { running: true },
                Event::ScriptGlow { id: "hat".into(), active: true },
            ],
        );
        // Warm the stack glow once. Subsequent frames have position updates and a changing
        // block glow, but the stack glow's silhouette and both block layouts stay fixed.
        let (layouts, outlines, visibility, walks) = take_counts();
        assert_eq!((layouts, visibility, walks), (0, 0, 1));
        assert!(outlines > 0);
        for tick in 0..120 {
            frame(
                &mut editor,
                &[
                    Event::EditingTargetPosition {
                        target: "sprite".into(),
                        x: f64::from(tick),
                        y: 0.0,
                        direction: 90.0,
                    },
                    Event::BlockGlow { id: "move".into(), active: tick % 2 == 0 },
                ],
            );
        }
        assert_eq!(take_counts(), (0, 0, 0, 0));

        editor.pan.x += 40.0;
        frame(&mut editor, &[]);
        let (layouts, _, visibility, _) = take_counts();
        assert_eq!(layouts, 0);
        assert_eq!(visibility, 1, "panning only invalidates workspace culling");

        let before = editor.layout.solid.clone();
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let anchor = pos2(515.0, 270.0);
        let pivot = editor.exact_view(viewport).world(anchor);
        editor.zoom_to(anchor, viewport, 1.4);
        frame(&mut editor, &[]);
        assert!(Arc::ptr_eq(&before, &editor.layout.solid));
        assert!(editor.exact_view(viewport).point(pivot).distance(anchor) < 0.001);
        editor.zoom_settle_at = 0.0;
        editor.zoom = DEFAULT_START_ZOOM;
        frame(&mut editor, &[]);
        assert_eq!(bytemuck::cast_slice::<_, u8>(&before.vertices),
                   bytemuck::cast_slice::<_, u8>(&editor.layout.solid.vertices));
        take_counts();

        // 0.8 is a `Flatten` bucket edge (1.25⁻¹), so 0.675 → 0.81 crosses it and 0.85 does not.
        editor.zoom = 0.81;
        frame(&mut editor, &[]);
        let (layouts, _, visibility, _) = take_counts();
        // A zoom change that crosses a `Flatten` bucket re-triangulates the outlines so arcs keep
        // their authored shape at the new on-screen radius (bug #1208). A sub-bucket change only
        // invalidates culling.
        assert!(layouts > 0, "crossing a flatten bucket re-triangulates the outlines");
        assert!(visibility > 0, "a zoom rebuild also invalidates culling");

        editor.zoom = 0.85;
        frame(&mut editor, &[]);
        let (layouts, _, visibility, _) = take_counts();
        assert_eq!(layouts, 0, "a zoom inside the bucket reuses the layout");
        assert!(visibility > 0, "zooming invalidates culling");
    }

    #[test]
    fn focus_block_places_block_after_the_flyout_not_behind_it() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: r#"<xml><block id="hat" type="event_whenflagclicked" x="0" y="0"/></xml>"#.into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        for _ in 0..2 {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| editor.show(ui, &mut state, &mut runtime, &theme),
            )
            .drop_without_applying_deltas();
        }

        assert!(
            editor.workspace_rect.left() > editor.scroll_view_rect.left() + 200.0,
            "この配置では flyout 分だけ見える左端がずれている必要がある"
        );
        editor.pan = vec2(-400.0, -400.0);
        assert!(editor.focus_block("hat"));
        let workspace = editor.workspace_rect;
        let block = editor.layout.block("hat").expect("hat block layout");
        let top_left = editor.view(workspace).point(block.at);
        assert!(
            (top_left.x - (workspace.left() + 32.0)).abs() < 1.0,
            "flyout の下ではなく、見える左端から32pxの位置へ寄せる: {top_left:?}, {workspace:?}"
        );
        assert!(
            (top_left.y - (workspace.top() + 32.0)).abs() < 1.0,
            "上端も見える範囲から32pxの位置へ寄せる: {top_left:?}, {workspace:?}"
        );
    }

    /// 600個の鎖の真ん中をつかんで60回動かしても、配置を作り直さない。
    #[test]
    fn long_stack_drag_rebuilds_no_layout_per_move() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut xml = String::from(
            r#"<xml><block id="hat" type="event_whenflagclicked" x="40" y="40"><next>"#,
        );
        for i in 0..600 {
            xml += &format!(
                r#"<block id="b{i}" type="motion_movesteps"><field name="STEPS">1</field>"#
            );
            if i + 1 < 600 {
                xml += "<next>";
            }
        }
        xml += "</block>";
        for _ in 0..600 {
            xml += "</next></block>";
        }
        xml += "</xml>";
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml,
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut frame = |editor: &mut Editor, runtime: &mut RecordingRuntime, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| editor.show(ui, &mut state, runtime, &theme),
            )
            .drop_without_applying_deltas();
        };
        frame(&mut editor, &mut runtime, vec![]);
        frame(&mut editor, &mut runtime, vec![]);
        assert!(editor.block_count() >= 601, "600個の鎖が読み込めていない");
        assert!(editor.focus_block_start("b100"), "対象ブロックが配置されていない");
        frame(&mut editor, &mut runtime, vec![]);
        let workspace = editor.workspace_rect;
        let block_at = editor.layout.block("b100").unwrap().at;
        let button = |at: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let screen_at = editor.view(workspace).point(block_at + vec2(24.0, 12.0));
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(screen_at), button(screen_at, true)],
        );
        let mut at = screen_at + vec2(80.0, 0.0);
        frame(&mut editor, &mut runtime, vec![egui::Event::PointerMoved(at)]);
        assert!(editor.drag.is_some(), "ドラッグが始まらなかった");
        LAYOUT_BUILDS.replace(0);
        for _ in 0..60 {
            at += vec2(2.0, 0.0);
            frame(&mut editor, &mut runtime, vec![egui::Event::PointerMoved(at)]);
        }
        assert!(editor.drag.is_some(), "ドラッグが続いていない");
        assert_eq!(LAYOUT_BUILDS.replace(0), 0, "移動のたびに配置を作り直している");
        frame(&mut editor, &mut runtime, vec![button(at, false)]);
        assert!(editor.drag.is_none());
        assert!(editor.block_count() >= 601, "離したあともブロックが残っている");
        assert!(
            editor.layout.block("b100").unwrap().at.x > block_at.x + 100.0,
            "離した塊が新しい場所に配置されていない"
        );
    }

    /// Loading a project must not reset the block palette's scroll position: upstream's
    /// `onWorkspaceUpdate` re-lays-out the same flyout and leaves the scrollbar handle alone
    /// (`containers/blocks.jsx:465-510`, `core/flyout_base.js:469-604`).
    #[test]
    fn project_load_keeps_the_flyout_scroll_position() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut run = |editor: &mut Editor, state: &mut AppState| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, state, &mut runtime, &theme);
                },
            )
            .drop_without_applying_deltas();
        };
        run(&mut editor, &mut state);
        // Scroll the palette away from the top, then load a project.
        editor.flyout_scroll = 180.0;
        editor.flyout_dirty = true;
        run(&mut editor, &mut state);
        let before = editor.flyout_scroll;
        assert!(before > 0.0, "palette must start scrolled for this test");
        editor.on_event(&Event::ProjectLoaded);
        run(&mut editor, &mut state);
        assert!(
            editor.flyout_scroll > 0.0,
            "ProjectLoaded reset the palette scroll to {}",
            editor.flyout_scroll
        );
    }

    #[test]
    fn dropping_a_workspace_block_on_the_palette_deletes_it() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let sprite_xml = r#"<xml>
            <block id="mv" type="motion_movesteps" x="320" y="120">
                <value name="STEPS"><shadow id="num" type="math_number"><field name="NUM">10</field></shadow></value>
            </block>
        </xml>"#;
        // `ProjectLoaded` resets the workspace (`lib.rs` `Event::ProjectLoaded`), so the block has
        // to arrive after it — same ordering as the other editor tests.
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: sprite_xml.into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut origin = Pos2::ZERO;
        let mut frame = |editor: &mut Editor, runtime: &mut RecordingRuntime, events| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                origin = ui.cursor().min;
                editor.show(ui, &mut state, runtime, &theme);
            })
            .drop_without_applying_deltas();
            origin
        };
        let origin = frame(&mut editor, &mut runtime, vec![]);
        let workspace = editor.workspace_rect;
        // Palette geometry as laid out for this frame (`toolbox.rs` CATEGORY_WIDTH / FLYOUT_WIDTH).
        let categories = Rect::from_min_max(
            origin + vec2(1.0, 0.0),
            origin + vec2(1.0 + CATEGORY_WIDTH, 630.0),
        );
        let flyout = Rect::from_min_max(
            categories.right_top(),
            categories.right_bottom() + vec2(FLYOUT_WIDTH, 0.0),
        );

        // `WorkspaceSvg.isDeleteArea` semantics (`core/workspace_svg.js:1342-1357`,
        // `core/flyout_vertical.js:718-740`, `core/toolbox.js:295-303`).
        let flyout_pt = flyout.center();
        let rail_pt = categories.center();
        assert!(editor.over_delete_area(flyout_pt, flyout, categories));
        assert!(editor.over_delete_area(rail_pt, flyout, categories));
        assert!(
            editor.over_delete_area(pos2(2.0, 40.0), flyout, categories),
            "the whole rail height is a delete area, not just the middle"
        );
        assert!(
            !editor.over_delete_area(pos2(flyout_pt.x, -20.0), flyout, categories),
            "above the flyout is an outside drop (undo), not a delete"
        );

        // Dropping a workspace block on the flyout deletes it in the VM
        // (`BlockDragger.maybeDeleteBlock_`, `core/block_dragger.js:341-356`).
        assert_eq!(editor.block_count(), 1);
        let button = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let block_screen = editor
            .view(workspace)
            .point(editor.layout.block("mv").unwrap().at + vec2(24.0, 12.0));
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(block_screen), button(block_screen, true)],
        );
        frame(&mut editor, &mut runtime, vec![egui::Event::PointerMoved(flyout_pt)]);
        assert!(editor.drag.is_some(), "the drag must be in progress over the flyout");
        assert!(
            editor.drag_would_delete(flyout_pt, flyout, categories),
            "the dragged block would be deleted on release"
        );
        frame(&mut editor, &mut runtime, vec![button(flyout_pt, false)]);
        assert!(editor.drag.is_none());
        assert_eq!(editor.block_count(), 0, "dropping on the flyout deletes the block");
        assert!(
            runtime.0.iter().any(|event| event["type"] == "delete" && event["blockId"] == "mv"),
            "the VM receives a delete event for the dropped block: {:?}",
            runtime.0
        );

        // Same for the category rail. Use a fresh id so the editor's target sync cannot treat the
        // restored tree as the already-synced one.
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: sprite_xml.replace("\"mv\"", "\"mv2\"").into(),
        });
        frame(&mut editor, &mut runtime, vec![]);
        assert_eq!(editor.block_count(), 1);
        let rail_block = editor.layout.block("mv2").expect("restored block is laid out").at;
        let block_screen = editor.view(workspace).point(rail_block + vec2(24.0, 12.0));
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(block_screen), button(block_screen, true)],
        );
        frame(&mut editor, &mut runtime, vec![egui::Event::PointerMoved(rail_pt)]);
        assert!(editor.drag.is_some(), "the drag must be in progress over the rail");
        frame(&mut editor, &mut runtime, vec![button(rail_pt, false)]);
        assert_eq!(
            editor.block_count(),
            0,
            "dropping on the category rail deletes the block"
        );
    }

    #[test]
    fn flyout_drag_creates_a_vm_block_and_undo_deletes_it() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::default();
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: "<xml/>".into(),
        });
        editor.on_event(&Event::ProjectLoaded);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut origin = Pos2::ZERO;
        let mut frame = |editor: &mut Editor, runtime: &mut RecordingRuntime, events| {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                origin = ui.cursor().min;
                editor.show(ui, &mut state, runtime, &theme);
            })
            .drop_without_applying_deltas();
            origin
        };
        let origin = frame(&mut editor, &mut runtime, vec![]);
        let template = editor.flyout.layout.scripts.first().unwrap();
        // scratch-blocks flyout: 12px outer margin, 40px label and 12px gap,
        // all in block units. The canvas adds the 2px scrollbar inset.
        assert_eq!(template.blocks[0].at, pos2(12.0, 64.0));
        let from = origin
            + vec2(CATEGORY_WIDTH + 1.0, 3.0)
            + template.blocks[0].bounds.center().to_vec2() * START_SCALE;
        let to = origin + vec2(460.0, 180.0);
        let button = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(from), button(from, true)],
        );
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(to)],
        );
        frame(&mut editor, &mut runtime, vec![button(to, false)]);
        assert_eq!(editor.block_count(), 1);
        let create = &runtime.0[0];
        assert_eq!(create["type"], "create");
        let xml = create["xml"].as_str().unwrap();
        assert!(xml.contains("motion_movesteps"));
        assert!(xml.contains(">10</field>"));
        editor.history(false, &mut runtime);
        assert_eq!(editor.block_count(), 0);
        assert_eq!(runtime.0[1]["type"], "delete");
        editor.history(true, &mut runtime);
        assert_eq!(editor.block_count(), 1);
        assert_eq!(runtime.0[2]["blockId"], runtime.0[0]["blockId"]);
    }

    #[test]
    fn hovered_long_flyout_block_stays_clipped_to_the_flyout() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::default();
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: "<xml/>".into(),
        });
        editor.set_toolbox_xml(Some(
            r##"<xml><category name="Drawing" id="drawing" colour="#123456" secondaryColour="#0E2A40" tertiaryColour="#0A1F30"><block type="wide_test_command"></block></category></xml>"##.into(),
        ));
        editor.on_event(&Event::ToolboxUpdate {
            target: Some("sprite".into()),
            xml: String::new(),
            blocks_json: json!([
                {
                    "type": "wide_test_command",
                    "message0": "Queue drawing command with enough words in one row to make the template much wider than the block palette",
                    "extensions": ["scratch_extension"],
                    "previousStatement": null,
                    "nextStatement": null,
                    "colour": "#123456",
                    "colourSecondary": "#0E2A40",
                    "colourTertiary": "#0A1F30"
                }
            ])
            .to_string(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut origin = Pos2::ZERO;
        let mut frame = |editor: &mut Editor,
                         runtime: &mut RecordingRuntime,
                         events: Vec<egui::Event>| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    origin = ui.cursor().min;
                    editor.show(ui, &mut state, runtime, &theme);
                },
            );
            (output, origin)
        };
        let (first, origin) = frame(&mut editor, &mut runtime, vec![]);
        first.drop_without_applying_deltas();

        let categories = Rect::from_min_max(
            origin + vec2(1.0, 0.0),
            origin + vec2(1.0 + CATEGORY_WIDTH, screen.height()),
        );
        let flyout = Rect::from_min_max(
            categories.right_top(),
            categories.right_bottom() + vec2(FLYOUT_WIDTH, 0.0),
        );
        let clip = toolbox::flyout_clip(flyout);
        let template = editor
            .flyout
            .layout
            .scripts
            .first()
            .and_then(|script| script.blocks.first())
            .expect("wide flyout block is laid out");
        let block_rect = editor.flyout_view(flyout).rect(template.bounds);
        assert!(
            block_rect.right() > clip.right() + 20.0,
            "test block must be wide enough to overflow: block={block_rect:?}, clip={clip:?}"
        );
        let hover = pos2(
            (block_rect.left() + 24.0).min(clip.right() - 4.0),
            block_rect.center().y,
        );
        assert!(clip.contains(hover));
        let fview = editor.flyout_view(flyout);
        let hit = editor
            .flyout
            .layout
            .hit_in(fview.world(hover), editor.viewport(clip, fview))
            .expect("the hover point is inside the long template");
        assert_eq!(hit.id, template.id);

        let (hovered, _) = frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(hover)],
        );
        let primary = Color32::from_rgb(0x12, 0x34, 0x56);
        let close = |color: Color32, expected: Color32| {
            let [r, g, b, _] = color.to_srgba_unmultiplied();
            let [er, eg, eb, _] = expected.to_srgba_unmultiplied();
            r.abs_diff(er) <= 1 && g.abs_diff(eg) <= 1 && b.abs_diff(eb) <= 1
        };
        let escape = hovered.shapes.iter().any(|clipped| {
            match (&clipped.shape, clipped.clip_rect.right() > clip.right() + 0.5) {
                (egui::Shape::Mesh(mesh), true) => mesh.vertices.iter().any(|vertex| {
                    vertex.pos.x > clip.right() + 0.5 && close(vertex.color, primary)
                }),
                _ => false,
            }
        });
        hovered.drop_without_applying_deltas();
        assert!(
            !escape,
            "hovering a long palette block must not paint it outside {clip:?}"
        );
    }

    /// Bug #19: at high zoom, a block must start following the cursor after `Blockly.DRAG_RADIUS`
    /// **CSS pixels**, not after its zoom-scaled equivalent in workspace units.
    ///
    /// `Blockly.Gesture.updateDragDelta_` (`core/gesture.js:296-321`) measures
    /// `magnitude(currentXY - mouseDownXY_)` from `e.clientX/clientY`, so the 3 px
    /// (`core/constants.js:33`) threshold is screen-space and identical at every `workspace.scale`.
    #[test]
    fn workspace_block_drag_starts_after_three_screen_pixels_at_every_zoom() {
        for zoom in [0.675_f32, 1.0, 2.0, 3.0] {
            let _locale = rw_i18n::test_util::locale_guard("en");
            let ctx = Context::default();
            let theme = Theme::default();
            theme.install(&ctx);
            let mut editor = Editor::default();
            let mut runtime = RecordingRuntime::default();
            let mut state = AppState {
                editing_target: Some("sprite".into()),
                targets: vec![rw_core::Target {
                    id: "sprite".into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            editor.on_event(&Event::ProjectLoaded);
            editor.on_event(&Event::WorkspaceUpdate {
                target: "sprite".into(),
                xml: r#"<xml>
                    <block id="mv" type="motion_movesteps" x="40" y="40"/>
                </xml>"#
                    .into(),
            });
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
            let mut run = |editor: &mut Editor, runtime: &mut RecordingRuntime, events| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(0.5),
                        events,
                        ..Default::default()
                    },
                    |ui| editor.show(ui, &mut state, runtime, &theme),
                )
                .drop_without_applying_deltas();
            };
            let button = |at, pressed| egui::Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            run(&mut editor, &mut runtime, vec![]);
            editor.zoom_to(editor.workspace_rect.center(), editor.workspace_rect, zoom);
            editor.center_workspace(editor.workspace_rect);
            run(&mut editor, &mut runtime, vec![]);

            let block = editor.layout.block("mv").expect("block laid out").at;
            let start = editor
                .view(editor.workspace_rect)
                .point(block + vec2(24.0, 12.0));
            assert!(
                editor.workspace_rect.contains(start),
                "zoom {zoom}: start {start:?} must lie inside workspace {:?}",
                editor.workspace_rect
            );

            // Press, then move one screen pixel past `DRAG_RADIUS` on the *same* axis. The pointer
            // travels 4 CSS px regardless of zoom, so the drag must already be live.
            run(
                &mut editor,
                &mut runtime,
                vec![egui::Event::PointerMoved(start), button(start, true)],
            );
            run(
                &mut editor,
                &mut runtime,
                vec![egui::Event::PointerMoved(start + vec2(4.0, 0.0))],
            );
            assert!(
                editor.drag.is_some(),
                "zoom {zoom}: 4 CSS px of travel must pass DRAG_RADIUS (3 px) and start the drag"
            );
            editor.cancel_drag();
            run(&mut editor, &mut runtime, vec![button(start + vec2(4.0, 0.0), false)]);

            // A press that never leaves the radius stays a press (and would land as a click).
            run(
                &mut editor,
                &mut runtime,
                vec![egui::Event::PointerMoved(start), button(start, true)],
            );
            run(
                &mut editor,
                &mut runtime,
                vec![egui::Event::PointerMoved(start + vec2(2.0, 0.0))],
            );
            assert!(
                editor.drag.is_none(),
                "zoom {zoom}: 2 CSS px of travel must stay inside DRAG_RADIUS (3 px)"
            );
            run(&mut editor, &mut runtime, vec![button(start + vec2(2.0, 0.0), false)]);
        }
    }

    /// ドラッグ中の形と文字は、どのズームでも同じ画面変換で動く。
    /// CPU描画の頂点は切り出し前の位置に焼かれているため、ここで実際の出力形を確かめる。
    #[test]
    fn dragged_block_shape_and_text_stay_together_when_zoomed() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::default();
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut options = editor.render_options().clone();
        options.show_flyout = false;
        editor.set_render_options(options);
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: r#"<xml>
                <block id="if" type="control_if_else" x="240" y="360"/>
            </xml>"#
                .into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut run = |editor: &mut Editor, runtime: &mut RecordingRuntime, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.5),
                    events,
                    ..Default::default()
                },
                |ui| editor.show(ui, &mut state, runtime, &theme),
            )
        };
        let button = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut editor, &mut runtime, vec![]).drop_without_applying_deltas();
        editor.zoom_to(
            editor.workspace_rect.center(),
            editor.workspace_rect,
            1.4,
        );
        editor.center_workspace(editor.workspace_rect);
        run(&mut editor, &mut runtime, vec![]).drop_without_applying_deltas();

        let block_at = editor.layout.block("if").expect("if block laid out").at;
        let start = editor
            .view(editor.workspace_rect)
            .point(block_at + vec2(24.0, 12.0));
        assert!(editor.workspace_rect.contains(start));
        run(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        )
        .drop_without_applying_deltas();
        let end = start + vec2(260.0, 180.0);
        let moved = run(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(end)],
        );
        assert!(editor.drag.is_some(), "drag did not start");

        let primary = editor
            .drag
            .as_ref()
            .and_then(|drag| drag.layout.block("if"))
            .expect("dragged if block")
            .measure
            .colors[0];
        let close = |color: Color32, expected: Color32| {
            let [r, g, b, _] = color.to_srgba_unmultiplied();
            let [er, eg, eb, _] = expected.to_srgba_unmultiplied();
            r.abs_diff(er) <= 1 && g.abs_diff(eg) <= 1 && b.abs_diff(eb) <= 1
        };
        let mut fill_bounds = Rect::NOTHING;
        let mut fill_clip = None;
        for clipped in &moved.shapes {
            if let egui::Shape::Mesh(mesh) = &clipped.shape {
                for vertex in &mesh.vertices {
                    if close(vertex.color, primary) {
                        fill_bounds.extend_with(vertex.pos);
                        fill_clip = Some(clipped.clip_rect);
                    }
                }
            }
        }
        assert!(fill_bounds.is_positive(), "dragged block fill was not painted");
        let fill_clip = fill_clip.expect("dragged block fill has a clip rect");
        assert!(
            fill_clip.left() >= screen.left() + 1.0
                && fill_clip.top() >= screen.top() + 1.0
                && fill_clip.right() <= screen.right() - 1.0
                && fill_clip.bottom() <= screen.bottom() - 1.0,
            "drag surface must clip inside the injection border: {fill_clip:?}"
        );
        let text_center = moved
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "if" => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("dragged if label was not painted");
        moved.drop_without_applying_deltas();
        assert!(
            fill_bounds.expand(4.0).contains(text_center),
            "shape {fill_bounds:?} and label center {text_center:?} diverged"
        );
    }

    /// Bug #18: Backspace/Delete must play scratch-blocks' `disposeUiEffect`, so the stack visibly
    /// shrinks and slides down for 150 ms instead of vanishing in one frame.
    ///
    /// `Blockly.BlockAnimations.disposeUiEffect` clones the block's `<g>` and steps
    /// `translate(x, y) scale((1 - percent) * workspaceScale)` with `percent = ms / 150`
    /// (`scratch-blocks/core/block_animations.js:35-79`).
    #[test]
    fn backspace_delete_spawns_and_finishes_a_dispose_animation() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::default();
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: r#"<xml>
                <block id="hat" type="event_whenflagclicked" x="40" y="40">
                    <next><block id="move" type="motion_movesteps"/></next>
                </block>
            </xml>"#
                .into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut now = 10.0_f64;
        let mut run = |editor: &mut Editor, runtime: &mut RecordingRuntime, time: f64, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| editor.show(ui, &mut state, runtime, &theme),
            )
            .drop_without_applying_deltas();
        };
        run(&mut editor, &mut runtime, now, vec![]);
        editor.selected_block = Some("hat".into());

        let scale = editor.zoom;
        let bounds = editor.layout.block("hat").expect("hat laid out").bounds;
        let origin = editor.layout.block("hat").expect("hat laid out").at;
        // A Backspace keypress is the reported gesture; the `shortcuts` path consumes it and calls
        // `remove_block`, which is where `disposeUiEffect` runs.
        run(
            &mut editor,
            &mut runtime,
            now,
            vec![egui::Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );

        assert_eq!(
            editor.block_count(),
            1,
            "Backspace deletes the selected block and heals its follower"
        );
        assert!(!editor.workspace.blocks.contains_key("hat"));
        assert!(editor.workspace.blocks.contains_key("move"));
        assert_eq!(editor.disposing.len(), 1, "the delete animation must be spawned");
        let effect = &editor.disposing[0];
        assert_eq!(
            effect.workspace.blocks.len(),
            1,
            "healed follower stays on the workspace and is not cloned into the dispose animation"
        );
        assert_eq!(effect.origin, origin, "clone.translateX_/Y_ is getSvgXY()");
        assert_eq!(effect.bbox, bounds.size(), "clone.bBox_ is the block's bounds");
        assert!((effect.scale - scale).abs() < 1e-6, "workspaceScale is captured");
        // 0% of the animation: no drift yet, full scale, so the first frame is pixel-identical to
        // the frame the stack was deleted from.
        assert!((1.0 - 0.0) * effect.scale > 0.0);

        // The clone lives for exactly 150 ms (`percent = ms / 150`, `:66`), and repaints while it
        // does.
        now += 0.100;
        run(&mut editor, &mut runtime, now, vec![]);
        assert_eq!(editor.disposing.len(), 1, "the clone is still animating at 100 ms");
        now += 0.060;
        run(&mut editor, &mut runtime, now, vec![]);
        assert!(
            editor.disposing.is_empty(),
            "past 150 ms the clone must be retired without leaving state behind"
        );
    }

    #[test]
    fn c_and_e_blocks_use_the_vertical_row_heights() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let mut result = None;
        let workspace = Workspace::parse(
            r#"<xml><block id="c" type="control_forever"/>
            <block id="e" type="control_if_else"/></xml>"#,
        )
        .unwrap();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let palette = Palette::new(&Theme::default(), false, false);
            result = Some(Layout::build(
                ui.ctx(),
                &workspace,
                &Definitions::new(),
                palette,
                None,
                |_, _| Vec::new(),
            ));
        })
        .drop_without_applying_deltas();
        let result = result.unwrap();
        let c = &result.block("c").unwrap().measure.outline;
        assert_eq!(c.mouths.len(), 1);
        assert_eq!(c.size, vec2(160.0, 104.0));
        let e = &result.block("e").unwrap().measure.outline;
        assert_eq!(e.mouths.len(), 2);
        assert_eq!(e.mouths[0].top, 48.0);
        assert_eq!(e.mouths[1].top, 104.0);
        assert_eq!(e.size.y, 160.0);
        // Right-aligned repeat icon sits near the right edge of `control_forever`.
        let repeat_icon = result
            .block("c")
            .unwrap()
            .measure
            .decorations
            .iter()
            .find_map(|d| match d {
                layout::Visual::Image { source, rect, .. } if source == "repeat.svg" => Some(*rect),
                _ => None,
            })
            .expect("forever block has repeat icon");
        assert!((repeat_icon.right() - (c.size.x - geometry::PADDING)).abs() < 0.01);
    }

    #[test]
    fn procedure_definition_cannot_be_deleted_while_calls_exist() {
        let mut editor = Editor::new(None);
        editor.workspace = Workspace::parse(
            r#"<xml>
            <block id="def" type="procedures_definition">
                <statement name="custom_block">
                    <shadow id="proto" type="procedures_prototype">
                        <mutation proccode="jump %s" argumentids='["a"]'/>
                    </shadow>
                </statement>
            </block>
            <block id="call" type="procedures_call">
                <mutation proccode="jump %s" argumentids='["a"]'/>
            </block>
            </xml>"#,
        )
        .unwrap();
        assert!(!editor.can_delete_stack(&editor.workspace, "def", false));
        assert!(editor.can_delete_stack(&editor.workspace, "call", false));
        let mut rt = RecordingRuntime::default();
        editor.remove_block("def", false, &mut rt);
        assert!(editor.workspace.blocks.contains_key("def"));
        editor.remove_block("call", false, &mut rt);
        assert!(!editor.workspace.blocks.contains_key("call"));
        assert!(editor.can_delete_stack(&editor.workspace, "def", false));
        editor.remove_block("def", false, &mut rt);
        assert!(!editor.workspace.blocks.contains_key("def"));
    }

    #[test]
    fn numeric_restrictor_and_tab_field_order_match_blockly() {
        let positive_int = definitions::Arg {
            min: Some(0.0),
            precision: Some(1.0),
            ..Default::default()
        };
        let mut text = "-12.3abc4".to_owned();
        widgets::restrict_number_input(&mut text, &positive_int);
        assert_eq!(text, "1234");

        let decimal = definitions::Arg::default();
        let mut sci = "-12,5e-3x.4".to_owned();
        widgets::restrict_number_input(&mut sci, &decimal);
        assert_eq!(sci, "-12.5e-34");

        let workspace = Workspace::parse(
            r#"<xml><block id="go" type="motion_gotoxy">
                <value name="X"><shadow id="sx" type="math_number"><field name="NUM">10</field></shadow></value>
                <value name="Y"><shadow id="sy" type="math_number"><field name="NUM">20</field></shadow></value>
                <next><block id="say" type="looks_say">
                    <value name="MESSAGE"><shadow id="sm" type="text"><field name="TEXT">hi</field></shadow></value>
                </block></next>
            </block></xml>"#,
        )
        .unwrap();
        let ctx = Context::default();
        Theme::default().install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let palette = Palette::new(&Theme::default(), false, false);
            let layout = Layout::build(
                ui.ctx(),
                &workspace,
                &Definitions::new(),
                palette,
                None,
                |_, _| Vec::new(),
            );
            let fields = widgets::tab_fields(&workspace, &layout, "go");
            let ids: Vec<_> = fields.iter().map(|(id, _)| id.as_str()).collect();
            assert_eq!(ids, vec!["sx", "sy", "sm"]);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn wheel_during_drag_drops_block_instead_of_reverting() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: "<xml/>".into(),
        });
        editor.on_event(&Event::ProjectLoaded);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut origin = Pos2::ZERO;
        let mut frame = |editor: &mut Editor, runtime: &mut RecordingRuntime, events| {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                origin = ui.cursor().min;
                editor.show(ui, &mut state, runtime, &theme);
            })
            .drop_without_applying_deltas();
            origin
        };
        let origin = frame(&mut editor, &mut runtime, vec![]);
        let template = editor.flyout.layout.scripts.first().unwrap();
        let from = origin
            + vec2(CATEGORY_WIDTH + 1.0, 3.0)
            + template.blocks[0].bounds.center().to_vec2() * START_SCALE;
        let to = origin + vec2(460.0, 180.0);
        frame(
            &mut editor,
            &mut runtime,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(to)],
        );
        assert!(editor.drag.is_some());
        // Wheel event while dragging drops the block at `to` rather than discarding it.
        frame(
            &mut editor,
            &mut runtime,
            vec![
                egui::Event::PointerMoved(to),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -40.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ],
        );
        assert!(editor.drag.is_none());
        assert_eq!(editor.block_count(), 1);
    }

    /// Dragging a block takes its attached comments with it: scratch-blocks keeps every icon of the
    /// dragged tree in `dragIconData_` and moves them with the block
    /// (core/block_dragger.js:135-152,203-204,418-424), and `ScratchBubble.moveDuringDrag` follows the
    /// icon (core/scratch_bubble.js:650-667). RustWarp stores those comments in `drag.workspace`, so
    /// `draw_comments` must paint them from there while the drag is live.
    #[test]
    fn dragging_a_block_keeps_its_attached_comment_in_the_drag_workspace() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            // `<comment>` children of a `<block>` are attached comments (model::parse_comment);
            // x/y and w/h are in workspace units.
            xml: r#"<xml>
                <block id="mv" type="motion_movesteps" x="120" y="120">
                    <value name="STEPS"><shadow id="num" type="math_number"><field name="NUM">10</field></shadow></value>
                    <comment id="note_mv" x="400" y="132" w="200" h="120">on motion</comment>
                </block>
                <block id="other" type="looks_nextcostume" x="120" y="240">
                    <comment id="note_other" x="400" y="252" w="200" h="120">on looks</comment>
                </block>
            </xml>"#
                .into(),
        });

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut origin = Pos2::ZERO;
        let mut frame = |editor: &mut Editor, runtime: &mut RecordingRuntime, events| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                origin = ui.cursor().min;
                editor.show(ui, &mut state, runtime, &theme);
            })
            .drop_without_applying_deltas();
            origin
        };
        let _origin = frame(&mut editor, &mut runtime, vec![]);
        // The buffered `WorkspaceUpdate` is applied by the first frame.
        assert_eq!(
            editor.workspace.comments["note_mv"].block.as_deref(),
            Some("mv")
        );
        assert_eq!(
            editor.workspace.comments["note_other"].block.as_deref(),
            Some("other")
        );
        let workspace = editor.workspace_rect;
        let block_at = editor.layout.block("mv").unwrap().at;
        let from = editor.view(workspace).point(block_at + vec2(24.0, 10.0));

        frame(
            &mut editor,
            &mut runtime,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let to = from + vec2(90.0, 40.0);
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerMoved(to)],
        );

        let drag = editor.drag.as_ref().expect("block is being dragged");
        assert_eq!(
            drag.workspace.blocks.keys().cloned().collect::<Vec<_>>(),
            ["mv", "num"],
            "the block and its shadow input are dragged"
        );
        assert_eq!(
            drag.workspace.comments.keys().cloned().collect::<Vec<_>>(),
            ["note_mv"],
            "only the dragged block's own comment rides along"
        );
        // The comment keeps absolute workspace coordinates so it lands back in place on drop, and
        // the drag layout places the root at the origin.
        assert_eq!(drag.workspace.comments["note_mv"].at, pos2(400.0, 132.0));
        // Its anchor resolves inside the drag layout, i.e. the connector line would be drawn.
        let comment = &drag.workspace.comments["note_mv"];
        assert!(Editor::comment_anchor(comment, &drag.layout).is_some());

        // Releasing away from other blocks returns the block and its comment together.
        frame(
            &mut editor,
            &mut runtime,
            vec![egui::Event::PointerButton {
                pos: to,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.drag.is_none());
        let note = &editor.workspace.comments["note_mv"];
        assert_eq!(note.block.as_deref(), Some("mv"));
        assert_eq!(
            editor.workspace.blocks["mv"].at,
            editor.layout.block("mv").unwrap().at
        );
    }

    #[test]
    fn wheel_over_flyout_or_workspace_does_not_scroll_the_page() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let wheel_event = || egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -40.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        };
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState::default();
        editor.on_event(&Event::ProjectLoaded);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        // Leftover page-scroll delta the enclosing document `ScrollArea` would eat.
        let page_delta = vec2(0.0, -120.0);
        // `run` seeds the page delta, draws one frame, and returns(origin, leftovers).
        let mut run = |editor: &mut Editor,
                       runtime: &mut RecordingRuntime,
                       events: Vec<egui::Event>|
         -> (Pos2, egui::Vec2) {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            };
            let mut origin = Pos2::ZERO;
            let mut remaining = egui::Vec2::ZERO;
            ctx.run_ui(input, |ui| {
                origin = ui.cursor().min;
                ui.input_mut(|input| input.smooth_scroll_delta = page_delta);
                editor.show(ui, &mut state, runtime, &theme);
                remaining = ui.input(|input| input.smooth_scroll_delta);
            })
            .drop_without_applying_deltas();
            (origin, remaining)
        };
        let (origin, _) = run(&mut editor, &mut runtime, vec![]);
        let template = editor.flyout.layout.scripts.first().unwrap();
        let flyout_pos = origin
            + vec2(CATEGORY_WIDTH + 1.0, 3.0)
            + template.blocks[0].bounds.center().to_vec2() * START_SCALE;
        // The palette swallows the wheel like `core/flyout_vertical.js:448-450`.
        assert_eq!(
            run(
                &mut editor,
                &mut runtime,
                vec![egui::Event::PointerMoved(flyout_pos), wheel_event()],
            )
            .1,
            egui::Vec2::ZERO,
            "wheel over the flyout must not leave a page-scroll delta"
        );
        // Same for the workspace (`core/workspace_svg.js:1495`).
        assert_eq!(
            run(
                &mut editor,
                &mut runtime,
                vec![
                    egui::Event::PointerMoved(origin + vec2(500.0, 300.0)),
                    wheel_event(),
                ],
            )
            .1,
            egui::Vec2::ZERO,
            "wheel over the workspace must not leave a page-scroll delta"
        );
        // The category rail is a plain scroll container upstream, so the page keeps it.
        assert_eq!(
            run(
                &mut editor,
                &mut runtime,
                vec![
                    egui::Event::PointerMoved(origin + vec2(5.0, 300.0)),
                    wheel_event(),
                ],
            )
            .1,
            page_delta,
            "wheel over the category rail still reaches the page"
        );
    }

    #[test]
    fn batch6_xml_control_chars_and_cyclic_graph_never_panic() {
        let mut escaped = String::new();
        model::escape(&mut escaped, "bad\x00\x07\x0B\x0C\x1F\t\nok");
        assert_eq!(escaped, "bad\t\nok");

        let mut ws = Workspace::parse(
            r#"<xml>
            <block id="a" type="motion_movesteps"/>
            <block id="b" type="motion_movesteps"/>
            </xml>"#,
        )
        .unwrap();
        ws.blocks.get_mut("a").unwrap().next = Some("b".into());
        ws.blocks.get_mut("b").unwrap().next = Some("a".into());
        ws.roots.push("dangling_missing".into());
        let (xml, ids) = ws.block_xml("a", |_| true);
        assert!(xml.contains("motion_movesteps"));
        assert_eq!(ids.len(), 2);

        let ctx = Context::default();
        Theme::default().install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let palette = Palette::new(&Theme::default(), false, false);
            let layout = Layout::build(
                ui.ctx(),
                &ws,
                &Definitions::new(),
                palette,
                None,
                |_, _| Vec::new(),
            );
            let fields = widgets::tab_fields(&ws, &layout, "a");
            assert!(fields.len() <= 4);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn toolbox_template_interpolates_each_name_once() {
        // `scratch-gui/src/lib/make-toolbox-xml.js:780-782` escapes the names and interpolates
        // each of them once, so a name that spells another placeholder stays literal.
        // `@TARGET@` is the editing target's **id** (`toolbox.rs` `Defaults::new`).
        let state = AppState {
            editing_target: Some("@COSTUME@ sprite".into()),
            targets: vec![rw_core::Target {
                id: "@COSTUME@ sprite".into(),
                name: "@TARGET@ Sprite1".into(),
                costumes: vec![rw_core::Costume {
                    name: "@SOUND@ kitty".into(),
                    ..Default::default()
                }],
                sounds: vec![rw_core::Sound {
                    name: "meow".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let xml = toolbox::flyout_defaults_xml(&state);
        assert!(
            xml.contains(">@SOUND@ kitty<"),
            "the costume name must stay literal: {xml}"
        );
        assert!(
            xml.contains("id=\"@COSTUME@ sprite_xposition\""),
            "the target id must stay literal: {xml}"
        );
    }

    #[test]
    fn toolbox_template_leaves_no_placeholder_for_plain_names() {
        let state = AppState {
            editing_target: Some("sprite-1".into()),
            targets: vec![rw_core::Target {
                id: "sprite-1".into(),
                name: "Sprite1".into(),
                costumes: vec![rw_core::Costume {
                    name: "costume1".into(),
                    ..Default::default()
                }],
                sounds: vec![rw_core::Sound {
                    name: "pop".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let xml = toolbox::flyout_defaults_xml(&state);
        assert!(
            !xml.contains('@'),
            "every placeholder in the template must be substituted: {xml}"
        );
        roxmltree::Document::parse(&xml).expect("the sprite flyout is XML");
    }

    #[test]
    fn batch6_proccode_escaping_and_recursive_define_delete() {
        let escaped = model::escape_proccode_label("save 50%s and %b");
        assert_eq!(escaped, r"save 50\%s and \%b");
        let parsed = model::parse_proccode(&format!("{escaped} %s %b"));
        assert_eq!(
            parsed,
            vec![
                model::ProcPart::Label("save 50%s and %b".into()),
                model::ProcPart::Arg('s'),
                model::ProcPart::Arg('b'),
            ]
        );

        let mut editor = Editor::new(None);
        editor.workspace = Workspace::parse(
            r#"<xml>
            <block id="def" type="procedures_definition">
                <statement name="custom_block">
                    <shadow id="proto" type="procedures_prototype">
                        <mutation proccode="rec" argumentids="[]"/>
                    </shadow>
                </statement>
                <next>
                    <block id="self_call" type="procedures_call">
                        <mutation proccode="rec" argumentids="[]"/>
                    </block>
                </next>
            </block>
            </xml>"#,
        )
        .unwrap();
        let mut rt = RecordingRuntime::default();
        // Recursive definition must delete cleanly even if caller passed heal=true.
        editor.remove_block("def", true, &mut rt);
        assert!(editor.workspace.blocks.is_empty());
    }

    #[test]
    fn loaded_prototype_arguments_are_restored_and_laid_out() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let mut workspace = Workspace::parse(
            r#"<xml>
            <block id="def" type="procedures_definition">
                <statement name="custom_block">
                    <shadow id="proto" type="procedures_prototype">
                        <mutation proccode="日本語のブロック %s %b %n" argumentids='["a","b","c"]' argumentnames='["ねこ","いぬ","数"]'/>
                        <value name="c"><shadow id="existing" type="argument_reporter_string_number"><field name="VALUE">old</field></shadow></value>
                    </shadow>
                </statement>
            </block>
            </xml>"#,
        )
        .unwrap();
        workspace.restore_prototype_arguments();
        let restored = workspace.clone();
        workspace.restore_prototype_arguments();
        assert_eq!(workspace, restored);
        assert_eq!(workspace.blocks.len(), 5);

        let inputs = &workspace.blocks["proto"].inputs;
        let mut reporters = Vec::new();
        for (slot, opcode, name) in [
            ("a", "argument_reporter_string_number", "ねこ"),
            ("b", "argument_reporter_boolean", "いぬ"),
            ("c", "argument_reporter_string_number", "数"),
        ] {
            assert!(inputs[slot].active.is_none());
            let id = inputs[slot].shadow.as_ref().unwrap();
            let block = &workspace.blocks[id];
            assert!(block.shadow);
            assert_eq!(block.opcode, opcode);
            assert_eq!(block.fields["VALUE"].text, name);
            reporters.push(id);
        }
        assert_eq!(reporters[2], "existing");

        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let layout = Layout::build(
                ui.ctx(),
                &workspace,
                &Definitions::new(),
                Palette::new(&theme, false, false),
                None,
                |_, _| Vec::new(),
            );
            for id in &reporters {
                assert!(layout.block(id).is_some(), "missing reporter {id}");
            }
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn batch6_procedures_definition_inline_height_and_number_normalization() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ws = Workspace::parse(
            r#"<xml>
            <block id="def" type="procedures_definition">
                <statement name="custom_block">
                    <shadow id="proto" type="procedures_prototype">
                        <mutation proccode="greet %s" argumentids='["a"]' argumentnames='["name"]'/>
                        <value name="a"><shadow id="arg" type="argument_reporter_string_number"><field name="VALUE">name</field></shadow></value>
                    </shadow>
                </statement>
            </block>
            </xml>"#,
        )
        .unwrap();
        let ctx = Context::default();
        Theme::default().install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let palette = Palette::new(&Theme::default(), false, false);
            let layout = Layout::build(
                ui.ctx(),
                &ws,
                &Definitions::new(),
                palette,
                None,
                |_, _| Vec::new(),
            );
            let h_px = layout.block("def").unwrap().bounds.height() * START_SCALE;
            assert!(
                (45.0..=76.0).contains(&h_px),
                "solo procedures_definition height {h_px} must be 1-row inline (45..=76px)"
            );
        })
        .drop_without_applying_deltas();

        let num_arg = definitions::Arg::default();
        assert_eq!(widgets::normalize_number("", &num_arg).as_deref(), Some(""));
        assert_eq!(
            widgets::normalize_number("1e5", &num_arg).as_deref(),
            Some("1e5")
        );
        assert_eq!(
            widgets::normalize_number("-0", &num_arg).as_deref(),
            Some("-0")
        );
        let angle_arg = definitions::Arg {
            kind: "field_angle".into(),
            ..Default::default()
        };
        assert_eq!(
            widgets::normalize_number("180", &angle_arg).as_deref(),
            Some("180")
        );
        assert_eq!(
            widgets::normalize_number("-180", &angle_arg).as_deref(),
            Some("180")
        );

        let mut vars = vec![
            (false, "z"),
            (false, "item 10"),
            (false, "item 2"),
            (true, "cloud b"),
            (true, "cloud a"),
        ];
        vars.sort_by(|a, b| toolbox::compare_var_names(a.0, a.1, b.0, b.1));
        assert_eq!(
            vars,
            vec![
                (true, "cloud a"),
                (true, "cloud b"),
                (false, "item 2"),
                (false, "item 10"),
                (false, "z"),
            ]
        );
        assert_eq!(ws.delete_count("def", false), 1);
    }

    #[test]
    fn blocks_editor_full_i18n_and_live_locale_switching() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            procedure_returns_enabled: true,
            targets: vec![
                rw_core::Target {
                    id: "stage".into(),
                    name: "Stage".into(),
                    is_stage: true,
                    costumes: vec![rw_core::Costume {
                        name: "backdrop1".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                rw_core::Target {
                    id: "sprite".into(),
                    name: "Sprite1".into(),
                    costumes: vec![rw_core::Costume {
                        name: "costume1".into(),
                        ..Default::default()
                    }],
                    sounds: vec![rw_core::Sound {
                        name: "Meow".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let sample_xml = r#"<xml>
            <variables>
                <variable type="list" id="list1">! List</variable>
            </variables>
            <block id="move" type="motion_movesteps">
                <value name="STEPS"><shadow type="math_number"><field name="NUM">10</field></shadow></value>
            </block>
            <block id="def" type="procedures_definition">
                <statement name="custom_block">
                    <shadow id="proto" type="procedures_prototype">
                        <mutation proccode="my proc" argumentids="[]"/>
                    </shadow>
                </statement>
                <next>
                    <block id="ret" type="procedures_return">
                        <value name="VALUE"><shadow type="text"><field name="TEXT">42</field></shadow></value>
                    </block>
                </next>
            </block>
            <block id="item" type="data_itemoflist">
                <value name="INDEX"><shadow type="math_integer"><field name="NUM">1</field></shadow></value>
                <field name="LIST" id="list1" variabletype="list">! List</field>
            </block>
            <block id="goto" type="motion_goto">
                <value name="TO"><shadow id="goto_menu" type="motion_goto_menu"><field name="TO">_random_</field></shadow></value>
            </block>
            <block id="stop" type="control_stop"><field name="STOP_OPTION">this script</field></block>
            <block id="key" type="event_whenkeypressed"><field name="KEY_OPTION">up arrow</field></block>
            <block id="fx" type="looks_changeeffectby">
                <field name="EFFECT">COLOR</field>
                <value name="CHANGE"><shadow type="math_number"><field name="NUM">25</field></shadow></value>
            </block>
        </xml>"#;

        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: sample_xml.into(),
        });

        let rect = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut run_frame = |editor: &mut Editor, state: &mut AppState| {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                editor.show(ui, state, &mut runtime, &theme);
            })
            .drop_without_applying_deltas();
        };

        let block_texts = |editor: &Editor, id: &str| -> Vec<String> {
            editor
                .layout
                .block(id)
                .expect("block in layout")
                .measure
                .decorations
                .iter()
                .filter_map(|v| match v {
                    layout::Visual::Text { text, .. } => Some(text.replace('\u{a0}', " ")),
                    _ => None,
                })
                .collect()
        };
        let category_name = |editor: &Editor, id: &str| -> String {
            editor
                .flyout
                .categories
                .iter()
                .find(|c| c.id == id)
                .expect("category exists")
                .name
                .clone()
        };
        let flyout_buttons = |editor: &Editor| -> Vec<String> {
            editor
                .flyout
                .labels
                .iter()
                .filter(|l| l.action.is_some())
                .map(|l| l.text.clone())
                .collect()
        };
        let flyout_text_values = |editor: &Editor| -> Vec<String> {
            editor
                .flyout
                .workspace
                .blocks
                .values()
                .filter(|b| b.opcode == "text")
                .filter_map(|b| b.fields.get("TEXT").map(|f| f.text.clone()))
                .collect()
        };

        // 1. English baseline
        run_frame(&mut editor, &mut state);
        assert_eq!(block_texts(&editor, "move"), vec!["move", "steps"]);
        assert_eq!(block_texts(&editor, "def"), vec!["define"]);
        assert_eq!(block_texts(&editor, "ret"), vec!["return"]);
        assert_eq!(block_texts(&editor, "item"), vec!["item", "of", "! List"]);
        assert_eq!(block_texts(&editor, "goto_menu"), vec!["random position"]);
        assert_eq!(block_texts(&editor, "stop"), vec!["stop", "this script"]);
        assert_eq!(block_texts(&editor, "key"), vec!["when", "up arrow", "key pressed"]);
        assert_eq!(block_texts(&editor, "fx"), vec!["change", "color", "effect by"]);
        assert_eq!(category_name(&editor, "motion"), "Motion");
        assert_eq!(category_name(&editor, "looks"), "Looks");
        assert_eq!(category_name(&editor, "variables"), "Variables");
        assert_eq!(category_name(&editor, "myBlocks"), "My Blocks");
        let en_buttons = flyout_buttons(&editor);
        assert!(en_buttons.contains(&"Make a Variable".to_owned()));
        assert!(en_buttons.contains(&"Make a List".to_owned()));
        assert!(en_buttons.contains(&"Make a Block".to_owned()));
        assert!(en_buttons.contains(&"How to use return".to_owned()));
        let en_texts = flyout_text_values(&editor);
        assert!(en_texts.contains(&"Hello!".to_owned()));
        assert!(en_texts.contains(&"Hmm...".to_owned()));
        assert!(en_texts.contains(&"What's your name?".to_owned()));
        assert!(en_texts.contains(&"apple ".to_owned()));
        assert!(en_texts.contains(&"banana".to_owned()));
        assert!(en_texts.contains(&"thing".to_owned()));

        // 2. Live switch to Japanese (`ja`)
        assert!(rw_i18n::set_locale_code("ja"));
        run_frame(&mut editor, &mut state);
        // Core blocks
        assert_eq!(block_texts(&editor, "move"), vec!["歩動かす"]);
        assert_eq!(block_texts(&editor, "def"), vec!["定義"]);
        assert_eq!(block_texts(&editor, "ret"), vec!["を返す"]);
        assert_eq!(block_texts(&editor, "item"), vec!["! List", "の", "番目"]);
        // Dropdown labels on blocks
        assert_eq!(block_texts(&editor, "goto_menu"), vec!["どこかの場所"]);
        assert_eq!(block_texts(&editor, "stop"), vec!["このスクリプトを止める"]);
        assert_eq!(block_texts(&editor, "key"), vec!["上向き矢印", "キーが押されたとき"]);
        assert_eq!(block_texts(&editor, "fx"), vec!["色", "の効果を", "ずつ変える"]);
        // Categories
        assert_eq!(category_name(&editor, "motion"), "動き");
        assert_eq!(category_name(&editor, "looks"), "見た目");
        assert_eq!(category_name(&editor, "sound"), "音");
        assert_eq!(category_name(&editor, "events"), "イベント");
        assert_eq!(category_name(&editor, "control"), "制御");
        assert_eq!(category_name(&editor, "sensing"), "調べる");
        assert_eq!(category_name(&editor, "operators"), "演算");
        assert_eq!(category_name(&editor, "variables"), "変数");
        assert_eq!(category_name(&editor, "myBlocks"), "ブロック定義");
        // Flyout buttons
        let ja_buttons = flyout_buttons(&editor);
        assert!(ja_buttons.contains(&"変数を作る".to_owned()));
        assert!(ja_buttons.contains(&"リストを作る".to_owned()));
        assert!(ja_buttons.contains(&"ブロックを作る".to_owned()));
        assert!(ja_buttons.contains(&"～を返すの使い方".to_owned()));
        // Toolbox default text shadows & default list item
        let ja_texts = flyout_text_values(&editor);
        assert!(ja_texts.contains(&"こんにちは!".to_owned()));
        assert!(ja_texts.contains(&"うーん...".to_owned()));
        assert!(ja_texts.contains(&"あなたの名前は何ですか?".to_owned()));
        assert!(ja_texts.contains(&"りんご ".to_owned()));
        assert!(ja_texts.contains(&"バナナ".to_owned()));
        assert!(ja_texts.contains(&"り".to_owned()));
        assert!(ja_texts.contains(&"なにか".to_owned()));
        assert!(!ja_texts.iter().any(|t| t.contains("%{BKY_")));

        // Dropdown options API checks in Japanese
        let defs = Definitions::new();
        assert_eq!(
            rw_i18n::addon_msg_or("_general/blocks/green-flag", "flag"),
            "緑の旗"
        );
        let goto_def = definitions::definition(&defs, "motion_goto_menu").unwrap();
        let goto_choices = goto_def.rows[0].1[0].choices();
        assert!(goto_choices.contains(&("どこかの場所".into(), "_random_".into())));
        assert!(goto_choices.contains(&("マウスのポインター".into(), "_mouse_".into())));

        let stop_def = definitions::definition(&defs, "control_stop").unwrap();
        let stop_choices = stop_def.rows[0].1[0].choices();
        assert!(stop_choices.contains(&("すべてを止める".into(), "all".into())));
        assert!(stop_choices.contains(&("このスクリプトを止める".into(), "this script".into())));

        let key_def = definitions::definition(&defs, "event_whenkeypressed").unwrap();
        let key_choices = key_def.rows[0].1[0].choices();
        assert!(key_choices.contains(&("スペース".into(), "space".into())));
        assert!(key_choices.contains(&("上向き矢印".into(), "up arrow".into())));

        let broadcast_def = definitions::definition(&defs, "event_broadcast_menu").unwrap();
        assert_eq!(broadcast_def.rows[0].1[0].default_value(), "メッセージ1");

        // Dynamic menus (backdropsMenu, properties, soundsMenu)
        let backdrop_block = model::Block {
            opcode: "looks_backdrops".into(),
            ..Default::default()
        };
        let backdrop_arg = &definitions::definition(&defs, "looks_backdrops").unwrap().rows[0].1[0];
        let backdrop_opts = toolbox::menu_options(&editor.workspace, &state, &backdrop_block, backdrop_arg);
        assert!(backdrop_opts.contains(&("次の背景".into(), "next backdrop".into())));

        let sensing_of_block = model::Block {
            opcode: "sensing_of".into(),
            ..Default::default()
        };
        let sensing_of_arg = &definitions::definition(&defs, "sensing_of").unwrap().rows[0].1[0];
        let sensing_of_opts = toolbox::menu_options(&editor.workspace, &state, &sensing_of_block, sensing_of_arg);
        assert!(sensing_of_opts.contains(&("背景 #".into(), "backdrop #".into())));
        assert!(sensing_of_opts.contains(&("背景の名前".into(), "backdrop name".into())));

        // Aliased widget block_msg_or keys
        assert_eq!(definitions::block_msg_or("PROCEDURES_EDIT", "Edit"), "編集");
        assert_eq!(
            definitions::block_msg_or("COMMENT_TEXT", "Type comment here..."),
            "コメントを書く..."
        );

        // Stage selected motion label in Japanese
        state.editing_target = Some("stage".into());
        run_frame(&mut editor, &mut state);
        assert!(
            editor
                .flyout
                .labels
                .iter()
                .any(|l| l.text == "ステージに動きブロックはありません"),
            "stage motion label should be localized in ja"
        );
        state.editing_target = Some("sprite".into());

        // 3. Live switch to Arabic RTL (`ar`)
        assert!(rw_i18n::set_locale_code("ar"));
        run_frame(&mut editor, &mut state);
        assert_eq!(category_name(&editor, "motion"), "الحركة");
        assert_eq!(category_name(&editor, "variables"), "المتغيرات");
        assert_eq!(category_name(&editor, "myBlocks"), "لبناتي");
        assert!(flyout_buttons(&editor).contains(&"إنشاء متغير".to_owned()));
        assert!(block_texts(&editor, "move").iter().any(|t| t.contains("تحرك")));
        assert!(block_texts(&editor, "def").iter().any(|t| t.contains("عر")));

        // 4. Live switch back to English (`en`)
        assert!(rw_i18n::set_locale_code("en"));
        run_frame(&mut editor, &mut state);
        assert_eq!(block_texts(&editor, "move"), vec!["move", "steps"]);
        assert_eq!(block_texts(&editor, "def"), vec!["define"]);
        assert_eq!(category_name(&editor, "motion"), "Motion");
        assert_eq!(category_name(&editor, "myBlocks"), "My Blocks");
        assert!(flyout_buttons(&editor).contains(&"Make a Variable".to_owned()));
        assert!(flyout_text_values(&editor).contains(&"Hello!".to_owned()));
    }

    #[test]
    fn blocks_editor_rebuilds_when_locale_pack_arrives_without_locale_change() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![
                rw_core::Target {
                    id: "stage".into(),
                    name: "Stage".into(),
                    is_stage: true,
                    ..Default::default()
                },
                rw_core::Target {
                    id: "sprite".into(),
                    name: "Sprite1".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: r#"<xml>
                <block id="move" type="motion_movesteps">
                    <value name="STEPS"><shadow type="math_number"><field name="NUM">10</field></shadow></value>
                </block>
            </xml>"#
                .into(),
        });

        let rect = Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0));
        let mut run_frame = |editor: &mut Editor, state: &mut AppState| {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                editor.show(ui, state, &mut runtime, &theme);
            })
            .drop_without_applying_deltas();
        };
        let block_texts = |editor: &Editor, id: &str| -> Vec<String> {
            editor
                .layout
                .block(id)
                .expect("block in layout")
                .measure
                .decorations
                .iter()
                .filter_map(|v| match v {
                    layout::Visual::Text { text, .. } => Some(text.replace('\u{a0}', " ")),
                    _ => None,
                })
                .collect()
        };

        assert!(rw_i18n::set_locale_code("ja"));
        run_frame(&mut editor, &mut state);
        assert_eq!(block_texts(&editor, "move"), vec!["歩動かす"]);

        // On wasm the non-English tables are fetched after `set_locale` runs, so the
        // first layout pass can only show English fallbacks. Simulate that late
        // arrival: the locale code stays `ja` and only the table revision moves.
        editor.layout = Layout::default();
        editor.layout_dirty = false;
        editor.flyout = Flyout::default();
        editor.flyout_dirty = false;
        let before = rw_i18n::revision();
        assert!(rw_i18n::init_locale_code("ja"));
        assert_eq!(rw_i18n::locale_code(), "ja");
        assert!(rw_i18n::revision() > before);

        run_frame(&mut editor, &mut state);
        assert!(
            editor.layout.block("move").is_some(),
            "layout must rebuild when the translation revision changes"
        );
        assert_eq!(block_texts(&editor, "move"), vec!["歩動かす"]);
        assert_eq!(
            editor
                .flyout
                .categories
                .iter()
                .find(|c| c.id == "motion")
                .map(|c| c.name.as_str()),
            Some("動き"),
            "toolbox categories must rebuild when the translation revision changes"
        );
        assert_eq!(
            editor.palette_signature.map(|sig| sig.5),
            Some(rw_i18n::revision())
        );
    }

    #[test]
    fn zoom_range_speed_and_custom_zoom_overrides_match_scratch_blocks() {
        let opts = RenderOptions::default();
        assert_eq!(opts.min_zoom, DEFAULT_MIN_ZOOM);
        assert_eq!(opts.max_zoom, DEFAULT_MAX_ZOOM);
        assert_eq!(opts.start_zoom, DEFAULT_START_ZOOM);
        assert_eq!(opts.zoom_step, DEFAULT_ZOOM_STEP);
        assert!((opts.min_zoom - 0.3).abs() < 1e-6);
        assert!((opts.max_zoom - 3.0).abs() < 1e-6);
        assert!((opts.start_zoom - 0.675).abs() < 1e-6);
        assert!((opts.zoom_step - 1.2).abs() < 1e-6);

        let mut editor = Editor::new(None);
        let ws = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0));
        assert!((editor.zoom - 0.675).abs() < 1e-6);

        // Zoom in / out / clamp to [0.3, 3.0]
        editor.zoom_to(ws.center(), ws, editor.zoom * editor.options.zoom_step);
        assert!((editor.zoom - 0.675 * 1.2).abs() < 1e-5);
        editor.zoom_to(ws.center(), ws, 10.0);
        assert!((editor.zoom - 3.0).abs() < 1e-6);
        editor.zoom_to(ws.center(), ws, 0.05);
        assert!((editor.zoom - 0.3).abs() < 1e-6);

        // `custom-zoom` addon overrides min_zoom down to >= 0.01 and custom zoom_step
        let custom = RenderOptions {
            min_zoom: 0.05,
            max_zoom: 5.0,
            start_zoom: 0.85,
            zoom_step: 1.0 + (DEFAULT_ZOOM_STEP - 1.0) * 1.5,
            ..RenderOptions::default()
        };
        editor.set_render_options(custom);
        editor.zoom_to(ws.center(), ws, 0.05);
        assert!((editor.zoom - 0.05).abs() < 1e-6);
        editor.zoom_to(ws.center(), ws, 5.0);
        assert!((editor.zoom - 5.0).abs() < 1e-6);
        assert!((editor.options.zoom_step - 1.3).abs() < 1e-6);
    }

    /// `custom-zoom` rewrites `zoomOptions.startScale` on the live workspace, but Blockly read the
    /// starting scale out of `Blocks.defaultOptions` at inject time, long before the addon ran
    /// (scratch-gui/src/containers/blocks.jsx:781-786, scratch-blocks/core/inject.js:278,
    /// core/zoom_controls.js:295). A fresh workspace and a per-target default therefore start at
    /// `BLOCKS_DEFAULT_SCALE`, while the zoom reset button follows the addon.
    #[test]
    fn custom_zoom_start_zoom_does_not_move_the_initial_or_per_target_scale() {
        let mut editor = Editor::new(None);
        // `custom-zoom` defaults: minZoom 30, maxZoom 300, startZoom 68
        // (scratch-gui/src/addons/addons/custom-zoom/_manifest_entry.js:19-31).
        // `refresh_addon_options` writes those onto `self.options` only; `base_options` keeps the
        // app default (`Blocks.defaultOptions`, i.e. BLOCKS_DEFAULT_SCALE).
        editor.options.min_zoom = 0.3;
        editor.options.max_zoom = 3.0;
        editor.options.start_zoom = 0.68;
        assert!((editor.default_zoom() - 0.675).abs() < 1e-6);
        assert!((editor.zoom - 0.675).abs() < 1e-6);

        // The reset button (`core/zoom_controls.js:295`) does use the addon's startScale.
        let ws = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0));
        editor.zoom_to(ws.center(), ws, editor.options.start_zoom);
        assert!((editor.zoom - 0.68).abs() < 1e-6);

        // A newly injected target starts from the base default again.
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::ProjectLoaded);
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let mut rt = rw_bridge::NullRuntime::default();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0))),
                ..Default::default()
            },
            |ui| editor.show(ui, &mut state, &mut rt, &Theme::default()),
        )
        .drop_without_applying_deltas();
        assert!((editor.zoom - 0.675).abs() < 1e-6);
    }

    #[test]
    fn field_shapes_padding_dropdowns_high_contrast_and_dark_quaternary_match_upstream() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let defs = Definitions::new();
        let state = AppState::default();
        let xml = r#"<xml>
            <variables><variable type="list" id="l1">my list</variable></variables>
            <block id="mv" type="motion_movesteps">
                <value name="STEPS"><shadow id="num" type="math_number"><field name="NUM">1</field></shadow></value>
            </block>
            <block id="say" type="looks_say">
                <value name="MESSAGE"><shadow id="txt" type="text"><field name="TEXT">a</field></shadow></value>
            </block>
            <block id="key" type="event_whenkeypressed">
                <field name="KEY_OPTION">space</field>
            </block>
            <block id="del" type="data_deleteoflist">
                <value name="INDEX"><shadow id="idx" type="math_integer"><field name="NUM">1</field></shadow></value>
                <field name="LIST" id="l1" variabletype="list">my list</field>
            </block>
            <block id="idxall" type="data_listindexall" shadow="true">
                <field name="INDEX">1</field>
            </block>
        </xml>"#;
        let ws = Workspace::parse(xml).expect("parse sample xml");

        ctx.run_ui(Default::default(), |ui| {
            let ctx = ui.ctx();
            // 1. Default Three (light) theme
            let p_three = Palette::new(&theme, false, false);
            let layout_three = Layout::build(ctx, &ws, &defs, p_three, None, |b, a| {
                toolbox::menu_options(&ws, &state, b, a)
            });
            let num = layout_three.block("num").unwrap();
            assert_eq!(num.measure.outline.size.x, geometry::SHADOW_WIDTH);
            assert_eq!(num.measure.outline.size.y, geometry::SHADOW_HEIGHT);
            assert_eq!(num.measure.outline.shape, definitions::Shape::Round);
            assert_eq!(num.measure.fields[0].rect.width(), geometry::SHADOW_WIDTH);

            let txt = layout_three.block("txt").unwrap();
            assert_eq!(txt.measure.outline.size.y, geometry::SHADOW_HEIGHT);

            // field_numberdropdown includes 20wu arrow span and uses dark text_color for arrow_color
            let idxall = layout_three.block("idxall").unwrap();
            assert!(
                idxall.measure.outline.size.x > num.measure.outline.size.x,
                "field_numberdropdown ({}) must be wider than plain number pill ({}) to fit dropdown chevron",
                idxall.measure.outline.size.x,
                num.measure.outline.size.x,
            );
            assert_eq!(idxall.measure.arrow_color, p_three.get("textFieldText"));
            assert_ne!(idxall.measure.arrow_color, Color32::WHITE);

            // Boxed dropdown (event_whenkeypressed) has 32wu box and matching FieldHit rect
            let key = layout_three.block("key").unwrap();
            let dd_box = key
                .measure
                .decorations
                .iter()
                .find_map(|d| match d {
                    layout::Visual::DropdownBox { rect, .. } => Some(*rect),
                    _ => None,
                })
                .expect("event_whenkeypressed has DropdownBox");
            assert_eq!(dd_box.height(), geometry::FIELD_HEIGHT);
            assert_eq!(key.measure.fields[0].rect, dd_box);
            assert_eq!(key.measure.arrow_color, Color32::WHITE);

            // 2. High Contrast theme: black dropdown chevron (#000) & explicit light quaternary
            let p_hc = Palette::new(&theme, false, true);
            let layout_hc = Layout::build(ctx, &ws, &defs, p_hc, None, |b, a| {
                toolbox::menu_options(&ws, &state, b, a)
            });
            let mv_hc = layout_hc.block("mv").unwrap();
            let key_hc = layout_hc.block("key").unwrap();
            assert_eq!(key_hc.measure.arrow_color, Color32::BLACK);
            assert_eq!(mv_hc.measure.quaternary, Color32::from_rgb(0xCC, 0xE1, 0xFF));
            assert_eq!(key_hc.measure.quaternary, Color32::from_rgb(0xFF, 0xF2, 0xCC));

            // 3. Dark blocks theme: quaternary == tertiary (`colors[2]`, e.g. Motion #4C97FF)
            let dark_theme = Theme {
                mode: rw_theme::Mode::Dark,
                blocks: BlockTheme::Dark,
                ..Theme::default()
            };
            let p_dark = Palette::new(&dark_theme, true, false);
            let layout_dark = Layout::build(ctx, &ws, &defs, p_dark, None, |b, a| {
                toolbox::menu_options(&ws, &state, b, a)
            });
            let mv_dark = layout_dark.block("mv").unwrap();
            assert_eq!(mv_dark.measure.quaternary, mv_dark.measure.colors[2]);
            assert_eq!(
                layout_dark.block("idxall").unwrap().measure.arrow_color,
                p_dark.get("textFieldText")
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn hover_and_drag_cursors_match_scratch_blocks() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: r#"<xml>
                <block id="mv" type="motion_movesteps" x="40" y="40">
                    <value name="STEPS"><shadow id="num" type="math_number"><field name="NUM">10</field></shadow></value>
                </block>
            </xml>"#
                .into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 640.0));
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                editor.show(ui, &mut state, &mut rt, &theme);
            },
        )
        .drop_without_applying_deltas();

        let rect = screen.translate(Vec2::splat(1.0));
        let categories = Rect::from_min_max(rect.min, pos2(rect.left() + CATEGORY_WIDTH, screen.bottom()));
        let flyout = Rect::from_min_max(
            categories.right_top(),
            pos2(categories.right() + FLYOUT_WIDTH, rect.bottom()),
        );
        let workspace = editor.workspace_rect;

        // Category rail row -> PointingHand
        let (cat_rects, ext_btn) = editor.category_rects(categories);
        assert_eq!(
            editor.desired_cursor(cat_rects[0].center(), true, false, workspace, flyout, categories),
            Some(egui::CursorIcon::PointingHand)
        );
        assert_eq!(
            editor.desired_cursor(ext_btn.center(), true, false, workspace, flyout, categories),
            Some(egui::CursorIcon::PointingHand)
        );

        // Flyout block -> Grab
        let first_flyout = editor.flyout.layout.scripts[0].blocks[0].bounds;
        let flyout_pt = editor.flyout_view(flyout).rect(first_flyout).center();
        assert_eq!(
            editor.desired_cursor(flyout_pt, true, true, workspace, flyout, categories),
            Some(egui::CursorIcon::Grab)
        );

        // Workspace block body -> Grab; editable number input -> Text
        let mv_bounds = editor.layout.block("mv").unwrap().bounds;
        let mv_pt = editor.view(workspace).point(mv_bounds.left_center() + vec2(12.0, 0.0));
        assert_eq!(
            editor.desired_cursor(mv_pt, true, false, workspace, flyout, categories),
            Some(egui::CursorIcon::Grab)
        );
        let num_bounds = editor.layout.block("num").unwrap().bounds;
        let num_pt = editor.view(workspace).rect(num_bounds).center();
        assert_eq!(
            editor.desired_cursor(num_pt, true, false, workspace, flyout, categories),
            Some(egui::CursorIcon::Text)
        );

        // Active press/drag -> Grabbing
        editor.press = Some(Press::Block {
            id: "mv".into(),
            from_flyout: false,
            at: mv_pt,
        });
        assert_eq!(
            editor.desired_cursor(mv_pt, true, false, workspace, flyout, categories),
            Some(egui::CursorIcon::Grabbing)
        );
    }

    #[test]
    fn wp7_pending_select_category_and_ja_category_row_height() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::new(None);
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 520.0));
        let mut run = |editor: &mut Editor, state: &mut AppState| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, state, &mut rt, &theme);
                },
            )
            .drop_without_applying_deltas();
        };

        // Initial English render: single-line category rows (34px CSS chrome + 1-line label height,
        // scratch-blocks/core/css.js:1331,1345-1349 + blocks.css:93).
        run(&mut editor, &mut state);
        let en_row0 = editor.category_row_height_at(0);
        assert!(
            (43.0..=48.0).contains(&en_row0),
            "expected single-line English category row height in 43..=48px, got {en_row0}"
        );

        // Request "pen" before extension XML arrives -> pending must NOT be dropped yet
        state.pending_select_category = Some("pen".into());
        run(&mut editor, &mut state);
        assert_eq!(state.pending_select_category.as_deref(), Some("pen"));

        // Now deliver Pen extension XML -> auto-scrolls to Pen and clears pending_select_category
        let pen_xml = r##"<category name="Pen" id="pen" colour="#0FBD8C" secondaryColour="#0DA57A"><block type="pen_clear"></block></category>"##;
        editor.on_event(&Event::ToolboxUpdate {
            target: Some("sprite".into()),
            xml: pen_xml.into(),
            blocks_json: String::new(),
        });
        run(&mut editor, &mut state);
        assert!(state.pending_select_category.is_none());
        assert!(editor.flyout_scroll > 0.0);

        // Request "*" for a newly added custom extension with a 2-line wrapped label ->
        // auto-scrolls once custom_ext appears AND expands ONLY custom_ext's row height
        // while keeping preceding single-line rows (e.g. Motion) unchanged.
        state.pending_select_category = Some("*".into());
        let custom_xml = format!(
            "{pen_xml}{}",
            r##"<category name="Text to Speech" id="custom_ext" colour="#8B5CF6" secondaryColour="#7C3AED"><label text="Hello"></label></category>"##
        );
        editor.on_event(&Event::ToolboxUpdate {
            target: Some("sprite".into()),
            xml: custom_xml,
            blocks_json: String::new(),
        });
        run(&mut editor, &mut state);
        assert!(state.pending_select_category.is_none());
        assert!(editor.last_added_category.is_none());
        let custom_idx = editor
            .flyout
            .categories
            .iter()
            .position(|c| c.id == "custom_ext")
            .unwrap();
        let custom_cat = &editor.flyout.categories[custom_idx];
        assert!(
            editor.flyout_scroll
                >= (custom_cat.y * START_SCALE)
                    .min(editor.flyout_limit(Rect::from_min_size(
                        Pos2::ZERO,
                        vec2(FLYOUT_WIDTH, screen.height()),
                    )))
                    - 1.0
        );
        let custom_row_h = editor.category_row_height_at(custom_idx);
        assert!(
            custom_row_h >= en_row0 + 8.0,
            "wrapped 2-line category label should expand its own row >= {}, got {}",
            en_row0 + 8.0,
            custom_row_h
        );
        let (cat_rects, _) =
            editor.category_rects(Rect::from_min_size(Pos2::ZERO, vec2(CATEGORY_WIDTH, screen.height())));
        assert_eq!(
            cat_rects[0].height(),
            en_row0,
            "preceding single-line Motion row must not expand when custom_ext wraps"
        );
        assert_eq!(cat_rects[custom_idx].height(), custom_row_h);
    }

    fn install_test_addons(ctx: &Context, json: &str) {
        let store = rw_addons::SettingsStore::from_local_storage(
            json,
            rw_addons::Capabilities::default(),
        );
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique("rw-active-addons"), Arc::new(store));
        });
    }

    #[test]
    fn hide_flyout_keeps_workspace_block_screen_x_invariant_across_open_close_and_load() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"cathover","speed":"none","lockLoad":false}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        let mut run = |editor: &mut Editor, state: &mut AppState, pointer: Pos2| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(pointer)],
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, state, &mut rt, &theme);
                },
            )
            .drop_without_applying_deltas();
        };

        // Initial frame + ProjectLoaded + target block injection at world x=280, y=80
        run(&mut editor, &mut state, pos2(650.0, 350.0));
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite1".into(),
            xml: r#"<xml><block id="hf_blk" type="motion_movesteps" x="280" y="80"/></xml>"#.into(),
        });
        run(&mut editor, &mut state, pos2(650.0, 350.0));
        assert!(!editor.options.show_flyout, "flyout must be closed when hovering workspace");
        let closed_x = editor.view(editor.workspace_rect).point(pos2(280.0, 80.0)).x;
        assert!(
            closed_x > CATEGORY_WIDTH + FLYOUT_WIDTH + 100.0,
            "block at x=280 must stay to the right of the 310px flyout, got closed_x={closed_x}"
        );

        // Hover category rail -> flyout opens cleanly with zero horizontal block jump
        run(&mut editor, &mut state, pos2(30.0, 160.0));
        assert!(editor.options.show_flyout, "flyout must open on category rail hover");
        let open_x = editor.view(editor.workspace_rect).point(pos2(280.0, 80.0)).x;
        assert!(
            (open_x - closed_x).abs() < 0.01,
            "workspace block jumped on flyout open: closed_x={closed_x}, open_x={open_x}"
        );

        // Disabling hide-flyout must also keep screen X unchanged
        install_test_addons(&ctx, r#"{"hide-flyout":{"enabled":false}}"#);
        run(&mut editor, &mut state, pos2(650.0, 350.0));
        let disabled_x = editor.view(editor.workspace_rect).point(pos2(280.0, 80.0)).x;
        assert!(
            (disabled_x - closed_x).abs() < 0.01,
            "workspace block jumped when disabling hide-flyout: closed_x={closed_x}, disabled_x={disabled_x}"
        );
    }

    /// A pointer event at `pointer`, advanced by `dt` seconds of frame time.
    fn hide_flyout_frame(
        ctx: &Context,
        editor: &mut Editor,
        state: &mut AppState,
        rt: &mut rw_bridge::NullRuntime,
        theme: &Theme,
        screen: Rect,
        time: f64,
        pointer: Pos2,
    ) {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                predicted_dt: 1.0 / 60.0,
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            },
            |ui| {
                editor.show(ui, state, rt, theme);
            },
        )
        .drop_without_applying_deltas();
    }

    /// `getSpeedValue()` — scratch-gui/src/addons/addons/hide-flyout/userscript.js:17-25 — drives
    /// `transition-duration` (userscript.js:31-35) on the `transition-property: margin`
    /// (style.css:33-36), so `margin` follows CSS `ease` = `cubic-bezier(0.25, 0.1, 0.25, 1)`
    /// between `0px` and `calc(0px - var(--sa-flyout-width) - 10px)`.
    #[test]
    fn hide_flyout_slide_uses_the_addon_durations_and_css_ease() {
        assert_eq!(crate::addon_hooks::css_ease_pub(0.0), 0.0);
        assert_eq!(crate::addon_hooks::css_ease_pub(1.0), 1.0);
        // CSS ease is asymmetric: 0.25 -> 0.4085…, 0.5 -> 0.8024…, 0.75 -> 0.9605…
        // (cubic-bezier(0.25, 0.1, 0.25, 1) sampled like Chromium's `CubicBezier`).
        let quarter = crate::addon_hooks::css_ease_pub(0.25);
        let half = crate::addon_hooks::css_ease_pub(0.5);
        let three_quarters = crate::addon_hooks::css_ease_pub(0.75);
        assert!((quarter - 0.4085).abs() < 0.002, "ease(0.25) = {quarter}");
        assert!((half - 0.8024).abs() < 0.002, "ease(0.5) = {half}");
        assert!((three_quarters - 0.9605).abs() < 0.002, "ease(0.75) = {three_quarters}");
        // Monotonic, and symmetric-ish flattening at the end (the curve ends flat).
        assert!(quarter < half && half < three_quarters);
        assert!(crate::addon_hooks::css_ease_pub(0.9) > three_quarters);
    }

    #[test]
    fn hide_flyout_animates_the_margin_triggers_and_delays_from_the_reference() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"cathover","speed":"default","lockLoad":false}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));

        // Setup frame: `onmouseleave(null, 0)` leaves the palette closed and fully off-screen.
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.0, pos2(650.0, 350.0));
        let flyout_full = editor.flyout_open_rect();
        assert!(flyout_full.is_positive(), "the toolbox must report the open flyout rect");
        let closed = editor.slid_flyout(flyout_full);
        assert!(
            (closed.right() - (flyout_full.left() - addon_hooks::FLYOUT_HIDDEN_MARGIN)).abs() < 0.01,
            "closed flyout must sit one width + 10px left of the rail: closed={closed:?} open={flyout_full:?}"
        );

        // mouseenter on the category rail: the default 0.3s `margin` transition starts.
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.05, pos2(30.0, 160.0));
        assert!(editor.flyout_visible(), "hovering the rail opens the palette");
        let started = editor.flyout_progress();
        assert!(started < 0.05, "the slide must start from the closed margin, got {started}");

        // ~90ms into the 0.3s transition CSS `ease` has covered 0.5133 of the distance
        // (cubic-bezier(0.25, 0.1, 0.25, 1) at x = 0.3).
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.14, pos2(30.0, 160.0));
        let eased = editor.flyout_progress();
        assert!(
            (f64::from(eased) - crate::addon_hooks::css_ease_pub(0.3)).abs() < 0.02,
            "open at t=90ms/300ms must follow CSS ease, got {eased}"
        );
        // The Verify suite pairs each published `progress` with the instant it was computed at
        // (`slideElapsedMs` / `slideSeq`); 50ms -> 140ms is 90ms into the first transition.
        assert!((editor.flyout_elapsed - 0.09).abs() < 1e-6, "elapsed = {}", editor.flyout_elapsed);
        assert_eq!(editor.flyout_seq, 1, "starting the slide must bump its sequence");

        // The transition finishes at 0.3s exactly (getSpeedValue()["default"] = "0.3").
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.36, pos2(30.0, 160.0));
        assert!((editor.flyout_progress() - 1.0).abs() < 1e-6, "palette must be fully open after 0.3s");
        // A finished transition keeps reporting its full duration, not the idle 0.
        assert!((editor.flyout_elapsed - 0.3).abs() < 1e-6, "elapsed = {}", editor.flyout_elapsed);

        // mouseleave closes over the same 0.3s and starts from the open margin.
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.4, pos2(650.0, 350.0));
        assert!(!editor.flyout_visible(), "leaving the palette closes it");
        let closing = editor.flyout_progress();
        assert!(closing > 0.95, "the closing slide starts at the open margin, got {closing}");
        assert_eq!(editor.flyout_seq, 2, "the close is a new transition");
        assert!(editor.flyout_elapsed < 1e-6, "the close restarts the elapsed time");
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.75, pos2(650.0, 350.0));
        assert!(editor.flyout_progress() < 1e-6, "palette must be fully closed after 0.3s");
    }

    /// `speed: none` must not animate (`getSpeedValue()` returns `"0"`, userscript.js:19).
    #[test]
    fn hide_flyout_instant_speed_has_no_intermediate_frames() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"cathover","speed":"none","lockLoad":false}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.0, pos2(650.0, 350.0));
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.016, pos2(30.0, 160.0));
        assert_eq!(editor.flyout_progress(), 1.0, "speed none jumps straight to the open margin");
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.032, pos2(650.0, 350.0));
        assert_eq!(editor.flyout_progress(), 0.0, "speed none jumps straight to the closed margin");
    }

    /// A block drag out of the palette keeps it open until the mouseup that drops the block
    /// (`closeOnMouseUp`; userscript.js:84-87, 134-139).
    #[test]
    fn hide_flyout_keeps_the_palette_open_while_dragging_and_closes_on_release() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"cathover","speed":"none","lockLoad":false}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.0, pos2(650.0, 350.0));
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.016, pos2(30.0, 160.0));
        assert!(editor.flyout_visible());
        let flyout = editor.slid_flyout(editor.flyout_open_rect());
        let template = editor.flyout.layout.scripts.first().unwrap();
        // scratch-blocks flyout layout: 12px block margin and the canvas' 2px scrollbar inset
        // (scratch-blocks/core/flyout_vertical.js:497-500, `flyout_view`), at the flyout's own
        // fixed 0.675 scale (`START_SCALE`).
        let from = flyout.min
            + vec2(0.0, 2.0)
            + template.blocks[0].bounds.center().to_vec2() * START_SCALE;
        let button = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Park over the palette first (already there), then press the flyout block. A press
        // starts `Press::Block`; the drag begins once the pointer moves past the flyout's 10px
        // threshold (`core/flyout_base.js:259`, `input.rs` `Press::Block` handling).
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.03),
                predicted_dt: 1.0 / 60.0,
                events: vec![button(from, true)],
                ..Default::default()
            },
            |ui| {
                editor.show(ui, &mut state, &mut rt, &theme);
            },
        )
        .drop_without_applying_deltas();
        assert!(editor.press.is_some(), "pressing a flyout block arms a press");
        // Move well past the threshold and towards the workspace (out of the scroll cone).
        let to = pos2(from.x + 220.0, from.y + 40.0);
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.045),
                predicted_dt: 1.0 / 60.0,
                events: vec![egui::Event::PointerMoved(to)],
                ..Default::default()
            },
            |ui| {
                editor.show(ui, &mut state, &mut rt, &theme);
            },
        )
        .drop_without_applying_deltas();
        assert!(editor.drag.is_some(), "moving past the threshold starts the drag");
        let outside = pos2(600.0, 300.0);
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.05, outside);
        assert!(
            editor.flyout_visible(),
            "the palette stays open while the block is being dragged"
        );
        // Release: `closeOnMouseUp` closes it with the setting's speed.
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.07),
                predicted_dt: 1.0 / 60.0,
                events: vec![button(outside, false)],
                ..Default::default()
            },
            |ui| {
                editor.show(ui, &mut state, &mut rt, &theme);
            },
        )
        .drop_without_applying_deltas();
        assert!(
            !editor.flyout_visible(),
            "releasing the drag outside the palette closes it"
        );
    }

    /// The lock button pins the palette open in both hover modes and is hidden in
    /// "category click" (`--hideFlyout-lockDisplay`, addon.json customCssVariables).
    #[test]
    fn hide_flyout_lock_button_pins_the_palette_in_the_hover_modes() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"cathover","speed":"none","lockLoad":false}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.0, pos2(30.0, 160.0));
        assert!(editor.flyout_visible());
        // Click the 32x32 lock: `translate(calc(250px - 15px - 32px), 3px)` (style.css:63-68).
        let flyout = editor.slid_flyout(editor.flyout_open_rect());
        let lock = Rect::from_min_size(flyout.right_top() + vec2(-47.0, 3.0), vec2(32.0, 32.0));
        let at = lock.center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.016),
                predicted_dt: 1.0 / 60.0,
                events: vec![egui::Event::PointerMoved(at), button(true)],
                ..Default::default()
            },
            |ui| {
                editor.show(ui, &mut state, &mut rt, &theme);
            },
        )
        .drop_without_applying_deltas();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.032),
                predicted_dt: 1.0 / 60.0,
                events: vec![button(false)],
                ..Default::default()
            },
            |ui| {
                editor.show(ui, &mut state, &mut rt, &theme);
            },
        )
        .drop_without_applying_deltas();
        assert!(editor.flyout_locked(), "clicking the lock pins the palette");
        // Locked: leaving the palette keeps it open (userscript.js:83).
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.05, pos2(650.0, 350.0));
        assert!(editor.flyout_visible(), "a locked palette stays open after mouseleave");

        // `lockLoad: true` starts locked (`autoLock()`, userscript.js:49-61).
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"hover","speed":"none","lockLoad":true}}"#,
        );
        let mut editor = Editor::default();
        // Point at the workspace so the initial setup (not a rail hover) decides the state.
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.1, pos2(650.0, 350.0));
        assert!(editor.flyout_locked(), "lockLoad starts the palette locked");
        assert!(editor.flyout_visible(), "a locked palette starts open");
    }

    /// Category-click mode: the first click opens on a category, a second click on the same
    /// category closes it, and the highlight is dropped when it closes
    /// (userscript.js:181-202).
    #[test]
    fn hide_flyout_category_click_toggles_on_the_same_category() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"category","speed":"none","lockLoad":false}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        // The addon clears the selected item's highlight on setup (userscript.js:141-143).
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.0, pos2(650.0, 350.0));
        assert!(!editor.flyout_visible(), "category-click starts closed");
        assert!(!editor.category_highlighted(), "the initial category is deselected");

        assert!(!editor.flyout_category_click("motion", true));
        assert!(editor.flyout_visible(), "the first category click opens the palette");
        assert!(editor.category_highlighted());

        assert!(editor.flyout_category_click("motion", true), "the second click closes it");
        assert!(!editor.flyout_visible());
        assert!(!editor.category_highlighted(), "closing deselects the category");

        // A different category reopens it.
        assert!(!editor.flyout_category_click("looks", true));
        assert!(editor.flyout_visible());
        assert!(editor.category_highlighted());
    }

    /// Switching tabs back to Code closes the palette in the hover modes
    /// (`ACTIVATE_TAB`, userscript.js:115-127).
    #[test]
    fn hide_flyout_closes_when_the_code_tab_is_activated() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"hide-flyout":{"enabled":true,"toggle":"cathover","speed":"none","lockLoad":false}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.0, pos2(30.0, 160.0));
        assert!(editor.flyout_visible());
        state.tab = rw_core::EditorTab::Costumes;
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.016, pos2(30.0, 160.0));
        // Leaving the Code tab does not close by itself; re-activating it does.
        assert!(editor.flyout_visible(), "the addon only reacts to ACTIVATE_TAB on the code tab");
        state.tab = rw_core::EditorTab::Code;
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.032, pos2(30.0, 160.0));
        assert!(!editor.flyout_visible(), "activating the code tab closes the palette");
        // A locked palette survives the tab switch (`onmouseleave` returns early, userscript.js:83).
        // Park the pointer in the workspace first so the next rail hover is a real mouseenter.
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.05, pos2(650.0, 350.0));
        editor.set_flyout_lock_for_test(true);
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.06, pos2(30.0, 160.0));
        assert!(editor.flyout_visible(), "the locked palette opens on rail hover");
        state.tab = rw_core::EditorTab::Sounds;
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.07, pos2(30.0, 160.0));
        state.tab = rw_core::EditorTab::Code;
        hide_flyout_frame(&ctx, &mut editor, &mut state, &mut rt, &theme, screen, 0.08, pos2(30.0, 160.0));
        assert!(editor.flyout_visible(), "a locked palette stays open across tab switches");
    }

    #[test]
    fn columns_addon_places_operators_and_my_blocks_in_second_column_at_310px_width() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(&ctx, r#"{"columns":{"enabled":true}}"#);
        let mut editor = Editor::default();
        let mut rt = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite1".into()),
            targets: vec![rw_core::Target {
                id: "sprite1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        // 1280×720 with a 48px menu bar and 43px tab bar.
        let panel = Rect::from_min_size(pos2(0.0, 91.0), vec2(796.0, 629.0));
        let mut frame = |editor: &mut Editor| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
                    ..Default::default()
                },
                |ui| {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(panel), |ui| {
                        editor.show(ui, &mut state, &mut rt, &theme);
                    });
                },
            )
            .drop_without_applying_deltas();
        };
        frame(&mut editor);
        frame(&mut editor);

        // Workspace starts at x = 1 + 310 = 311 in columns mode
        assert!(
            (editor.workspace_rect.left() - (1.0 + CATEGORY_WIDTH + FLYOUT_WIDTH)).abs() < 0.5,
            "expected columns toolbox width 310px, workspace left={}",
            editor.workspace_rect.left()
        );
        let flyout = editor.hide_flyout_open_rect;
        // Pinned TurboWarp at 1280×720: 181px from toolbox top to flyout top.
        let menu = Rect::from_min_max(pos2(flyout.left(), panel.top() + 1.0), flyout.right_top());
        assert_eq!(menu.height(), 181.0);
        let button = input::columns_button_rect(menu, false);
        assert_eq!(button, Rect::from_min_size(menu.min + vec2(7.0, 147.0), vec2(294.0, 28.0)));
        assert_eq!(input::columns_button_rect(menu, true).left(), menu.left() + 9.0);
        let (rects, _) = editor.category_rects(menu);
        for (id, offset) in [
            ("motion", vec2(4.0, 4.0)),
            ("sensing", vec2(159.0, 4.0)),
            ("operators", vec2(159.0, 32.0)),
            ("myBlocks", vec2(159.0, 88.0)),
        ] {
            let index = editor.flyout.categories.iter().position(|category| category.id == id).unwrap();
            assert_eq!(rects[index], Rect::from_min_size(menu.min + offset, vec2(147.0, 28.0)));
        }

        editor.on_event(&Event::ToolboxUpdate {
            target: Some("sprite1".into()),
            xml: r##"<category name="Pen" id="pen" colour="#0FBD8C" secondaryColour="#0DA57A"><block type="pen_clear"></block></category>"##.into(),
            blocks_json: String::new(),
        });
        frame(&mut editor);
        frame(&mut editor);
        let flyout = editor.hide_flyout_open_rect;
        let extended_menu = Rect::from_min_max(menu.min, flyout.right_top());
        assert_eq!(extended_menu.height(), 217.0);
        let (rects, _) = editor.category_rects(extended_menu);
        let pen = editor.flyout.categories.iter().position(|category| category.id == "pen").unwrap();
        assert_eq!(rects[pen].min, menu.min + vec2(4.0, 152.0));

        install_test_addons(&ctx, r#"{"columns":{"enabled":true},"editor-compact":{"enabled":true}}"#);
        frame(&mut editor);
        let flyout = editor.hide_flyout_open_rect;
        let compact_menu = Rect::from_min_max(menu.min, flyout.right_top());
        assert_eq!(compact_menu.height(), 193.0);
        let (rects, _) = editor.category_rects(compact_menu);
        assert_eq!(rects[pen].min, menu.min + vec2(4.0, 132.0));
    }

    #[test]
    fn sensing_of_lists_and_commits_other_sprite_local_variables() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"editor-searchable-dropdowns":{"enabled":true}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("s1".into()),
            targets: vec![
                rw_core::Target {
                    id: "stage".into(),
                    name: "Stage".into(),
                    is_stage: true,
                    ..Default::default()
                },
                rw_core::Target {
                    id: "s1".into(),
                    name: "Sprite1".into(),
                    ..Default::default()
                },
                rw_core::Target {
                    id: "s2".into(),
                    name: "Sprite2".into(),
                    variables: vec![rw_core::TargetVariable {
                        id: "v_s2_secret".into(),
                        name: "s2_secret".into(),
                        kind: String::new(),
                        is_cloud: false,
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "s1".into(),
            xml: r#"<xml><block id="b6_of" type="sensing_of" x="40" y="220">
                <field name="PROPERTY">x position</field>
                <value name="OBJECT"><shadow id="b6_of_obj" type="sensing_of_object_menu"><field name="OBJECT">Sprite2</field></shadow></value>
            </block></xml>"#
                .into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        let run = |editor: &mut Editor,
                   state: &mut AppState,
                   rt: &mut RecordingRuntime,
                   events: Vec<egui::Event>| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, state, rt, &theme);
                },
            )
            .drop_without_applying_deltas();
        };
        run(&mut editor, &mut state, &mut rt, vec![]);

        let of_block = &editor.workspace.blocks["b6_of"];
        let prop_arg = &definitions::definition(&editor.definitions, "sensing_of")
            .unwrap()
            .rows[0]
            .1[0];
        let opts = toolbox::menu_options(&editor.workspace, &state, of_block, prop_arg);
        assert!(
            opts.contains(&("s2_secret".into(), "s2_secret".into())),
            "sensing_of PROPERTY options missing Sprite2 local variable s2_secret: {opts:?}"
        );

        // Click PROPERTY dropdown on b6_of, filter "s2_secret", press ArrowDown + Enter
        let placed = editor.layout.block("b6_of").unwrap();
        let prop_hit = placed
            .measure
            .fields
            .iter()
            .find(|f| f.arg.name == "PROPERTY")
            .unwrap();
        let click_pt = editor
            .view(editor.workspace_rect)
            .rect(prop_hit.rect.translate(placed.at.to_vec2()))
            .center();
        let btn = |pressed| egui::Event::PointerButton {
            pos: click_pt,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(
            &mut editor,
            &mut state,
            &mut rt,
            vec![egui::Event::PointerMoved(click_pt), btn(true)],
        );
        run(&mut editor, &mut state, &mut rt, vec![btn(false)]);
        assert!(editor.field.is_some(), "PROPERTY dropdown should open");
        run(
            &mut editor,
            &mut state,
            &mut rt,
            vec![egui::Event::Text("s2_secret".into())],
        );
        run(
            &mut editor,
            &mut state,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run(
            &mut editor,
            &mut state,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.field.is_none(), "Enter should commit and close dropdown");
        assert_eq!(editor.workspace.blocks["b6_of"].fields["PROPERTY"].text, "s2_secret");
        assert!(
            rt.0.iter().any(|ev| {
                ev["type"] == "change"
                    && ev["blockId"] == "b6_of"
                    && ev["name"] == "PROPERTY"
                    && ev["newValue"] == "s2_secret"
            }),
            "expected VM field change event for s2_secret, got {:?}",
            rt.0
        );
    }

    #[test]
    fn variable_dropdown_enter_creates_the_searched_name() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"editor-searchable-dropdowns":{"enabled":true}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("s1".into()),
            targets: vec![rw_core::Target {
                id: "s1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::WorkspaceUpdate {
            target: "s1".into(),
            xml: r#"<xml><block id="b" type="data_setvariableto" x="40" y="40"><field name="VAR"></field><value name="VALUE"><shadow id="v" type="text"><field name="TEXT">0</field></shadow></value></block></xml>"#
                .into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        let run = |editor: &mut Editor,
                   state: &mut AppState,
                   rt: &mut RecordingRuntime,
                   events: Vec<egui::Event>| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, state, rt, &theme);
                },
            )
            .drop_without_applying_deltas();
        };
        run(&mut editor, &mut state, &mut rt, vec![]);
        let placed = editor.layout.block("b").unwrap();
        let var_hit = placed
            .measure
            .fields
            .iter()
            .find(|f| f.arg.name == "VAR")
            .unwrap();
        let click_pt = editor
            .view(editor.workspace_rect)
            .rect(var_hit.rect.translate(placed.at.to_vec2()))
            .center();
        let btn = |pressed| egui::Event::PointerButton {
            pos: click_pt,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(
            &mut editor,
            &mut state,
            &mut rt,
            vec![egui::Event::PointerMoved(click_pt), btn(true)],
        );
        run(&mut editor, &mut state, &mut rt, vec![btn(false)]);
        assert!(editor.field.is_some(), "VAR dropdown should open");
        run(
            &mut editor,
            &mut state,
            &mut rt,
            vec![egui::Event::Text("newvar".into())],
        );
        run(&mut editor, &mut state, &mut rt, vec![]);
        run(
            &mut editor,
            &mut state,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(
            editor.field.is_none(),
            "Enter should create and close, search={:?}",
            editor.field.as_ref().map(|f| f.search.clone())
        );
        assert!(
            editor
                .workspace
                .variables
                .values()
                .any(|var| var.name == "newvar"),
            "newvar should be created: {:?}",
            editor.workspace.variables.values().map(|v| &v.name).collect::<Vec<_>>()
        );
        assert_eq!(editor.workspace.blocks["b"].fields["VAR"].text, "newvar");
    }

    #[test]
    fn custom_extension_loop_repeat_icon_centered_and_dynamic_menu_shadow_commits() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        #[derive(Default)]
        struct DynMenuRuntime {
            events: Vec<Value>,
        }
        impl Runtime for DynMenuRuntime {
            fn send(&mut self, command: Command) {
                if let Command::BlockEvent { json } = command {
                    self.events.push(serde_json::from_str(&json).unwrap());
                }
            }
            fn poll(&mut self) -> Vec<Event> {
                Vec::new()
            }
            fn set_stage_rect(&mut self, _: Option<[f32; 4]>) {}
            fn extension_menu_options(
                &self,
                opcode: &str,
                field: &str,
            ) -> Option<Vec<(String, String)>> {
                if opcode == "b6verify_menu_dynMenu" && field == "dynMenu" {
                    Some(vec![
                        ("AlphaDyn".into(), "AlphaDyn".into()),
                        ("BetaDyn".into(), "BetaDyn".into()),
                        ("GammaDyn".into(), "GammaDyn".into()),
                    ])
                } else {
                    None
                }
            }
        }

        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        install_test_addons(
            &ctx,
            r#"{"editor-searchable-dropdowns":{"enabled":true}}"#,
        );
        let mut editor = Editor::default();
        let mut rt = DynMenuRuntime::default();
        let mut state = AppState {
            editing_target: Some("s1".into()),
            targets: vec![rw_core::Target {
                id: "s1".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let category_json = json!({
            "id": "b6verify",
            "color1": "#2266cc",
            "color2": "#1c54a8",
            "color3": "#164385",
            "menus": [{
                "json": {
                    "type": "b6verify_menu_dynMenu",
                    "message0": "%1",
                    "inputsInline": true,
                    "output": "String",
                    "outputShape": 3,
                    "colour": "#2266cc",
                    "colourSecondary": "#1c54a8",
                    "colourTertiary": "#164385",
                    "args0": [{
                        "type": "field_dropdown",
                        "name": "dynMenu",
                        "options": [["AlphaDyn", "AlphaDyn"], ["BetaDyn", "BetaDyn"], ["GammaDyn", "GammaDyn"]],
                        "dynamicMenu": "b6verify_menu_dynMenu\0dynMenu"
                    }]
                }
            }],
            "blocks": [
                {
                    "json": {
                        "type": "b6verify_myLoop",
                        "message0": "loop verify %1",
                        "args0": [{"type": "input_value", "name": "N"}],
                        "message1": "%1",
                        "args1": [{"type": "input_statement", "name": "SUBSTACK"}],
                        "lastDummyAlign2": "RIGHT",
                        "message2": "%1",
                        "args2": [{"type": "field_image", "src": "media://repeat.svg", "width": 24, "height": 24}],
                        "extensions": ["scratch_extension"],
                        "previousStatement": null,
                        "nextStatement": null
                    }
                },
                {
                    "json": {
                        "type": "b6verify_dynCmd",
                        "message0": "pick %1",
                        "args0": [{
                            "type": "field_dropdown",
                            "name": "DYN",
                            "options": [["AlphaDyn", "AlphaDyn"], ["BetaDyn", "BetaDyn"], ["GammaDyn", "GammaDyn"]],
                            "dynamicMenu": "b6verify_dynCmd\0DYN"
                        }],
                        "extensions": ["scratch_extension"],
                        "previousStatement": null,
                        "nextStatement": null
                    }
                }
            ]
        })
        .to_string();
        editor.on_event(&Event::ExtensionAdded {
            id: "b6verify".into(),
            category_json,
        });
        editor.on_event(&Event::WorkspaceUpdate {
            target: "s1".into(),
            xml: r#"<xml>
                <block id="b6_loop" type="b6verify_myLoop" x="40" y="40">
                    <value name="N"><shadow id="b6_loop_n" type="math_number"><field name="NUM">3</field></shadow></value>
                </block>
                <block id="b6_dyn" type="b6verify_dynCmd" x="40" y="180">
                    <value name="DYN"><shadow id="b6_dyn_m" type="b6verify_menu_dynMenu"><field name="dynMenu">AlphaDyn</field></shadow></value>
                </block>
            </xml>"#
                .into(),
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(796.0, 628.0));
        let mut run = |editor: &mut Editor, rt: &mut DynMenuRuntime, events: Vec<egui::Event>| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, &mut state, rt, &theme);
                },
            )
            .drop_without_applying_deltas();
        };
        run(&mut editor, &mut rt, vec![]);

        // 1) Extension LOOP repeat.svg must be vertically centered in the 32wu footer (not shifted +4wu down)
        let loop_placed = editor.layout.block("b6_loop").unwrap();
        let footer_top = loop_placed.measure.outline.size.y - geometry::MOUTH_FOOT;
        let repeat_rect = loop_placed
            .measure
            .decorations
            .iter()
            .find_map(|d| match d {
                layout::Visual::Image { source, rect, .. } if source.ends_with("repeat.svg") => {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("b6_loop must lay out media://repeat.svg");
        assert!(
            (repeat_rect.center().y - (footer_top + geometry::MOUTH_FOOT * 0.5)).abs() < 0.01,
            "repeat.svg should be centered in the 32wu footer (footer_top={footer_top}, rect={repeat_rect:?})"
        );

        // 2) Clicking the shadow menu on b6_dyn opens b6_dyn_m/dynMenu and ArrowDown+Enter commits "BetaDyn"
        let menu_placed = editor
            .layout
            .block("b6_dyn_m")
            .expect("b6_dyn_m shadow menu must be laid out inside b6_dyn");
        let click_pt = editor.view(editor.workspace_rect).rect(menu_placed.bounds).center();
        let btn = |pressed| egui::Event::PointerButton {
            pos: click_pt,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::PointerMoved(click_pt), btn(true)],
        );
        run(&mut editor, &mut rt, vec![btn(false)]);
        assert_eq!(
            editor.field.as_ref().map(|f| (f.block.as_str(), f.field.arg.name.as_str())),
            Some(("b6_dyn_m", "dynMenu"))
        );
        run(&mut editor, &mut rt, vec![egui::Event::Text("BetaDyn".into())]);
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.field.is_none());
        assert_eq!(editor.workspace.blocks["b6_dyn_m"].fields["dynMenu"].text, "BetaDyn");
        assert!(
            rt.events.iter().any(|ev| {
                ev["type"] == "change"
                    && ev["blockId"] == "b6_dyn_m"
                    && ev["name"] == "dynMenu"
                    && ev["oldValue"] == "AlphaDyn"
                    && ev["newValue"] == "BetaDyn"
            }),
            "expected VM field change event on b6_dyn_m/dynMenu -> BetaDyn, got {:?}",
            rt.events
        );
    }

    #[test]
    fn js_round_and_view_translation_parity_without_zoom_drift() {
        // JS Math.round(v) rounds halves toward +infinity (workspace_svg.js:873-874).
        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(-0.5), 0.0);
        assert_eq!(js_round(-1.5), -1.0);
        assert_eq!(js_round(-11.5556), -12.0);
        assert_eq!(js_round(-9.6296), -10.0);
        assert_eq!(js_round(-47.1111), -47.0);
        assert_eq!(js_round(-39.2593), -39.0);
        assert_eq!(js_round(13.3333), 13.0);
        assert_eq!(js_round(11.1111), 11.0);

        let mut editor = Editor::default();
        let ws = Rect::from_min_size(pos2(311.0, 92.0), vec2(485.0, 628.0));
        let pivot = ws.min + vec2(24.0, 20.0);
        let initial_world = editor.exact_view(ws).world(pivot);

        // Step through all canonical zoom levels (zmin, z1.0, z2.0, zmax) and back to zdefault.
        for &(target_zoom, expected_dx, expected_dy) in &[
            (0.3, 13.0, 11.0),
            (1.0, -12.0, -10.0),
            (2.0, -47.0, -39.0),
            (3.0, -83.0, -69.0),
            (START_SCALE, 0.0, 0.0),
        ] {
            editor.zoom_to(pivot, ws, target_zoom);
            let rendered = editor.view(ws);
            assert_eq!(
                rendered.origin,
                ws.min + vec2(expected_dx, expected_dy),
                "rendered origin mismatch at zoom={target_zoom}"
            );
            let after_world = editor.exact_view(ws).world(pivot);
            assert!(
                (after_world - initial_world).length() < 1e-3,
                "zoom pivot drifted at zoom={target_zoom}: {initial_world:?} -> {after_world:?}"
            );
        }
        assert!(
            editor.pan.length() < 1e-3,
            "returning to START_SCALE must have zero cumulative pan drift, got {:?}",
            editor.pan
        );
    }

    #[test]
    fn block_text_anchor_includes_field_top_padding_and_middle_baseline_offset() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        let xml = r#"<xml><block id="mv" type="motion_movesteps" x="24" y="20">
            <value name="STEPS"><shadow id="num" type="math_number"><field name="NUM">10</field></shadow></value>
        </block></xml>"#;
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let ws = Workspace::parse(xml).expect("parse workspace");
        let defs = Definitions::default();
        let palette = Palette::new(&theme, false, false);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let layout = Layout::build(ui.ctx(), &ws, &defs, palette, None, |_, _| Vec::new());
            let placed = layout.block("mv").expect("mv block");
            let row_center = placed.measure.outline.size.y * 0.5;
            let expected_y = row_center + geometry::FIELD_TOP_PADDING;

            let text_ys: Vec<f32> = placed
                .measure
                .decorations
                .iter()
                .filter_map(|v| match v {
                    layout::Visual::Text { at, .. } => Some(at.y),
                    _ => None,
                })
                .collect();
            assert!(!text_ys.is_empty(), "expected label text visuals on motion_movesteps");
            for y in text_ys {
                assert!(
                    (y - expected_y).abs() < 1e-3,
                    "label text anchor y={y} must include FIELD_TOP_PADDING ({expected_y})"
                );
            }
        })
        .drop_without_applying_deltas();

        // SVG dominant-baseline="middle" shifts baseline by +x_height/2 (field.js:252).
        assert_eq!(render::middle_baseline_offset(Some(8.0), 1.0, 18.0, 14.0), 4.0);
        // Fallback when x-height is unavailable uses baseline - line_height / 2.
        assert_eq!(render::middle_baseline_offset(None, 1.0, 18.0, 14.0), 5.0);
    }

    /// Two-block RWB1 cycle. `x` changes the payload hash without changing the repair.
    fn cyclic_workspace_binary(x: f32) -> Vec<u8> {
        let mut strings: Vec<String> = Vec::new();
        let mut intern = |value: &str| -> u32 {
            if let Some(index) = strings.iter().position(|s| s == value) {
                return index as u32;
            }
            strings.push(value.to_owned());
            (strings.len() - 1) as u32
        };
        let b0 = intern("b0");
        let b1 = intern("b1");
        let opcode0 = intern("event_whenflagclicked");
        let opcode1 = intern("motion_movesteps");

        let mut body = Vec::new();
        let mut u32le = |body: &mut Vec<u8>, value: u32| {
            body.extend_from_slice(&value.to_le_bytes());
        };
        u32le(&mut body, 0);
        u32le(&mut body, 0);
        u32le(&mut body, 1);
        u32le(&mut body, b0);
        u32le(&mut body, 2);
        for (id, opcode, next, at_x) in [(b0, opcode0, b1, x), (b1, opcode1, b0, 0.0)] {
            u32le(&mut body, id);
            u32le(&mut body, opcode);
            body.extend_from_slice(&at_x.to_le_bytes());
            body.extend_from_slice(&0f32.to_le_bytes());
            body.push(0b10);
            u32le(&mut body, next);
            body.extend_from_slice(&0u16.to_le_bytes());
            body.extend_from_slice(&0u16.to_le_bytes());
        }

        let mut payload = Vec::new();
        payload.extend_from_slice(&0x5257_4231u32.to_le_bytes());
        payload.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        for string in &strings {
            payload.extend_from_slice(&(string.len() as u32).to_le_bytes());
            payload.extend_from_slice(string.as_bytes());
        }
        payload.extend_from_slice(&body);
        payload
    }

    fn paint_frame(editor: &mut Editor, state: &mut AppState, runtime: &mut RecordingRuntime) {
        editor.synchronize(state, runtime);
        for msg in editor.pending_alerts.drain(..) {
            state.modals.alert(rw_core::Alert::warn(msg));
        }
    }

    #[test]
    fn ingest_notice_is_shown_once_per_project_load() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let mut editor = Editor::new(None);
        let mut runtime = RecordingRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            ..Default::default()
        };
        let first = cyclic_workspace_binary(0.0);
        let second = cyclic_workspace_binary(12.0);
        assert_ne!(hash_bytes(&first), hash_bytes(&second));

        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceBinary {
            target: "sprite".into(),
            data: first.clone(),
        });
        paint_frame(&mut editor, &mut state, &mut runtime);
        assert_eq!(state.modals.alerts.len(), 1);
        assert!(
            state.modals.alerts[0].message.contains("repaired"),
            "{}",
            state.modals.alerts[0].message
        );

        editor.on_event(&Event::WorkspaceBinary {
            target: "sprite".into(),
            data: second,
        });
        paint_frame(&mut editor, &mut state, &mut runtime);
        assert_eq!(editor.workspace.blocks["b0"].at.x, 12.0);
        assert_eq!(
            state.modals.alerts.len(),
            1,
            "a changed snapshot of the same load must not raise the notice again"
        );

        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceBinary {
            target: "sprite".into(),
            data: first,
        });
        paint_frame(&mut editor, &mut state, &mut runtime);
        assert_eq!(
            state.modals.alerts.len(),
            2,
            "the next project load can warn once more"
        );
    }
}
