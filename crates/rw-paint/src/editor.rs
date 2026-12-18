use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::Arc,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use egui::{Color32, Ui};
use image::RgbaImage;
use kurbo::{Affine, Point, Rect, Shape, Vec2};
use rw_addons::paint::{
    PaintSnapState, SnapGuide, StageColorPatch, compute_snap_move, compute_snap_scale,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, Costume, Event};
use rw_theme::Theme;
use serde_json::json;

use crate::{
    ARTBOARD,
    bitmap::{self, Bitmap},
    canvas, fonts, geometry, text_raster, toolbar,
    vector::{self, Element, EndpointHit, Gradient, Item, NodePath, Paint, Scene, Vector},
    workspace,
};

// scratch-paint reducers/fill-style.js:7 (DEFAULT_COLOR = '#9966FF')
const SCRATCH_PURPLE: Color32 = Color32::from_rgb(153, 102, 255);
pub(crate) const DEFAULT_ZOOM: f64 = 0.5; // scratch-paint helper/view.js:157-158
const ZOOM_FIT_PADDING: f64 = 1.5; // scratch-paint helper/view.js:17,201-202 (25% on each side)
const MAX_FIT_MAGNIFICATION: f64 = 16.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Select,
    Reshape,
    Brush,
    Eraser,
    Fill,
    Text,
    Line,
    Oval,
    Rectangle,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Document {
    Vector(Vector),
    Bitmap(Bitmap),
}

impl Default for Document {
    fn default() -> Self {
        Self::Vector(Vector::default())
    }
}

impl Document {
    pub fn is_bitmap(&self) -> bool {
        matches!(self, Self::Bitmap(_))
    }
}

pub(crate) const MAX_STROKE_WIDTH: f64 = 100.0; // scratch-paint reducers/stroke-width.js:6

#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) enum Selection {
    #[default]
    None,
    Vector(Vec<usize>),
    Bitmap(Rect),
}

impl Selection {
    pub fn items(&self) -> &[usize] {
        match self {
            Self::Vector(indices) => indices,
            _ => &[],
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::None => true,
            Self::Vector(indices) => indices.is_empty(),
            Self::Bitmap(rect) => rect.area() <= 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct AnchorRef {
    pub path: NodePath,
    pub index: usize,
}

#[derive(Clone)]
pub(crate) enum FloatingKind {
    Pixels,
    Shape {
        oval: bool,
        filled: bool,
        thickness: f64,
        paint: Paint,
        local_rect: Rect,
    },
    Text {
        text: String,
        font: String,
        size: f64,
        paint: Paint,
        anchor: Point,
    },
}

#[derive(Clone)]
pub(crate) struct FloatingBitmap {
    base: Bitmap,
    pub(crate) kind: FloatingKind,
    pixels: Arc<RgbaImage>,
    transform: Affine,
}

impl FloatingBitmap {
    fn new(base: Bitmap, pixels: RgbaImage, origin: Point) -> Self {
        Self {
            base,
            kind: FloatingKind::Pixels,
            pixels: Arc::new(pixels),
            transform: Affine::translate(origin.to_vec2()),
        }
    }

    fn new_shape(
        base: Bitmap,
        rect: Rect,
        oval: bool,
        filled: bool,
        thickness: f64,
        paint: Paint,
    ) -> Option<Self> {
        let (pixels, origin) = bitmap::render_shape_image(rect, oval, filled, thickness, paint)?;
        let local_rect = Rect::from_origin_size(Point::ORIGIN, rect.abs().size());
        Some(Self {
            base,
            kind: FloatingKind::Shape {
                oval,
                filled,
                thickness,
                paint,
                local_rect,
            },
            pixels: Arc::new(pixels),
            transform: Affine::translate(origin.to_vec2()),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn new_text(
        base: Bitmap,
        anchor: Point,
        text: String,
        font: String,
        size: f64,
        paint: Paint,
        board: Rect,
        project_fonts: &fonts::ProjectFonts,
    ) -> Option<Self> {
        let (pixels, rect) =
            render_bitmap_text_image(anchor, &text, &font, size, paint, board, project_fonts)?;
        Some(Self {
            base,
            kind: FloatingKind::Text {
                text,
                font,
                size,
                paint,
                anchor,
            },
            pixels: Arc::new(pixels),
            transform: Affine::translate(rect.origin().to_vec2()),
        })
    }

    fn rerender(&mut self, board: Rect, project_fonts: &fonts::ProjectFonts) -> bool {
        match &self.kind {
            FloatingKind::Pixels => false,
            FloatingKind::Shape {
                oval,
                filled,
                thickness,
                paint,
                local_rect,
            } => {
                if let Some((img, _)) =
                    bitmap::render_shape_image(*local_rect, *oval, *filled, *thickness, *paint)
                {
                    self.pixels = Arc::new(img);
                    true
                } else {
                    false
                }
            }
            FloatingKind::Text {
                text,
                font,
                size,
                paint,
                anchor,
            } => {
                if let Some((img, _)) = render_bitmap_text_image(
                    *anchor,
                    text,
                    font,
                    *size,
                    *paint,
                    board,
                    project_fonts,
                ) {
                    self.pixels = Arc::new(img);
                    true
                } else {
                    false
                }
            }
        }
    }

    fn compose(&self, bitmap: &mut Bitmap) -> Rect {
        *bitmap = self.base.clone();
        bitmap.place(&self.pixels, self.transform);
        self.bounds(bitmap)
    }

    fn bounds(&self, bitmap: &Bitmap) -> Rect {
        let size = (
            f64::from(self.pixels.width()),
            f64::from(self.pixels.height()),
        );
        bitmap::pixel_rect(
            self.transform
                .transform_rect_bbox(Rect::from_origin_size(Point::ORIGIN, size)),
            bitmap.board(),
        )
    }
}

fn render_bitmap_text_image(
    anchor: Point,
    text: &str,
    font: &str,
    size: f64,
    paint: Paint,
    board: Rect,
    project_fonts: &fonts::ProjectFonts,
) -> Option<(RgbaImage, Rect)> {
    if let Some((img, rect)) =
        text_raster::rasterize_bitmap_text(anchor, text, font, size, paint, project_fonts)
    {
        return Some((img, rect));
    }
    let mut layer = Vector::new(board);
    let mut node = Element::text_with_size(anchor, text, font, size);
    let (val, op) = layer.paint_parts(paint);
    node.set_paint_attr("fill", &val, op.as_deref());
    layer.items.push(Item::new(node));
    let tree = layer.tree_with_fonts(project_fonts).ok()?;
    let bounds = vector::visual_bounds(&tree, 0)?;
    let x0 = bounds.x0.floor();
    let y0 = bounds.y0.floor();
    let w = (bounds.x1.ceil() - x0).max(1.0) as u32;
    let h = (bounds.y1.ceil() - y0).max(1.0) as u32;
    let pixmap = vector::render(&tree, w, h, 1.0, -x0 as f32, -y0 as f32)?;
    let img = Bitmap::from_pixmap(pixmap).pixels().clone();
    Some((
        img,
        Rect::from_origin_size(Point::new(x0, y0), (f64::from(w), f64::from(h))),
    ))
}

#[derive(Clone)]
enum Clipboard {
    Vector(Vector, Rect),
    Bitmap(RgbaImage, Point),
}

#[derive(Clone, Copy)]
pub(crate) struct View {
    pub center: Point,
    pub zoom: f64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            center: ARTBOARD.center(),
            zoom: DEFAULT_ZOOM,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorField {
    Fill,
    Stroke,
}

#[derive(Clone, Copy)]
pub(crate) enum Handle {
    Move,
    Scale { x: i8, y: i8 },
    Rotate,
    Center,
}

pub(crate) enum GestureKind {
    Paint {
        points: Vec<Point>,
        current: Point,
        constrain: bool,
        centered: bool,
        line_start_hit: Option<EndpointHit>,
        last_bitmap_point: Point,
        stroke_mask: Vec<u8>,
    },
    BitFill {
        last_pixel: (i32, i32),
    },
    Marquee {
        end: Point,
        extend: bool,
    },
    Transform {
        handle: Handle,
        bounds: Rect,
        last: Point,
    },
    Anchor {
        primary: AnchorRef,
        anchors: Vec<AnchorRef>,
        control: Option<geometry::Control>,
    },
    Pan {
        center: Point,
        screen: egui::Pos2,
    },
}

pub(crate) enum DragLayer {
    Static(Scene),
    Active { tree: Scene, delta: Vec2 },
}

pub(crate) struct DragScene {
    pub(crate) layers: Vec<DragLayer>,
    pub(crate) textures: Vec<Option<canvas::DragTexture>>,
    active_layer_indices: Vec<usize>,
    active_item_groups: Vec<Vec<usize>>,
    active_bounds: Option<Rect>,
    static_bounds: Option<Rect>,
    orig_item_visual: Vec<(usize, Option<Rect>)>,
    orig_item_geometry: Vec<(usize, Option<Rect>)>,
    pub(crate) supports_partial: bool,
}

pub(crate) struct Gesture {
    pub start: Point,
    pub kind: GestureKind,
    original: Document,
    floating: Option<FloatingBitmap>,
    selection: Selection,
    restore_selection: Option<Selection>,
    last_modifiers: egui::Modifiers,
    last_pointer: Option<(Point, egui::Pos2, f64)>,
    clone_selection: bool,
    bitmap_preview_bounds: Option<Rect>,
    bitmap_transform_origin: Option<Affine>,
    cached_siblings: Option<Vec<[f64; 4]>>,
}

pub(crate) struct TextEntry {
    pub serial: u64,
    pub point: Point,
    pub text: String,
    pub focus: bool,
    pub size: f32,
    pub item: Option<usize>,
    original: (Document, String),
    history_before_edit: Option<(VecDeque<Arc<Document>>, VecDeque<Arc<Document>>)>,
    last_typed_at: Option<f64>,
}

pub(crate) struct FontPreview {
    font: String,
    saved_fonts: Vec<(usize, Option<String>)>,
    before_doc: Option<Document>,
}

#[derive(Clone, PartialEq, Eq)]
struct CostumeKey {
    target: String,
    index: usize,
    asset_id: String,
}

struct ActiveCostume {
    key: CostumeKey,
    loaded: bool,
    full_name: String,
    last_name: String,
    pending_updates: VecDeque<ExpectedUpdate>,
}

struct ExpectedUpdate {
    center: Point,
    bitmap: bool,
}

impl ExpectedUpdate {
    fn matches(&self, costume: &Costume) -> bool {
        let format = if self.bitmap { "png" } else { "svg" };
        costume.data_format.eq_ignore_ascii_case(format)
            && (self.center.x - costume.rotation_center_x).abs() < 0.000001
            && (self.center.y - costume.rotation_center_y).abs() < 0.000001
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Undo,
    Redo,
    Group,
    Ungroup,
    Order { forward: bool, end: bool },
    Copy,
    Paste,
    Delete,
    Flip(bool),
    Curve(bool),
    Convert,
}

pub(crate) struct ArtworkDamage {
    pub from_generation: u64,
    pub bounds: Rect,
}

pub struct Editor {
    pub(crate) addon_settings: Option<std::sync::Arc<rw_addons::SettingsStore>>,
    pub(crate) onions: crate::onion::OnionSkins,
    addon_defaults: Option<rw_addons::paint::PaintDefaults>,
    input_blocked: bool,
    pub(crate) document: Document,
    pub(crate) board: Rect,
    pub(crate) scene: Option<Scene>,
    pub(crate) scene_bounds: vector::SceneBounds,
    pub(crate) drag_scene: Option<DragScene>,
    pub(crate) shape_preview: Option<Scene>,
    pub(crate) line_preview_endpoints: Option<[Point; 2]>,
    pub(crate) vector_damage: Option<ArtworkDamage>,
    pub(crate) can_patch_vector: bool,
    vector_artwork_bounds: Option<Rect>,
    pub(crate) selection: Selection,
    pub(crate) mode: Mode,
    pub(crate) name: String,
    pub(crate) view: View,
    pub(crate) generation: u64,
    pub(crate) texture: Option<canvas::CanvasTexture>,
    pub(crate) bitmap_dirty: Option<ArtworkDamage>,
    pub(crate) gesture: Option<Gesture>,
    pub(crate) reshape_target: Option<NodePath>,
    pub(crate) anchors: Vec<AnchorRef>,
    pub(crate) text: Option<TextEntry>,
    next_text_serial: u64,
    pub(crate) fill: Paint,
    pub(crate) fill_mixed: bool,
    pub(crate) stroke: Paint,
    pub(crate) stroke_mixed: bool,
    pub(crate) stroke_width: f64,
    pub(crate) vector_brush: f64,
    pub(crate) vector_eraser: f64,
    pub(crate) bitmap_brush: f64,
    pub(crate) bitmap_eraser: f64,
    pub(crate) dark: Option<bool>,
    gui_mode: Option<rw_theme::Mode>,
    pub(crate) filled: bool,
    pub(crate) font: String,
    pub(crate) project_fonts: fonts::ProjectFonts,
    pub(crate) eyedropper: Option<(ColorField, usize)>,
    pub(crate) stage_rect: Option<egui::Rect>,
    pub(crate) pick_stage_enabled: bool,
    pub(crate) stage_loupe: Option<(egui::Pos2, StageColorPatch)>,
    eyedropper_pressed_in_stage: bool,
    pub(crate) error: Option<String>,
    active: Option<ActiveCostume>,
    undo: VecDeque<Arc<Document>>,
    redo: VecDeque<Arc<Document>>,
    /// アプリ側の履歴を使うときは、編集器の中では戻さず要求だけを返す。
    pub(crate) external_history: bool,
    pub(crate) external_can_undo: bool,
    pub(crate) external_can_redo: bool,
    /// `false` が戻す、`true` がやり直す。
    history_request: Option<bool>,
    clipboard: Option<Clipboard>,
    paste_offset_count: usize,
    /// Addon presence for `disable-paste-offset`, used to run its CLEAR/INCREMENT transitions
    /// (`addons/disable-paste-offset/userscript.js:15-22`). `None` = addon not installed.
    paste_offset_addon: Option<bool>,
    // 名前を鍵にし、素材が同じときだけ再利用する。
    views: HashMap<(String, String), (String, View)>,
    awaiting_asset: Option<(CostumeKey, String)>,
    pub(crate) floating: Option<FloatingBitmap>,
    dirty: bool,
    fit_next: bool,
    fit_conversion_bounds: Option<Rect>,
    capture_state: Option<(bool, Mode)>,
    pub(crate) capture_picker: Option<ColorField>,
    pub(crate) font_preview: Option<FontPreview>,
    pub(crate) color_preview: Option<Document>,
    /// Vector Fill tool hover preview: the untouched document echoed by the preview.
    ///
    /// scratch-paint helper/tools/fill-tool.js:95-155 (`updateFillPreview`) recolours the hovered
    /// item live and restores `fillItemOrigColor` when the pointer leaves it; the hover pass runs on
    /// every mouse move without pushing an undo snapshot (only `onUpdateImage` on mouse up, :199).
    /// We mirror that by swapping in a preview document and never calling `record`.
    pub(crate) fill_preview: Option<Document>,
    /// Hovered item, pointer position and paint colour currently being previewed.
    pub(crate) fill_hover: Option<(usize, Point, Paint)>,
    pub(crate) popover_open: bool,
    pub(crate) font_dropdown_active: bool,
    pub(crate) font_dropdown_rect: Option<egui::Rect>,
    pub(crate) open_fonts_modal: bool,
    pub(crate) snap_state: Option<PaintSnapState>,
    pub(crate) snap_guides: Vec<SnapGuide>,
    pub(crate) last_click: Option<(f64, egui::Pos2)>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            addon_settings: None,
            onions: Default::default(),
            addon_defaults: None,
            input_blocked: false,
            document: Document::default(),
            board: ARTBOARD,
            scene: None,
            scene_bounds: vector::SceneBounds::default(),
            drag_scene: None,
            shape_preview: None,
            line_preview_endpoints: None,
            vector_damage: None,
            can_patch_vector: false,
            vector_artwork_bounds: None,
            selection: Selection::None,
            mode: Mode::Select,
            name: String::new(),
            view: View::default(),
            generation: 0,
            texture: None,
            bitmap_dirty: None,
            gesture: None,
            reshape_target: None,
            anchors: Vec::new(),
            text: None,
            next_text_serial: 0,
            fill: Paint::solid(Some(SCRATCH_PURPLE)), // scratch-paint reducers/fill-style.js:7
            fill_mixed: false,
            stroke: Paint::solid(Some(Color32::BLACK)), // scratch-paint reducers/stroke-style.js:7 (DEFAULT_COLOR = '#000000')
            stroke_mixed: false,
            stroke_width: 4.0, // scratch-paint reducers/stroke-width.js:7 (initialState = 4)
            vector_brush: 10.0, // scratch-paint reducers/brush-mode.js:4 (brushSize: 10)
            vector_eraser: 40.0, // scratch-paint reducers/eraser-mode.js:4 (brushSize: 40)
            bitmap_brush: 10.0, // scratch-paint reducers/bit-brush-size.js:8 (initialState = 10)
            bitmap_eraser: 40.0, // scratch-paint reducers/bit-eraser-size.js:4 (initialState = 40)
            dark: None,
            gui_mode: None,
            filled: true,
            font: fonts::FAMILIES[0].into(),
            project_fonts: fonts::ProjectFonts::default(),
            eyedropper: None,
            stage_rect: None,
            pick_stage_enabled: false,
            stage_loupe: None,
            eyedropper_pressed_in_stage: false,
            error: None,
            active: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            external_history: false,
            external_can_undo: false,
            external_can_redo: false,
            history_request: None,
            clipboard: None,
            paste_offset_count: 0,
            paste_offset_addon: None,
            views: HashMap::new(),
            awaiting_asset: None,
            floating: None,
            dirty: false,
            fit_next: false,
            fit_conversion_bounds: None,
            capture_state: None,
            capture_picker: None,
            font_preview: None,
            color_preview: None,
            fill_preview: None,
            fill_hover: None,
            popover_open: false,
            font_dropdown_active: false,
            font_dropdown_rect: None,
            open_fonts_modal: false,
            snap_state: None,
            snap_guides: Vec::new(),
            last_click: None,
        }
    }
}

impl Editor {
    /// True while the paint eyedropper is active (used by `rw-app` to guard Stage clicks).
    pub fn is_eyedropper_active(&self) -> bool {
        self.eyedropper.is_some()
    }

    /// Consume a request from the Paint font dropdown to open `tw-fonts-modal`.
    pub fn take_open_fonts_modal(&mut self) -> bool {
        std::mem::take(&mut self.open_fonts_modal)
    }

    /// Clean up all transient edit state and flush pending costume updates when leaving Costumes tab.
    pub fn hide(&mut self, runtime: &mut dyn Runtime) {
        self.cancel_font_preview();
        self.commit_style();
        self.commit_text();
        self.commit_floating();
        self.clear_fill_preview();
        if let Some(gesture) = self.gesture.take() {
            self.document = gesture.original;
            self.invalidate();
        }
        self.eyedropper = None;
        self.stage_loupe = None;
        self.eyedropper_pressed_in_stage = false;
        self.snap_guides.clear();
        self.popover_open = false;
        self.font_dropdown_active = false;
        self.flush(runtime);
    }

    /// Select the costume format, tool, and optional color picker for a capture.
    pub fn test_state(&mut self, name: &str) {
        self.capture_state = None;
        self.capture_picker = None;
        let Some(value) = name.strip_prefix("costumes-") else {
            return;
        };
        let (format, tool) = value.split_once('-').unwrap_or((value, ""));
        let bitmap = format == "bitmap";
        let mode = match tool {
            "reshape" => Mode::Reshape,
            "brush" => Mode::Brush,
            "eraser" => Mode::Eraser,
            "fill" => Mode::Fill,
            "text" => Mode::Text,
            "line" => Mode::Line,
            "circle" => Mode::Oval,
            "rectangle" => Mode::Rectangle,
            _ => Mode::Select,
        };
        self.capture_picker = match tool {
            "fill-picker" => Some(ColorField::Fill),
            "outline-picker" => Some(ColorField::Stroke),
            _ => None,
        };
        self.capture_state = Some((bitmap, mode));
    }

    /// The selected costume is decoded and the requested tool is active.
    pub fn test_ready(&self) -> bool {
        self.active.as_ref().is_some_and(|active| {
            // The format switch uploads the converted costume (`flush`); wait for the VM's
            // targetsUpdate (scratch-vm virtual-machine.js:1273,1285) so the capture shows the
            // png costume, its pixelated skin and the project-changed menu bar entry
            // (virtual-machine.js:1729-1731).
            active.loaded && active.pending_updates.is_empty()
        }) && self.capture_state.is_none()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        state: &mut AppState,
        runtime: &mut dyn Runtime,
        theme: &Theme,
    ) {
        self.show_for_costume(ui, state, runtime, theme, None);
    }

    /// Draw the costume selected in the asset pane, defaulting to the target's current costume.
    pub fn show_for_costume(
        &mut self,
        ui: &mut Ui,
        state: &AppState,
        runtime: &mut dyn Runtime,
        theme: &Theme,
        selected_index: Option<usize>,
    ) {
        self.show_with_addons(ui, state, runtime, theme, selected_index, None);
    }

    pub fn show_with_addons(
        &mut self,
        ui: &mut Ui,
        state: &AppState,
        runtime: &mut dyn Runtime,
        theme: &Theme,
        selected_index: Option<usize>,
        mut addons: Option<&mut rw_addons::Addons>,
    ) {
        self.addon_settings = rw_addons::Addons::settings_for(ui.ctx());
        self.input_blocked = state.modals.blocks_input() || state.fullscreen;
        self.stage_rect = state
            .stage_rect
            .map(|[l, t, w, h]| egui::Rect::from_min_size(egui::pos2(l, t), egui::vec2(w, h)));
        self.pick_stage_enabled = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("pick-colors-from-stage"));
        // `disable-paste-offset` presence: `None` = addon not installed, `Some(bool)` = installed,
        // enabled or (dynamically) disabled (`addons/disable-paste-offset/userscript.js:15-22`).
        self.sync_paste_offset_addon(
            self.addon_settings
                .as_deref()
                .map(|s| s.enabled("disable-paste-offset")),
        );
        self.stage_loupe = None;
        self.popover_open = false;
        self.font_dropdown_active = false;
        self.font_dropdown_rect = None;
        let costume = state.editing().and_then(|target| {
            let index = selected_index
                .unwrap_or(target.current_costume)
                .min(target.costumes.len().saturating_sub(1));
            target
                .costumes
                .get(index)
                .map(|costume| (target.id.as_str(), index, costume))
        });
        let stage = state.custom_stage_size;
        let board = Rect::new(
            0.0,
            0.0,
            f64::from(stage.width.clamp(1.0, 2048.0).round()) * 2.0,
            f64::from(stage.height.clamp(1.0, 2048.0).round()) * 2.0,
        );
        if board != self.board {
            self.resize_board(board);
        }
        let costume_changed = self.sync(costume, runtime);
        if self.active.as_ref().is_some_and(|active| active.loaded)
            && let Some((bitmap, mode)) = self.capture_state.take()
        {
            if self.document.is_bitmap() != bitmap {
                self.fit_conversion_bounds = self.artwork_bounds();
                // scratch-paint containers/paint-editor.jsx:143 converts the costume on the
                // format change and calls onUpdateImage, so the project really switches format:
                // scratch-gui containers/paint-editor-wrapper.jsx:48-63 pushes the raster to the
                // VM (`vm.updateBitmap`, bitmapResolution 2) and scratch-vm
                // virtual-machine.js:1242-1290 rewrites `costume.dataFormat` to png and emits
                // targetsUpdate (virtual-machine.js:1285 -> 1729-1731 PROJECT_CHANGED). Keep the
                // document dirty so `flush` performs the same update here.
                self.action(Action::Convert);
            }
            self.mode = mode;
        }
        let defaults = self
            .addon_settings
            .as_deref()
            .and_then(rw_addons::SettingsStore::paint_defaults);
        if let Some(defaults) = defaults {
            // `userscript.js:148-152` applies the settings once on load; with `persistence` on,
            // later changes come from the user's own colour picks (`commit_style`), and with it off
            // only a costume switch re-applies the configured defaults. A settings edit also
            // replaces the stored defaults.
            let settings_changed = self.addon_defaults.is_some_and(|current| {
                current.fill != defaults.fill
                    || current.stroke != defaults.stroke
                    || current.stroke_width != defaults.stroke_width
                    || current.persist_last_colors != defaults.persist_last_colors
            });
            let first_load = self.addon_defaults.is_none();
            if first_load || settings_changed || (!defaults.persist_last_colors && costume_changed)
            {
                self.fill = Paint::solid((defaults.fill.a() > 0).then_some(defaults.fill));
                self.stroke = Paint::solid((defaults.stroke.a() > 0).then_some(defaults.stroke));
                self.stroke_width = f64::from(defaults.stroke_width).clamp(0.0, 100.0);
            }
        }
        self.addon_defaults = defaults;

        // Stage eyedropper (`pick-colors-from-stage`): normal click + live Stage loupe.
        //
        // `addons/pick-colors-from-stage/userscript.js:6-42`: a Stage capture only starts for a
        // *user-initiated* `ACTIVATE_COLOR_PICKER`, and the paint/Stage pickers stay paired — a
        // paint selection or cancellation ends Stage sampling. `self.eyedropper` *is* the paint
        // picker state, so a live addon disable must also stop Stage sampling and clear the
        // picking cursor (`userscript.js:56-62`: a disable removes `sa-stage-color-picker-picking`
        // and cancels the scratch-gui picker).
        let addon_disabled = addons.is_some() && !self.pick_stage_enabled;
        if addon_disabled {
            self.eyedropper = None;
            self.stage_loupe = None;
        }
        if let Some((field, stop)) = self.eyedropper
            && self.pick_stage_enabled
            && let Some(stage_rect) = self.stage_rect
        {
            let (pointer, pressed, released) = ui.input(|input| {
                (
                    input.pointer.interact_pos(),
                    input.pointer.primary_pressed(),
                    input.pointer.primary_released(),
                )
            });
            if let Some(pointer) = pointer
                && stage_rect.contains(pointer)
            {
                if let Some(patch) = addons
                    .as_ref()
                    .and_then(|a| a.stage_color_patch(stage_rect, pointer, 20))
                {
                    self.stage_loupe = Some((pointer, patch));
                }
                if pressed {
                    self.eyedropper_pressed_in_stage = true;
                }
                if released {
                    self.eyedropper_pressed_in_stage = false;
                    if let Some(color) = addons
                        .as_ref()
                        .and_then(|addons| addons.pick_stage_color(stage_rect, pointer))
                    {
                        self.eyedropper = None;
                        self.stage_loupe = None;
                        self.apply_sample(field, stop, color);
                    }
                }
            } else if released {
                self.eyedropper_pressed_in_stage = false;
            }
        } else {
            self.eyedropper_pressed_in_stage = false;
        }

        let mut paint_addons = addons.as_mut().map(|addons| addons.paint());
        self.snap_state = match &mut paint_addons {
            Some((settings, tools)) => tools.snap_active(settings),
            None => None,
        };
        let layers = match (&mut paint_addons, costume, state.editing()) {
            (Some((settings, tools)), Some((_, index, _)), Some(target)) => {
                tools.onion_layers(settings, index, target.costumes.len())
            }
            _ => Vec::new(),
        };
        self.onions.update(state.editing(), layers, runtime);
        // scratch-paint containers/paint-editor.jsx:122-124 resets the local
        // canvas override when the theme from the GUI changes.
        if self.gui_mode != Some(theme.mode) {
            self.dark = None;
            self.gui_mode = Some(theme.mode);
        }
        toolbar::show(self, ui, theme, paint_addons);
        let folders_enabled = self
            .addon_settings
            .as_deref()
            .is_some_and(|settings| settings.enabled("folders"));
        if let Some(active) = &mut self.active
            && active.loaded
            && self.name != active.last_name
            && (ui.memory(|memory| memory.focused()) != Some(toolbar::name_id())
                || ui.input(|input| input.key_pressed(egui::Key::Enter)))
        {
            if self.name.trim().is_empty() {
                self.name.clone_from(&active.last_name);
            } else {
                let existing_folder = folders_enabled
                    .then(|| rw_addons::folders::split_name(&active.full_name).0)
                    .flatten();
                let next_full = if folders_enabled
                    && rw_addons::folders::split_name(&self.name).0.is_none()
                    && existing_folder.is_some()
                {
                    rw_addons::folders::set_folder_of_name(&self.name, existing_folder)
                } else {
                    self.name.clone()
                };
                raw(
                    runtime,
                    "renameCostume",
                    json!([active.key.index, next_full, active.key.target]),
                );
                active.full_name = next_full;
                let displayed = if folders_enabled {
                    rw_addons::folders::split_name(&active.full_name)
                        .1
                        .to_owned()
                } else {
                    active.full_name.clone()
                };
                self.name.clone_from(&displayed);
                active.last_name = displayed;
            }
        }
        self.flush(runtime);
    }

    pub(crate) fn stage_pick_rect(&self) -> Option<egui::Rect> {
        self.pick_stage_enabled.then_some(self.stage_rect).flatten()
    }

    /// Handle the costume asset reply outside the egui frame.
    pub fn on_event(&mut self, event: &Event) {
        self.onions.on_event(event);
        match event {
            Event::CostumeFontsChanged { fonts } => {
                self.project_fonts = crate::fonts::ProjectFonts::new(fonts);
                if !crate::fonts::is_builtin(&self.font)
                    && !self
                        .project_fonts
                        .options
                        .iter()
                        .any(|(_, family)| family == &self.font)
                {
                    self.font = crate::fonts::FAMILIES[0].into();
                }
                self.invalidate();
            }
            Event::ProjectLoaded => {
                self.active = None;
                self.awaiting_asset = None;
                self.views.clear();
                self.reset_active_document(None);
            }
            Event::TargetsUpdate { targets, .. } => {
                if let Some(active) = &mut self.active {
                    let updated = targets
                        .iter()
                        .find(|target| target.id == active.key.target)
                        .and_then(|target| target.costumes.get(active.key.index));
                    if let Some(costume) = updated
                        && costume.asset_id != active.key.asset_id
                        && let Some(index) = active
                            .pending_updates
                            .iter()
                            .position(|expected| expected.matches(costume))
                    {
                        active.key.asset_id.clone_from(&costume.asset_id);
                        active.pending_updates.drain(..=index);
                    }
                }
            }
            Event::CostumeAsset {
                target,
                index,
                asset_id,
                data_url,
            } => {
                let key = CostumeKey {
                    target: target.clone(),
                    index: *index,
                    asset_id: asset_id.clone(),
                };
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| key == active.key && !active.loaded)
                {
                    self.awaiting_asset = Some((key, data_url.clone()));
                }
            }
            _ => {}
        }
    }

    fn resize_board(&mut self, board: Rect) {
        self.commit_text();
        self.commit_floating();
        if let Some(gesture) = self.gesture.take() {
            self.document = gesture.original;
        }
        self.clear_selection();
        self.anchors.clear();
        self.reshape_target = None;
        let offset = board.center() - self.board.center();
        let shift = Affine::translate(offset);
        let resize_doc = |document: &mut Document| match document {
            Document::Vector(vector) => {
                vector.board = board;
                for item in &mut vector.items {
                    item.transform = shift * item.transform;
                }
            }
            Document::Bitmap(bitmap) => {
                let mut resized = Bitmap::new(board);
                resized.place(bitmap.pixels(), shift);
                *bitmap = resized;
            }
        };
        resize_doc(&mut self.document);
        for document in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            resize_doc(Arc::make_mut(document));
        }
        self.view.center += offset;
        for stored in self.views.values_mut() {
            stored.1.center += offset;
        }
        self.board = board;
        self.invalidate();
    }

    fn reset_active_document(&mut self, view: Option<View>) {
        self.reset_document(
            Document::Vector(Vector::new(self.board)),
            view.unwrap_or(View {
                center: self.board.center(),
                ..View::default()
            }),
        );
    }

    fn sync(&mut self, meta: Option<(&str, usize, &Costume)>, runtime: &mut dyn Runtime) -> bool {
        let Some((target, index, costume)) = meta else {
            let had_active = self.active.take().is_some();
            if had_active {
                self.reset_active_document(None);
                self.name.clear();
            }
            return had_active;
        };
        let folders_enabled = self
            .addon_settings
            .as_deref()
            .is_some_and(|settings| settings.enabled("folders"));
        let display_name = if folders_enabled {
            rw_addons::folders::split_name(&costume.name).1
        } else {
            costume.name.as_str()
        };
        let target_or_index_changed = self
            .active
            .as_ref()
            .is_none_or(|active| active.key.target != target || active.key.index != index);
        let changed = target_or_index_changed
            || self
                .active
                .as_ref()
                .is_none_or(|active| active.key.asset_id != costume.asset_id);
        if changed {
            self.cancel_font_preview();
            self.commit_style();
            self.commit_text();
            self.commit_floating();
            self.clear_fill_preview();
            self.flush(runtime);
            // scratch-paint containers/paper-canvas.jsx:87-90 only saves an initialized view.
            if let Some(active) = &self.active
                && !self.fit_next
            {
                self.views.insert(
                    (active.key.target.clone(), active.full_name.clone()),
                    (active.key.asset_id.clone(), self.view),
                );
            }
            let remembered = self
                .views
                .get(&(target.to_owned(), costume.name.clone()))
                .and_then(|stored| (stored.0 == costume.asset_id).then_some(stored.1));
            self.reset_active_document(remembered);
            self.fit_next = remembered.is_none();
            self.name = display_name.to_owned();
            self.active = Some(ActiveCostume {
                key: CostumeKey {
                    target: target.into(),
                    index,
                    asset_id: costume.asset_id.clone(),
                },
                loaded: false,
                full_name: costume.name.clone(),
                last_name: display_name.to_owned(),
                pending_updates: VecDeque::new(),
            });
            runtime.send(Command::GetCostumeAsset {
                target: target.into(),
                index,
            });
        }
        if let Some(active) = &mut self.active
            && self.name == active.last_name
            && (active.full_name != costume.name || active.last_name != display_name)
        {
            self.name = display_name.to_owned();
            active.full_name.clone_from(&costume.name);
            active.last_name = display_name.to_owned();
        }
        if let Some((received, data_url)) = self.awaiting_asset.take()
            && received.target == target
            && received.index == index
            && received.asset_id == costume.asset_id
        {
            let center = Point::new(costume.rotation_center_x, costume.rotation_center_y);
            let result = bitmap::decode_data_url(&data_url).and_then(|bytes| {
                if costume.data_format.eq_ignore_ascii_case("svg") {
                    let svg = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
                    Vector::import_with_fonts(svg, center, self.board, &self.project_fonts)
                        .map(|(vector, tree)| (Document::Vector(vector), Some(tree)))
                } else {
                    Bitmap::import(&bytes, center, costume.bitmap_resolution, self.board)
                        .map(|bitmap| (Document::Bitmap(bitmap), None))
                }
            });
            // Always clear transient state referencing item indices before replacing `self.document`!
            self.clear_selection();
            self.anchors.clear();
            self.reshape_target = None;
            self.text = None;
            self.gesture = None;
            self.drag_scene = None;
            self.font_preview = None;
            self.color_preview = None;
            self.fill_preview = None;
            self.fill_hover = None;
            self.snap_guides.clear();
            match result {
                Ok((document, prebuilt_tree)) => {
                    self.document = document;
                    if self.mode == Mode::Reshape && self.document.is_bitmap() {
                        self.mode = Mode::Select;
                    }
                    self.error = None;
                    if let Some(tree) = prebuilt_tree {
                        self.generation = self.generation.wrapping_add(1);
                        self.bitmap_dirty = None;
                        self.shape_preview = None;
                        self.line_preview_endpoints = None;
                        self.vector_damage = None;
                        self.install_scene(Some(Arc::new(tree)));
                    } else {
                        self.invalidate();
                    }
                    if let Some(active) = &mut self.active {
                        active.loaded = true;
                    }
                }
                Err(error) => {
                    self.document = Document::Vector(Vector::new(self.board));
                    self.error = Some(error);
                    self.invalidate();
                    if let Some(active) = &mut self.active {
                        active.loaded = true;
                    }
                }
            }
        }
        target_or_index_changed
    }

    fn reset_document(&mut self, document: Document, view: View) {
        self.document = document;
        self.view = view;
        self.clear_selection();
        self.anchors.clear();
        self.reshape_target = None;
        self.gesture = None;
        self.drag_scene = None;
        self.text = None;
        self.font_preview = None;
        self.color_preview = None;
        self.fill_preview = None;
        self.fill_hover = None;
        self.snap_guides.clear();
        self.error = None;
        self.eyedropper = None;
        self.stage_loupe = None;
        self.eyedropper_pressed_in_stage = false;
        self.paste_offset_count = 0;
        self.undo.clear();
        self.redo.clear();
        self.dirty = false;
        self.fit_next = false;
        self.fit_conversion_bounds = None;
        self.invalidate();
    }

    pub(crate) fn clear_selection(&mut self) {
        self.selection = Selection::None;
        self.floating = None;
        self.fill_mixed = false;
        self.stroke_mixed = false;
    }

    /// Commit any live floating bitmap selection/shape/text onto `self.document` and clear selection.
    pub(crate) fn commit_floating(&mut self) {
        if self.floating.take().is_some() {
            self.selection = Selection::None;
            self.fill_mixed = false;
            self.stroke_mixed = false;
        }
    }

    /// True only when selection is a single editable vector `<text>` or a floating Bitmap Text.
    pub(crate) fn has_text_selection(&self) -> bool {
        match &self.selection {
            Selection::Vector(items) => items.len() == 1 && self.is_editable_text(items[0]),
            Selection::Bitmap(_) => matches!(
                self.floating,
                Some(FloatingBitmap {
                    kind: FloatingKind::Text { .. },
                    ..
                })
            ),
            Selection::None => false,
        }
    }

    fn refresh_styles(&mut self, previous: &Selection) {
        if &self.selection == previous {
            return;
        }
        if self.selection.is_empty() {
            self.fill_mixed = false;
            self.stroke_mixed = false;
            return;
        }
        let style = self
            .scene
            .as_deref()
            .and_then(|scene| vector::selection_style(scene, self.selection.items()));
        self.fill_mixed = style.is_some_and(|style| style.fill.is_none());
        self.stroke_mixed = style.is_some_and(|style| style.stroke.is_none());
        if let Some(style) = style {
            if let Some(fill) = style.fill {
                self.fill = fill;
            }
            if let Some(stroke) = style.stroke {
                self.stroke = stroke;
            }
            if let Some(width) = style.width {
                self.stroke_width = width;
            }
        }
    }

    /// アプリ側で戻す/やり直しをしたあと、編集途中の内容を捨てて素材を読み直す。
    pub(crate) fn reload_active(&mut self) {
        self.active = None;
        self.awaiting_asset = None;
        self.reset_active_document(None);
    }

    pub(crate) fn set_external_history(&mut self, can_undo: bool, can_redo: bool) {
        self.external_history = true;
        self.external_can_undo = can_undo;
        self.external_can_redo = can_redo;
    }

    /// 外部履歴へ渡す戻す/やり直しの要求。`false` が戻す、`true` がやり直す。
    pub(crate) fn take_history_request(&mut self) -> Option<bool> {
        self.history_request.take()
    }

    pub(crate) fn ready(&self) -> bool {
        self.active.as_ref().is_none_or(|active| active.loaded)
    }

    fn flush(&mut self, runtime: &mut dyn Runtime) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        // Never export a hover preview: it is a transient overlay, not a costume edit.
        self.clear_fill_preview();
        let Some(active) = &mut self.active else {
            return;
        };
        let target = &active.key.target;
        let index = active.key.index;
        let (center, bitmap) = match &self.document {
            Document::Vector(vector) => {
                let (svg, center) = vector.export(self.scene.as_deref());
                raw(
                    runtime,
                    "updateSvg",
                    json!([index, svg, center.x, center.y, target]),
                );
                (center, false)
            }
            Document::Bitmap(bitmap) => match bitmap.export() {
                Ok((data_url, center, _)) => {
                    raw(
                        runtime,
                        "updateBitmap",
                        json!([index, data_url, center.x, center.y, 2, target]),
                    );
                    (center, true)
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            },
        };
        active
            .pending_updates
            .push_back(ExpectedUpdate { center, bitmap });
    }

    pub(crate) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.bitmap_dirty = None;
        self.drag_scene = None;
        self.shape_preview = None;
        self.line_preview_endpoints = None;
        self.vector_damage = None;
        self.rebuild_scene();
    }

    fn install_scene(&mut self, scene: Option<Scene>) {
        self.scene = scene;
        match (&self.document, self.scene.as_deref()) {
            (Document::Vector(vector), Some(tree)) => {
                self.scene_bounds = vector::compute_scene_bounds(tree, vector.items.len());
                self.vector_artwork_bounds = self.scene_bounds.artwork;
                self.can_patch_vector =
                    vector.has_independent_items() && self.scene_bounds.supports_partial;
            }
            _ => {
                self.scene_bounds = vector::SceneBounds::default();
                self.vector_artwork_bounds = None;
                self.can_patch_vector = false;
            }
        }
    }

    fn rebuild_scene(&mut self) {
        let scene = match &self.document {
            Document::Vector(vector) => match vector.tree_with_fonts(&self.project_fonts) {
                Ok(tree) => Some(Arc::new(tree)),
                Err(error) => {
                    self.error = Some(error);
                    None
                }
            },
            Document::Bitmap(_) => None,
        };
        self.install_scene(scene);
    }

    fn set_shape_preview(&mut self, preview: Option<Vector>) {
        let before = self
            .shape_preview
            .as_deref()
            .and_then(vector::artwork_bounds);
        self.shape_preview = preview
            .and_then(|layer| layer.tree_with_fonts(&self.project_fonts).ok())
            .map(Arc::new);
        let after = self
            .shape_preview
            .as_deref()
            .and_then(vector::artwork_bounds);
        self.add_vector_damage(before, after);
    }

    fn add_vector_damage(&mut self, before: Option<Rect>, after: Option<Rect>) {
        if let Some(bounds) = vector::union_bounds(before.into_iter().chain(after)) {
            let damage = self.vector_damage.get_or_insert(ArtworkDamage {
                from_generation: self.generation,
                bounds,
            });
            damage.bounds = damage.bounds.union(bounds);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    fn invalidate_vector_items(&mut self, indices: &[usize]) {
        let before = vector::union_bounds(
            indices
                .iter()
                .filter_map(|&i| self.scene_bounds.visual.get(i).copied().flatten()),
        );
        let was_patchable = self.can_patch_vector;
        self.drag_scene = None;
        self.rebuild_scene();
        let after = vector::union_bounds(
            indices
                .iter()
                .filter_map(|&i| self.scene_bounds.visual.get(i).copied().flatten()),
        );
        if was_patchable && self.can_patch_vector {
            self.add_vector_damage(before, after);
        } else {
            self.vector_damage = None;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    fn init_drag_scene(&mut self, original: &Vector, active_indices: &[usize]) -> bool {
        if !self.can_patch_vector || active_indices.is_empty() || original.items.is_empty() {
            return false;
        }
        let mut active_mask = vec![false; original.items.len()];
        let mut sorted_active = Vec::with_capacity(active_indices.len());
        for &idx in active_indices {
            if idx < active_mask.len() && !active_mask[idx] {
                active_mask[idx] = true;
                sorted_active.push(idx);
            }
        }
        if sorted_active.is_empty() {
            return false;
        }
        sorted_active.sort_unstable();

        // Partition items into minimal alternating static/active runs in exact z-order.
        let mut layers = Vec::new();
        let mut active_layer_indices = Vec::new();
        let mut active_item_groups = Vec::new();
        let mut run_indices = Vec::new();
        let mut run_is_active = active_mask[0];
        let mut static_bounds = Vec::new();
        for (i, &is_active) in active_mask.iter().enumerate() {
            if is_active != run_is_active && !run_indices.is_empty() {
                let Ok(tree) = original.tree_for_indices(&run_indices, &self.project_fonts, false)
                else {
                    return false;
                };
                if run_is_active {
                    active_layer_indices.push(layers.len());
                    active_item_groups.push(std::mem::take(&mut run_indices));
                    layers.push(DragLayer::Active {
                        tree: Arc::new(tree),
                        delta: Vec2::ZERO,
                    });
                } else {
                    layers.push(DragLayer::Static(Arc::new(tree)));
                    run_indices.clear();
                }
                run_is_active = is_active;
            }
            if !is_active && let Some(rect) = self.scene_bounds.visual.get(i).copied().flatten() {
                static_bounds.push(rect);
            }
            run_indices.push(i);
        }
        if !run_indices.is_empty() {
            let Ok(tree) = original.tree_for_indices(&run_indices, &self.project_fonts, false)
            else {
                return false;
            };
            if run_is_active {
                active_layer_indices.push(layers.len());
                active_item_groups.push(run_indices);
                layers.push(DragLayer::Active {
                    tree: Arc::new(tree),
                    delta: Vec2::ZERO,
                });
            } else {
                layers.push(DragLayer::Static(Arc::new(tree)));
            }
        }

        let orig_item_visual: Vec<(usize, Option<Rect>)> = sorted_active
            .iter()
            .map(|&i| (i, self.scene_bounds.visual.get(i).copied().flatten()))
            .collect();
        let orig_item_geometry: Vec<(usize, Option<Rect>)> = sorted_active
            .iter()
            .map(|&i| (i, self.scene_bounds.geometry.get(i).copied().flatten()))
            .collect();
        let active_bounds =
            vector::union_bounds(orig_item_visual.iter().filter_map(|(_, rect)| *rect));
        let static_bounds = vector::union_bounds(static_bounds.into_iter());
        self.drag_scene = Some(DragScene {
            textures: (0..layers.len()).map(|_| None).collect(),
            layers,
            active_layer_indices,
            active_item_groups,
            active_bounds,
            static_bounds,
            orig_item_visual,
            orig_item_geometry,
            supports_partial: self.scene_bounds.supports_partial,
        });
        true
    }

    fn update_drag_scene_translation(&mut self, delta: Vec2) -> bool {
        let Some(drag) = &mut self.drag_scene else {
            return false;
        };
        let before = drag.active_bounds;
        for &layer_idx in &drag.active_layer_indices {
            if let DragLayer::Active { delta: d, .. } = &mut drag.layers[layer_idx] {
                *d = delta;
            }
        }
        let mut next_active = Vec::with_capacity(drag.orig_item_visual.len());
        for &(idx, rect) in &drag.orig_item_visual {
            let shifted = rect.map(|r| r + delta);
            if let Some(slot) = self.scene_bounds.visual.get_mut(idx) {
                *slot = shifted;
            }
            if let Some(r) = shifted {
                next_active.push(r);
            }
        }
        for &(idx, rect) in &drag.orig_item_geometry {
            if let Some(slot) = self.scene_bounds.geometry.get_mut(idx) {
                *slot = rect.map(|r| r + delta);
            }
        }
        let after = vector::union_bounds(next_active.into_iter());
        drag.active_bounds = after;
        self.add_vector_damage(before, after);
        true
    }

    fn update_drag_scene_rebuild_active(&mut self) -> bool {
        let Document::Vector(vector) = &self.document else {
            return false;
        };
        let Some(mut drag) = self.drag_scene.take() else {
            return false;
        };
        let before = drag.active_bounds;
        let mut next_active = Vec::new();
        for (&layer_idx, group) in drag
            .active_layer_indices
            .iter()
            .zip(drag.active_item_groups.iter())
        {
            let Ok(tree) = vector.tree_for_indices(group, &self.project_fonts, false) else {
                self.drag_scene = None;
                return false;
            };
            let partial = vector::compute_scene_bounds(&tree, vector.items.len());
            for &idx in group {
                if let Some(slot) = self.scene_bounds.visual.get_mut(idx) {
                    *slot = partial.visual.get(idx).copied().flatten();
                    if let Some(r) = *slot {
                        next_active.push(r);
                    }
                }
                if let Some(slot) = self.scene_bounds.geometry.get_mut(idx) {
                    *slot = partial.geometry.get(idx).copied().flatten();
                }
            }
            drag.textures[layer_idx] = None;
            drag.layers[layer_idx] = DragLayer::Active {
                tree: Arc::new(tree),
                delta: Vec2::ZERO,
            };
        }
        let after = vector::union_bounds(next_active.into_iter());
        drag.active_bounds = after;
        self.drag_scene = Some(drag);
        self.add_vector_damage(before, after);
        true
    }

    /// Increment generation with a tight dirty rect for `set_partial` Bitmap GPU uploads.
    pub(crate) fn invalidate_bitmap_rect(&mut self, rect: Rect) {
        let damage = self.bitmap_dirty.get_or_insert(ArtworkDamage {
            from_generation: self.generation,
            bounds: rect,
        });
        damage.bounds = damage.bounds.union(rect);
        self.generation = self.generation.wrapping_add(1);
    }

    fn record(&mut self, before: Document) {
        if before == self.document {
            return;
        }
        // アプリ側の履歴に出すときは、ここに画像の複製を残さない。
        if self.external_history {
            self.dirty = true;
            return;
        }
        if let Some(entry) = &mut self.text {
            entry
                .history_before_edit
                .get_or_insert_with(|| (self.undo.clone(), self.redo.clone()));
            entry.last_typed_at = None;
        }
        if self.undo.len() == 40 {
            self.undo.pop_front();
        }
        self.undo.push_back(Arc::new(before));
        self.redo.clear();
        self.dirty = true;
    }

    fn sync_floating_style(&mut self) {
        let Some(floating) = &mut self.floating else {
            return;
        };
        let changed = match &mut floating.kind {
            FloatingKind::Shape {
                filled,
                thickness,
                paint,
                ..
            } => {
                let mut ch = false;
                if *filled != self.filled {
                    *filled = self.filled;
                    ch = true;
                }
                if (*thickness - self.bitmap_brush).abs() > 1e-6 {
                    *thickness = self.bitmap_brush;
                    ch = true;
                }
                if *paint != self.fill {
                    *paint = self.fill;
                    ch = true;
                }
                ch
            }
            FloatingKind::Text { font, paint, .. } => {
                let mut ch = false;
                if *font != self.font {
                    *font = self.font.clone();
                    ch = true;
                }
                if *paint != self.fill {
                    *paint = self.fill;
                    ch = true;
                }
                ch
            }
            FloatingKind::Pixels => false,
        };
        if changed
            && floating.rerender(self.board, &self.project_fonts)
            && let Document::Bitmap(bitmap) = &mut self.document
        {
            let previous = match self.selection {
                Selection::Bitmap(rect) => Some(rect),
                _ => None,
            };
            let rect = floating.compose(bitmap);
            self.selection = Selection::Bitmap(rect);
            let dirty = previous.map_or(rect, |old| old.union(rect));
            self.invalidate_bitmap_rect(dirty);
        }
    }

    /// Live-update color/gradient without pushing undo or exporting SVG (used while dragging HSB sliders).
    pub(crate) fn preview_style(&mut self, field: ColorField, paint: Paint) {
        self.clear_fill_preview();
        let old = match field {
            ColorField::Fill => self.fill,
            ColorField::Stroke => self.stroke,
        };
        let mixed = match field {
            ColorField::Fill => &mut self.fill_mixed,
            ColorField::Stroke => &mut self.stroke_mixed,
        };
        if old == paint && !*mixed {
            return;
        }
        if self.color_preview.is_none() {
            self.color_preview = Some(self.document.clone());
        }
        match field {
            ColorField::Fill => self.fill = paint,
            ColorField::Stroke => self.stroke = paint,
        }
        *mixed = false;

        // Outline No-Fill <-> stroke_width 0/1 sync (matches color-indicator.jsx:44-66).
        let mut synced_width: Option<f64> = None;
        if field == ColorField::Stroke {
            let old_none = old.is_transparent();
            let new_none = paint.is_transparent();
            if !old_none && new_none {
                self.stroke_width = 0.0;
                synced_width = Some(0.0);
            } else if (old_none || self.stroke_width <= 0.0) && !new_none {
                self.stroke_width = 1.0;
                synced_width = Some(1.0);
            }
        }

        if let Document::Vector(vector) = &mut self.document
            && !self.selection.is_empty()
        {
            let property = if field == ColorField::Fill {
                "fill"
            } else {
                "stroke"
            };
            vector.apply_paint_preview(self.selection.items(), property, paint);
            if let Some(w) = synced_width {
                vector.set_outline_width(self.selection.items(), w);
            }
            let selected = self.selection.items().to_vec();
            self.invalidate_vector_items(&selected);
        } else if self.document.is_bitmap() && field == ColorField::Fill {
            self.sync_floating_style();
        }
    }

    /// Commit any pending live color/gradient slider drag into 1 undo step and 1 export.
    pub(crate) fn commit_style(&mut self) {
        let Some(before) = self.color_preview.take() else {
            return;
        };
        if let Document::Vector(vector) = &mut self.document {
            vector.prune_unused_resources();
        }
        // `default-costume-editor-color/userscript.js:226-235` persistence: while `persistence` is
        // on every style change becomes the new default, but only when the colour is valid
        // (`isValidColorToPersist`: primary set and not MIXED). A stroke width is persisted
        // whenever it is a number.
        if let Some(defaults) = &mut self.addon_defaults
            && defaults.persist_last_colors
        {
            if rw_addons::paint::is_valid_color_to_persist(self.fill.colors[0], self.fill_mixed)
                && let Some(color) = self.fill.colors[0]
            {
                defaults.fill = color;
            }
            if rw_addons::paint::is_valid_color_to_persist(self.stroke.colors[0], self.stroke_mixed)
                && let Some(color) = self.stroke.colors[0]
            {
                defaults.stroke = color;
            }
            if self.stroke_width.is_finite() {
                defaults.stroke_width = self.stroke_width.clamp(0.0, 100.0) as f32;
            }
        }
        if before != self.document {
            self.invalidate();
            self.record(before);
        }
    }

    /// Discrete color/gradient change (clicks on gradient mode, Swap, Transparent, Eyedropper).
    pub(crate) fn style(&mut self, field: ColorField, paint: Paint) {
        self.preview_style(field, paint);
        self.commit_style();
    }

    pub(crate) fn outline_width(&mut self, width: f64) {
        if !width.is_finite() {
            return;
        }
        // scratch-paint reducers/stroke-width.js (CHANGE_STROKE_WIDTH).
        let width = width.clamp(0.0, MAX_STROKE_WIDTH);
        let before = self.document.clone();
        self.stroke_width = width;
        if let Document::Vector(vector) = &mut self.document {
            vector.set_outline_width(self.selection.items(), width);
            if width > 0.0 && self.stroke.is_transparent() && !self.stroke_mixed {
                self.stroke = Paint::solid(Some(Color32::BLACK));
                vector.apply_paint(self.selection.items(), "stroke", self.stroke);
            }
            if self.document != before {
                self.invalidate();
                self.record(before);
            }
        }
    }

    pub(crate) fn set_bitmap_filled(&mut self, filled: bool) {
        if self.filled == filled {
            return;
        }
        let before = self.document.clone();
        self.filled = filled;
        self.sync_floating_style();
        if before != self.document {
            self.record(before);
        }
    }

    pub(crate) fn set_bitmap_brush_width(&mut self, width: f64) {
        if (self.bitmap_brush - width).abs() < 1e-6 {
            return;
        }
        let before = self.document.clone();
        self.bitmap_brush = width;
        self.sync_floating_style();
        if before != self.document {
            self.record(before);
        }
    }

    /// The scratch-paint mode name used by `TOOL_INFO`
    /// (`addons/default-costume-editor-color/userscript.js:56-100`) — raster modes are prefixed
    /// with `BIT_`.
    fn addon_mode_name(&self) -> &'static str {
        let bitmap = self.document.is_bitmap();
        match self.mode {
            Mode::Select => {
                if bitmap {
                    "BIT_SELECT"
                } else {
                    "SELECT"
                }
            }
            Mode::Reshape => "RESHAPE",
            Mode::Brush => {
                if bitmap {
                    "BIT_BRUSH"
                } else {
                    "BRUSH"
                }
            }
            Mode::Eraser => {
                if bitmap {
                    "BIT_ERASER"
                } else {
                    "ERASER"
                }
            }
            Mode::Fill => {
                if bitmap {
                    "BIT_FILL"
                } else {
                    "FILL"
                }
            }
            Mode::Text => {
                if bitmap {
                    "BIT_TEXT"
                } else {
                    "TEXT"
                }
            }
            Mode::Line => {
                if bitmap {
                    "BIT_LINE"
                } else {
                    "LINE"
                }
            }
            Mode::Oval => {
                if bitmap {
                    "BIT_OVAL"
                } else {
                    "OVAL"
                }
            }
            Mode::Rectangle => {
                if bitmap {
                    "BIT_RECT"
                } else {
                    "RECT"
                }
            }
        }
    }

    /// Apply the persisted `default-costume-editor-color` state on a tool activation.
    ///
    /// Port of `userscript.js:236-285` (`CHANGE_MODE` handler, which runs in a microtask after
    /// scratch-paint's own `validateColorState`). `previous` is the colour state before the mode
    /// change, i.e. redux `detail.prev` in the reference.
    fn apply_tool_defaults(
        &mut self,
        previous: (Option<Color32>, bool),
        previous_stroke: (Option<Color32>, bool),
    ) {
        let Some(defaults) = self.addon_defaults else {
            return;
        };
        let tool = rw_addons::paint::tool_color_defaults(self.addon_mode_name());
        if defaults.persist_last_colors {
            // `applyFillColor()` / `applyStrokeColor()` (userscript.js:139-146) through
            // `ColorStyleReducerWrapper.set` (userscript.js:120-137): the secondary colour and
            // gradient type are only rewritten when the tool supports gradients.
            if tool.resets_fill {
                set_primary(&mut self.fill, Some(defaults.fill), tool.supports_gradient);
                self.fill_mixed = false;
            }
            if tool.resets_stroke {
                self.stroke_width = f64::from(rw_addons::paint::stroke_width_for(
                    defaults.stroke_width,
                    tool.requires_non_zero_stroke_width,
                ));
                set_primary(
                    &mut self.stroke,
                    Some(defaults.stroke),
                    tool.supports_gradient,
                );
                self.stroke_mixed = false;
            }
            return;
        }
        // Non-persistence (`userscript.js:253-284`): only a colour Scratch itself reset to its
        // built-in default is replaced.
        let (prev_fill, prev_fill_mixed) = previous;
        if (prev_fill.is_none() || prev_fill_mixed)
            && self.fill.gradient == Gradient::Solid
            && self.fill.colors[0] == Some(SCRATCH_PURPLE)
        {
            set_primary(&mut self.fill, Some(defaults.fill), tool.supports_gradient);
            self.fill_mixed = false;
        }
        let (prev_stroke, prev_stroke_mixed) = previous_stroke;
        if (prev_stroke.is_none() || prev_stroke_mixed)
            && self.stroke.gradient == Gradient::Solid
            && self.stroke.colors[0] == Some(Color32::BLACK)
        {
            self.stroke_width = f64::from(rw_addons::paint::stroke_width_for(
                defaults.stroke_width,
                true,
            ));
            set_primary(
                &mut self.stroke,
                Some(defaults.stroke),
                tool.supports_gradient,
            );
            self.stroke_mixed = false;
        }
    }

    /// Ensure visible default fill/stroke colors when entering drawing tools (matches scratch-paint
    /// `validateColorState()` in line/brush/rect/oval/text modes).
    fn validate_color_state(&mut self) {
        let default_fill = self
            .addon_defaults
            .map(|d| d.fill)
            .filter(|c| c.a() > 0)
            .unwrap_or(SCRATCH_PURPLE);
        let default_stroke = self
            .addon_defaults
            .map(|d| d.stroke)
            .filter(|c| c.a() > 0)
            .unwrap_or(Color32::BLACK);

        if self.document.is_bitmap() {
            match self.mode {
                Mode::Brush | Mode::Line | Mode::Text => {
                    self.fill.gradient = Gradient::Solid;
                    self.fill.colors[1] = None;
                    if self.fill_mixed || self.fill.colors[0].is_none() {
                        self.fill = Paint::solid(Some(default_fill));
                        self.fill_mixed = false;
                    }
                }
                Mode::Fill | Mode::Rectangle | Mode::Oval
                    if self.fill_mixed || self.fill.is_transparent() =>
                {
                    self.fill = Paint::solid(Some(default_fill));
                    self.fill_mixed = false;
                }
                _ => {}
            }
            return;
        }

        match self.mode {
            Mode::Line => {
                if self.stroke_mixed || self.stroke.is_transparent() {
                    self.stroke = Paint::solid(Some(default_stroke));
                    self.stroke_mixed = false;
                }
                if self.stroke_width <= 0.0 {
                    self.stroke_width = 1.0;
                }
            }
            Mode::Brush => {
                self.fill.gradient = Gradient::Solid;
                self.fill.colors[1] = None;
                if self.fill_mixed || self.fill.colors[0].is_none() {
                    self.fill = Paint::solid(Some(default_fill));
                    self.fill_mixed = false;
                }
            }
            Mode::Rectangle | Mode::Oval => {
                let fill_missing = self.fill_mixed || self.fill.is_transparent();
                let stroke_missing =
                    self.stroke_mixed || self.stroke_width <= 0.0 || self.stroke.is_transparent();
                if fill_missing && stroke_missing {
                    self.fill = Paint::solid(Some(default_fill));
                    self.fill_mixed = false;
                    self.stroke = Paint::solid(None);
                    self.stroke_mixed = false;
                } else if fill_missing {
                    self.fill = Paint::solid(None);
                    self.fill_mixed = false;
                } else if stroke_missing {
                    self.stroke = Paint::solid(None);
                    self.stroke_mixed = false;
                }
            }
            Mode::Text if self.fill_mixed || self.fill.is_transparent() => {
                self.fill = Paint::solid(Some(default_fill));
                self.fill_mixed = false;
            }
            _ => {}
        }
    }

    /// `changeToASelectMode()` from scratch-paint's keyboard shortcuts
    /// (`hocs/keyboard-shortcuts-hoc.jsx:119-127`): bitmap artwork selects, vector artwork keeps
    /// Reshape and otherwise switches to Select.
    pub(crate) fn paste_mode(&mut self) {
        if self.document.is_bitmap() {
            if self.mode != Mode::Select {
                self.set_mode(Mode::Select);
            }
        } else if !matches!(self.mode, Mode::Select | Mode::Reshape) {
            self.set_mode(Mode::Select);
        }
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            // `detail.prev` for `default-costume-editor-color` (`userscript.js:246-284`) is the
            // colour state *before* the switch.
            let previous_fill = (self.fill.colors[0], self.fill_mixed);
            let previous_stroke = (self.stroke.colors[0], self.stroke_mixed);
            self.cancel_font_preview();
            self.commit_style();
            // Switching Text -> Select keeps the just-edited text selected. scratch-paint's text
            // tool commits on deactivate (`helper/tools/text-tool.js:377-408` then :422-432) but
            // only *ends text edit mode*; the item stays `selected` in paper
            // (`endTextEdit`/`endSelect` never run for a mode switch) and SelectTool's constructor
            // re-publishes it with `setSelectedItems()` (helper/selection-tools/select-tool.js:64-66),
            // which is what draws the blue box in TurboWarp.
            // Vector only: scratch-paint activates BitSelectTool without re-publishing a selection
            // (containers/bit-select-mode.jsx:49-58 only calls `boundingBoxTool.setSelectionBounds`),
            // so a bitmap text commit leaves nothing selected.
            let text_mode_target =
                (self.mode == Mode::Text && mode == Mode::Select && !self.document.is_bitmap())
                    .then_some(self.text.as_ref().and_then(|entry| entry.item))
                    .flatten();
            self.commit_text();
            self.commit_floating();
            // scratch-paint helper/tools/fill-tool.js:236-246 (`deactivateTool` restores
            // `fillItemOrigColor` and clears the hover guide) runs as soon as FILL mode stops.
            self.clear_fill_preview();
            let text_mode_kept = text_mode_target.is_some_and(|index| {
                matches!(self.selection.items(), [only] if *only == index)
                    && self.is_editable_text(index)
            });
            let keep_selection = mode == Mode::Eraser && !self.document.is_bitmap();
            let prev_sel = self.selection.items().to_vec();
            self.mode = mode;
            if !keep_selection && !text_mode_kept {
                self.clear_selection();
            }
            self.anchors.clear();
            self.reshape_target = None;
            if mode == Mode::Reshape
                && let Document::Vector(vector) = &self.document
                && prev_sel.len() == 1
                && let Some(leaf) = vector.single_leaf_path(prev_sel[0])
            {
                self.selection = Selection::Vector(prev_sel);
                self.reshape_target = Some(leaf);
            }
            self.validate_color_state();
            self.apply_tool_defaults(previous_fill, previous_stroke);
        }
    }

    pub(crate) fn begin_font_preview(&mut self) {
        if self.font_preview.is_some() {
            return;
        }
        if self.text.is_some() {
            self.font_preview = Some(FontPreview {
                font: self.font.clone(),
                saved_fonts: Vec::new(),
                before_doc: Some(self.document.clone()),
            });
            return;
        }
        let saved_fonts = if let Document::Vector(vector) = &self.document {
            self.selection
                .items()
                .iter()
                .map(|&idx| (idx, vector.items.get(idx).and_then(|item| item.text_font())))
                .collect()
        } else {
            Vec::new()
        };
        self.font_preview = Some(FontPreview {
            font: self.font.clone(),
            saved_fonts,
            before_doc: Some(self.document.clone()),
        });
    }

    pub(crate) fn preview_font(&mut self, font: &str) {
        self.begin_font_preview();
        if self.font == font {
            return;
        }
        self.font = font.to_owned();
        if self.text.is_some() {
            self.preview_text();
            return;
        }
        if let Document::Vector(vector) = &mut self.document
            && !self.selection.items().is_empty()
        {
            vector.apply_property(self.selection.items(), "font-family", font);
            let selected = self.selection.items().to_vec();
            self.invalidate_vector_items(&selected);
        } else if self.document.is_bitmap() {
            self.sync_floating_style();
        }
    }

    pub(crate) fn commit_font(&mut self, font: &str) {
        let saved = self.font_preview.take();
        self.font = font.to_owned();
        if let Some(entry) = &mut self.text {
            entry.focus = true;
            entry.last_typed_at = None;
            let before = saved
                .and_then(|preview| preview.before_doc)
                .unwrap_or_else(|| self.document.clone());
            self.preview_text();
            self.record(before);
            return;
        }
        let before = saved
            .and_then(|s| s.before_doc)
            .unwrap_or_else(|| self.document.clone());
        if let Document::Vector(vector) = &mut self.document
            && !self.selection.items().is_empty()
        {
            vector.apply_property(self.selection.items(), "font-family", font);
            if self.document != before {
                self.invalidate();
                self.record(before);
            }
        } else if self.document.is_bitmap() {
            self.sync_floating_style();
            if self.document != before {
                self.record(before);
            }
        }
    }

    pub(crate) fn cancel_font_preview(&mut self) {
        let Some(preview) = self.font_preview.take() else {
            return;
        };
        self.font = preview.font;
        if self.text.is_some() {
            self.preview_text();
            return;
        }
        if let Document::Vector(vector) = &mut self.document {
            let mut changed = false;
            for (idx, orig_font) in preview.saved_fonts {
                if let Some(orig) = orig_font
                    && idx < vector.items.len()
                {
                    vector.apply_property(&[idx], "font-family", &orig);
                    changed = true;
                }
            }
            if changed {
                self.invalidate();
            }
        } else if self.document.is_bitmap() {
            self.sync_floating_style();
        }
    }

    fn is_empty_artwork(&self) -> bool {
        match &self.document {
            Document::Vector(v) => v.items.is_empty(),
            Document::Bitmap(b) => b.bounds().is_none(),
        }
    }

    fn next_paste_offset(&mut self) -> Vec2 {
        // `disable-paste-offset/userscript.js:3-14` cancels every
        // `scratch-paint/clipboard/SET` and `INCREMENT_PASTE_OFFSET` with
        // `CLEAR_PASTE_OFFSET`, so while the addon is on the stored offset never leaves 0 and a
        // paste must not advance it either. `scratch-paint reducers/clipboard.js:20-32` is the
        // state machine being cleared: SET → 1, INCREMENT → +1, CLEAR → 0.
        let disabled = self.paste_offset_addon == Some(true)
            || self
                .addon_settings
                .as_deref()
                .is_some_and(|s| s.enabled("disable-paste-offset"));
        if disabled {
            self.paste_offset_count = 0;
            return Vec2::ZERO;
        }
        let step = (self.paste_offset_count as f64) * 10.0;
        // scratch-paint hocs/copy-paste-hoc.jsx:83-84,97 (`position += 10 * pasteOffset`).
        self.paste_offset_count += 1;
        Vec2::new(step, step)
    }

    /// Apply the `disable-paste-offset` enable/disable transitions that the addon implements with
    /// Redux dispatches (`addons/disable-paste-offset/userscript.js:15-22`):
    ///
    /// * `disabled` → CLEAR then INCREMENT, i.e. the next paste takes exactly one default 10px
    ///   step (offset 1), not the stale counter from before the toggle.
    /// * `reenabled` and a late enable → CLEAR, i.e. offset 0.
    ///
    /// `enabled` is `None` when the addon is not installed at all.
    fn sync_paste_offset_addon(&mut self, enabled: Option<bool>) {
        if self.paste_offset_addon == enabled {
            return;
        }
        let previous = self.paste_offset_addon;
        self.paste_offset_addon = enabled;
        match (previous, enabled) {
            // Late enable: `if (addon.self.enabledLate) CLEAR_PASTE_OFFSET`.
            (None, Some(true)) | (Some(false), Some(true)) => self.paste_offset_count = 0,
            (Some(true), Some(false)) => self.paste_offset_count = 1,
            _ => {}
        }
    }

    pub(crate) fn can(&self, action: Action) -> bool {
        match action {
            Action::Undo => {
                if self.external_history {
                    self.external_can_undo
                } else {
                    !self.undo.is_empty()
                }
            }
            Action::Redo => {
                if self.external_history {
                    self.external_can_redo
                } else {
                    !self.redo.is_empty()
                }
            }
            Action::Group => self.selection.items().len() > 1,
            Action::Ungroup => match &self.document {
                Document::Vector(vector) => {
                    self.selection.items().iter().any(|&i| vector.is_group(i))
                }
                _ => false,
            },
            Action::Order { forward, .. } => {
                if let Document::Vector(vector) = &self.document {
                    let items = self.selection.items();
                    if items.is_empty() || items.len() > vector.items.len() {
                        return false;
                    }
                    let tail = vector.items.len() - items.len();
                    items.iter().enumerate().any(|(i, &index)| {
                        index < vector.items.len()
                            && if forward {
                                index != tail + i
                            } else {
                                index != i
                            }
                    })
                } else {
                    false
                }
            }
            Action::Copy => {
                self.ready() && (!self.selection.is_empty() || !self.is_empty_artwork())
            }
            Action::Paste => self.ready() && self.clipboard.is_some(),
            Action::Delete => {
                self.ready()
                    && (!self.selection.is_empty()
                        || !self.anchors.is_empty()
                        || !self.is_empty_artwork())
            }
            Action::Flip(_) => self.ready(),
            Action::Curve(_) => !self.anchors.is_empty(),
            Action::Convert => self.ready(),
        }
    }

    pub(crate) fn action(&mut self, action: Action) {
        // Always finalize active text BEFORE checking `can(action)` so empty text removal
        // cannot invalidate selection indices between `can()` and execution!
        self.commit_text();
        self.commit_style();
        self.clear_fill_preview();
        if !self.can(action) {
            return;
        }
        if matches!(action, Action::Undo | Action::Redo) && self.external_history {
            self.history_request = Some(matches!(action, Action::Redo));
            return;
        }
        let before = self.document.clone();
        let previous = self.selection.clone();
        match action {
            Action::Undo | Action::Redo => {
                let (source, dest) = if matches!(action, Action::Undo) {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                if let Some(document) = source.pop_back() {
                    let next = Arc::try_unwrap(document).unwrap_or_else(|arc| (*arc).clone());
                    dest.push_back(Arc::new(std::mem::replace(&mut self.document, next)));
                    self.dirty = true;
                    self.clear_selection();
                    self.anchors.clear();
                    self.reshape_target = None;
                    if self.document.is_bitmap() && self.mode == Mode::Reshape {
                        self.mode = Mode::Select;
                    }
                    self.invalidate();
                }
                return;
            }
            Action::Copy => {
                // `scratch-paint reducers/clipboard.js:20-24`: SET stores `pasteOffset: 1`;
                // `disable-paste-offset` answers SET with CLEAR_PASTE_OFFSET → 0.
                self.paste_offset_count = if self
                    .addon_settings
                    .as_deref()
                    .is_some_and(|s| s.enabled("disable-paste-offset"))
                {
                    0
                } else {
                    1
                };
                match &self.document {
                    Document::Vector(vector) => {
                        let all: Vec<usize>;
                        let indices = if self.selection.is_empty() {
                            all = (0..vector.items.len()).collect();
                            &all[..]
                        } else {
                            self.selection.items()
                        };
                        if !indices.is_empty() {
                            let bounds = self
                                .scene
                                .as_deref()
                                .and_then(|tree| {
                                    vector::union_bounds(
                                        indices
                                            .iter()
                                            .filter_map(|&i| vector::visual_bounds(tree, i)),
                                    )
                                })
                                .unwrap_or(self.board);
                            self.clipboard = Some(Clipboard::Vector(vector.copy(indices), bounds));
                        }
                    }
                    Document::Bitmap(bitmap) => {
                        // `addons/bitmap-copy/userscript.js:10-17` only reacts to
                        // `scratch-paint/clipboard/SET` with exactly one `Raster` item; vectors are
                        // skipped and an empty/multi-item clipboard is ignored. Without a
                        // selection scratch-paint copies the trimmed raster of the whole artwork
                        // (`hocs/copy-paste-hoc.jsx:45-47` `getTrimmedRaster`), which `bitmap.bounds`
                        // is the Rust equivalent of.
                        let rect = match self.selection {
                            Selection::Bitmap(rect) if rect.area() > 0.0 => Some(rect),
                            _ => bitmap.bounds(),
                        };
                        if let Some(rect) = rect {
                            let pixels = if let Some(floating) = &self.floating {
                                let mut selected = Bitmap::new(self.board);
                                selected.place(&floating.pixels, floating.transform);
                                selected.copy(rect)
                            } else {
                                bitmap.copy(rect)
                            };
                            // The system clipboard write happens *before* the internal clipboard is
                            // replaced, mirroring the reference's synchronous SET handler.
                            if !pixels.as_raw().is_empty()
                                && let Some(settings) = self
                                    .addon_settings
                                    .as_deref()
                                    .filter(|settings| settings.enabled("bitmap-copy"))
                                && let Ok(png) = bitmap::png_bytes(&pixels)
                            {
                                settings.copy_selected_bitmap(&png);
                            }
                            self.clipboard = Some(Clipboard::Bitmap(pixels, rect.origin()));
                        }
                    }
                }
            }
            Action::Paste => {
                let offset = self.next_paste_offset();
                let clip = self.clipboard.clone();
                if self.document.is_bitmap() && clip.is_some() {
                    self.commit_floating();
                }
                match (clip, &mut self.document) {
                    (Some(Clipboard::Vector(copy, _)), Document::Vector(vector)) => {
                        self.selection = Selection::Vector(vector.paste(&copy, offset));
                        self.mode = Mode::Select;
                    }
                    (Some(Clipboard::Bitmap(copy, origin)), Document::Bitmap(bitmap)) => {
                        let pos = origin + offset;
                        let selection = FloatingBitmap::new(bitmap.clone(), copy, pos);
                        self.selection = Selection::Bitmap(selection.compose(bitmap));
                        self.floating = Some(selection);
                        self.mode = Mode::Select;
                    }
                    // Cross-mode Vector -> Bitmap
                    (Some(Clipboard::Vector(copy, fallback_bounds)), Document::Bitmap(bitmap)) => {
                        if let Ok(tree) = copy.tree_with_options(&self.project_fonts, true) {
                            let tight = vector::union_bounds(
                                (0..copy.items.len())
                                    .filter_map(|i| vector::visual_bounds(&tree, i)),
                            )
                            .unwrap_or(fallback_bounds);
                            let x0 = tight.x0.floor();
                            let y0 = tight.y0.floor();
                            let w = (tight.x1.ceil() - x0).clamp(1.0, 4096.0) as u32;
                            let h = (tight.y1.ceil() - y0).clamp(1.0, 4096.0) as u32;
                            if let Some(pixmap) =
                                vector::render(&tree, w, h, 1.0, -x0 as f32, -y0 as f32)
                            {
                                let pixels = Bitmap::from_pixmap(pixmap).pixels().clone();
                                let pos = Point::new(x0, y0) + offset;
                                let selection = FloatingBitmap::new(bitmap.clone(), pixels, pos);
                                self.selection = Selection::Bitmap(selection.compose(bitmap));
                                self.floating = Some(selection);
                                self.mode = Mode::Select;
                            }
                        }
                    }
                    // Cross-mode Bitmap -> Vector
                    (Some(Clipboard::Bitmap(copy, origin)), Document::Vector(vector)) => {
                        if let Ok(png) = bitmap::png_bytes(&copy) {
                            let url = format!("data:image/png;base64,{}", STANDARD.encode(&png));
                            let rect = Rect::from_origin_size(
                                origin + offset,
                                (f64::from(copy.width()), f64::from(copy.height())),
                            );
                            let idx = vector.items.len();
                            vector.items.push(Vector::raster_item(&url, rect));
                            self.selection = Selection::Vector(vec![idx]);
                            self.mode = Mode::Select;
                        }
                    }
                    (None, _) => {}
                }
            }
            Action::Delete => {
                match &mut self.document {
                    Document::Vector(vector) => {
                        if self.mode == Mode::Reshape && !self.anchors.is_empty() {
                            let mut by_path: BTreeMap<NodePath, Vec<usize>> = BTreeMap::new();
                            for a in std::mem::take(&mut self.anchors) {
                                by_path.entry(a.path).or_default().push(a.index);
                            }
                            let mut removed_paths = Vec::new();
                            for (path, mut idxs) in by_path {
                                idxs.sort_unstable();
                                idxs.dedup();
                                if let Some((mut bez, _)) = vector.anchors_at(&path) {
                                    let mut deleted_item = false;
                                    for idx in idxs.into_iter().rev() {
                                        if let Some(next) = geometry::remove_anchor(&bez, idx) {
                                            bez = next;
                                        } else {
                                            deleted_item = true;
                                            break;
                                        }
                                    }
                                    if deleted_item {
                                        removed_paths.push(path);
                                    } else {
                                        vector.replace_path_at(&path, &bez);
                                    }
                                }
                            }
                            // Remove emptied paths in reverse order so earlier indices remain valid.
                            removed_paths.sort();
                            for path in removed_paths.into_iter().rev() {
                                vector.remove_node_at(&path);
                                if self.reshape_target.as_ref() == Some(&path) {
                                    self.reshape_target = None;
                                }
                            }
                            if self.reshape_target.is_none() {
                                self.clear_selection();
                            }
                        } else if !self.selection.is_empty() {
                            let indices = self.selection.items().to_vec();
                            vector.delete(&indices);
                            self.clear_selection();
                            self.reshape_target = None;
                        } else {
                            // No selection -> delete entire vector costume
                            vector.items.clear();
                            vector.prune_unused_resources();
                            self.clear_selection();
                            self.reshape_target = None;
                        }
                    }
                    Document::Bitmap(bitmap) => {
                        if let Some(selection) = self.floating.take() {
                            *bitmap = selection.base;
                        } else if let Selection::Bitmap(rect) = self.selection {
                            bitmap.clear(rect);
                        } else {
                            bitmap.clear(self.board);
                        }
                        self.clear_selection();
                    }
                }
                if self.selection.is_empty() {
                    self.anchors.clear();
                }
            }
            Action::Flip(horizontal) => {
                if self.selection.is_empty() {
                    match &mut self.document {
                        Document::Bitmap(bitmap) => {
                            // Whole-canvas flip across artboard center (x=480 / y=360), no selection box!
                            bitmap.flip_canvas(horizontal);
                        }
                        Document::Vector(_) => {
                            self.select_all();
                            if let Some(bounds) = self.selection_bounds() {
                                let (x, y) = if horizontal { (-1.0, 1.0) } else { (1.0, -1.0) };
                                self.transform(around(
                                    Affine::scale_non_uniform(x, y),
                                    bounds.center(),
                                ));
                            }
                            self.clear_selection();
                        }
                    }
                } else if let Some(bounds) = self.selection_bounds() {
                    let (x, y) = if horizontal { (-1.0, 1.0) } else { (1.0, -1.0) };
                    self.transform(around(Affine::scale_non_uniform(x, y), bounds.center()));
                }
            }
            Action::Convert => {
                self.commit_floating();
                match &self.document {
                    Document::Vector(vector) => {
                        let bitmap = vector
                            .tree_with_options(&self.project_fonts, true)
                            .ok()
                            .and_then(|tree| {
                                vector::render(
                                    &tree,
                                    self.board.width() as u32,
                                    self.board.height() as u32,
                                    1.0,
                                    0.0,
                                    0.0,
                                )
                            })
                            .map_or_else(|| Bitmap::new(self.board), Bitmap::from_pixmap);
                        self.document = Document::Bitmap(bitmap);
                        if self.mode == Mode::Reshape {
                            self.mode = Mode::Select;
                        }
                    }
                    Document::Bitmap(bitmap) => match bitmap.export() {
                        Ok((url, _, bounds)) => {
                            let mut vector = Vector::new(self.board);
                            if bitmap.bounds().is_some() {
                                vector.items.push(Vector::raster_item(&url, bounds));
                            }
                            self.document = Document::Vector(vector);
                        }
                        Err(error) => self.error = Some(error),
                    },
                }
                self.clear_selection();
                self.anchors.clear();
                self.reshape_target = None;
            }
            Action::Group | Action::Ungroup | Action::Order { .. } | Action::Curve(_) => {
                if let Document::Vector(vector) = &mut self.document {
                    let indices = self.selection.items().to_vec();
                    let selected = match action {
                        Action::Group => vector.group(&indices),
                        Action::Ungroup => vector.ungroup(&indices),
                        Action::Order { forward, end } => vector.order(&indices, forward, end),
                        Action::Curve(curved) => {
                            let mut by_path: BTreeMap<NodePath, Vec<usize>> = BTreeMap::new();
                            for a in &self.anchors {
                                by_path.entry(a.path.clone()).or_default().push(a.index);
                            }
                            for (path, mut idxs) in by_path {
                                idxs.sort_unstable();
                                idxs.dedup();
                                if let Some((mut bez, _)) = vector.anchors_at(&path) {
                                    // Apply in descending index order so inserting an explicit
                                    // closing segment doesn't shift earlier anchor indices!
                                    for idx in idxs.into_iter().rev() {
                                        bez = geometry::set_curved(&bez, idx, curved);
                                    }
                                    vector.replace_path_at(&path, &bez);
                                }
                            }
                            indices
                        }
                        _ => unreachable!(),
                    };
                    self.selection = Selection::Vector(selected);
                }
            }
        }
        if before != self.document {
            self.invalidate();
            self.record(before);
        }
        self.refresh_styles(&previous);
    }

    pub(crate) fn selection_bounds(&self) -> Option<Rect> {
        match &self.selection {
            Selection::None => None,
            Selection::Bitmap(rect) => Some(*rect),
            Selection::Vector(indices) => {
                let (Document::Vector(vector), Some(tree)) =
                    (&self.document, self.scene.as_deref())
                else {
                    return None;
                };
                vector::union_bounds(
                    indices
                        .iter()
                        .filter_map(|&i| vector.item_bounds_indexed(tree, &self.scene_bounds, i)),
                )
            }
        }
    }

    fn sibling_bounds(&self) -> Vec<[f64; 4]> {
        let (Document::Vector(vector), Some(tree)) = (&self.document, self.scene.as_deref()) else {
            return Vec::new();
        };
        let mut selected = vec![false; vector.items.len()];
        for &idx in self.selection.items() {
            if let Some(slot) = selected.get_mut(idx) {
                *slot = true;
            }
        }
        (0..vector.items.len())
            .filter(|&i| !selected[i])
            .filter_map(|i| vector.item_bounds_indexed(tree, &self.scene_bounds, i))
            .map(|r| [r.x0, r.y0, r.x1, r.y1])
            .collect()
    }

    fn select_all(&mut self) {
        self.cancel_font_preview();
        self.commit_floating();
        let previous = self.selection.clone();
        if self.mode == Mode::Reshape
            && let Document::Vector(vector) = &self.document
        {
            let paths = if let Some(target) = &self.reshape_target {
                vec![target.clone()]
            } else {
                vector.all_leaf_paths()
            };
            let mut all_anchors = Vec::new();
            for p in &paths {
                if let Some((bez, _)) = vector.anchors_at(p) {
                    for (idx, _) in geometry::unique_anchors(&bez) {
                        all_anchors.push(AnchorRef {
                            path: p.clone(),
                            index: idx,
                        });
                    }
                }
            }
            self.anchors = all_anchors;
            self.selection = Selection::Vector((0..vector.items.len()).collect());
            self.refresh_styles(&previous);
            return;
        }
        self.selection = match &self.document {
            Document::Vector(vector) => Selection::Vector((0..vector.items.len()).collect()),
            Document::Bitmap(bitmap) => bitmap.bounds().map_or(Selection::None, Selection::Bitmap),
        };
        self.refresh_styles(&previous);
    }

    fn transform(&mut self, transform: Affine) {
        match (&mut self.document, &mut self.selection) {
            (Document::Vector(vector), Selection::Vector(indices)) => {
                for &index in indices.iter() {
                    if let Some(item) = vector.items.get_mut(index) {
                        item.apply_transform(transform);
                    }
                }
            }
            (Document::Bitmap(bitmap), Selection::Bitmap(rect)) => {
                let selection = self.floating.get_or_insert_with(|| {
                    let pixels = bitmap.copy(*rect);
                    let mut base = bitmap.clone();
                    base.clear(*rect);
                    FloatingBitmap::new(base, pixels, rect.origin())
                });
                selection.transform = transform * selection.transform;
                *rect = selection.compose(bitmap);
            }
            _ => {}
        }
    }

    pub(crate) fn vector_artwork_bounds(&self) -> Option<Rect> {
        let base = if let Some(drag) = &self.drag_scene {
            vector::union_bounds(drag.static_bounds.into_iter().chain(drag.active_bounds))
        } else {
            self.vector_artwork_bounds
        };
        vector::union_bounds(
            base.into_iter().chain(
                self.shape_preview
                    .as_deref()
                    .and_then(vector::artwork_bounds),
            ),
        )
    }

    pub(crate) fn artwork_bounds(&self) -> Option<Rect> {
        match &self.document {
            Document::Vector(_) => self.vector_artwork_bounds(),
            Document::Bitmap(bitmap) => bitmap.bounds(),
        }
    }

    pub(crate) fn fit(&mut self, canvas: egui::Rect) {
        if !self.ready() || !std::mem::take(&mut self.fit_next) {
            return;
        }
        self.view.zoom = DEFAULT_ZOOM;
        let conversion_bounds = self.fit_conversion_bounds.take();
        let height_change = if conversion_bounds.is_some() && self.document.is_bitmap() {
            // scratch-paint helper/view.js:187-207 fits in the vector canvas before conversion.
            // containers/paper-canvas.jsx:77-79,321-341 then resizes the view for the bitmap layout.
            f64::from(toolbar::format_canvas_height_delta())
        } else {
            0.0
        };
        let fit_ratio = |bounds: Rect| {
            DEFAULT_ZOOM
                * ZOOM_FIT_PADDING
                * (bounds.width() / f64::from(canvas.width()))
                    .max(bounds.height() / (f64::from(canvas.height()) - height_change).max(1.0))
        };
        let converted = conversion_bounds.is_some();
        let mut bounds = conversion_bounds.or_else(|| match &self.document {
            Document::Vector(vector) => {
                let tree = self.scene.as_deref()?;
                vector::union_bounds((0..vector.items.len()).filter_map(|index| {
                    let text = vector
                        .items
                        .get(index)
                        .and_then(|item| item.text_bounds(tree, index));
                    let visual = self.scene_bounds.visual.get(index).copied().flatten();
                    let visible = vector::union_bounds(text.into_iter().chain(visual));
                    visible.or_else(|| vector.item_bounds_indexed(tree, &self.scene_bounds, index))
                }))
            }
            Document::Bitmap(bitmap) => {
                // scratch-paint helper/view.js:18,185 (BUFFER = 50 -> paper.js expand(50) = 25 per side)
                bitmap.bounds().map(|bounds| bounds.inflate(25.0, 25.0))
            }
        });
        if !converted
            && let Document::Bitmap(bitmap) = &self.document
            && let Some(padded) = bounds
            && fit_ratio(padded) < 1.0
        {
            // 縮小が要る大きい絵は余白込みの従来どおりにし、小さい絵は見えている範囲を広げる。
            bounds = bitmap.bounds();
        }
        if let Some(bounds) = bounds.filter(|bounds| bounds.width() > 0.0 && bounds.height() > 0.0)
        {
            // scratch-paint helper/view.js:196-209
            let ratio = fit_ratio(bounds).max(1.0 / MAX_FIT_MAGNIFICATION);
            self.view.zoom = DEFAULT_ZOOM / ratio;
            self.view.center =
                bounds.center() + Vec2::new(0.0, height_change / (2.0 * self.view.zoom));
        }
    }

    pub(crate) fn action_bounds(&self, visible: Rect) -> Rect {
        if self.document.is_bitmap() {
            self.board
        } else {
            visible.union(self.board).intersect(workspace(self.board))
        }
    }

    pub(crate) fn hit(&self, point: Point) -> Option<usize> {
        let Document::Vector(vector) = &self.document else {
            return None;
        };
        let tree = self.scene.as_deref()?;
        let tolerance = if self.mode == Mode::Reshape {
            6.25
        } else {
            2.0
        };
        vector::hit_with_bounds(
            tree,
            Some(&self.scene_bounds.visual),
            &vector.items,
            point,
            tolerance / self.view.zoom,
        )
    }

    pub(crate) fn hit_leaf(&self, point: Point) -> Option<NodePath> {
        let Document::Vector(vector) = &self.document else {
            return None;
        };
        vector.hit_leaf_with_bounds(
            self.scene.as_deref()?,
            Some(&self.scene_bounds.visual),
            point,
            6.25 / self.view.zoom,
        )
    }

    pub(crate) fn select_hit(&mut self, index: usize, extend: bool) -> bool {
        let mut items = self.selection.items().to_vec();
        let selected = match items.binary_search(&index) {
            Ok(_) if !extend => return true,
            Ok(at) => {
                items.remove(at);
                false
            }
            Err(at) if extend => {
                items.insert(at, index);
                true
            }
            Err(_) => {
                items = vec![index];
                true
            }
        };
        let previous = std::mem::replace(&mut self.selection, Selection::Vector(items));
        self.refresh_styles(&previous);
        selected
    }

    pub(crate) fn begin(&mut self, point: Point, kind: GestureKind) {
        self.snap_guides.clear();
        // The hover preview is a transient overlay; drop it before snapshotting `original` so a
        // gesture never starts from a previewed document.
        self.clear_fill_preview();
        self.gesture = Some(Gesture {
            start: point,
            original: self.document.clone(),
            floating: self.floating.clone(),
            selection: self.selection.clone(),
            restore_selection: None,
            last_modifiers: egui::Modifiers::NONE,
            last_pointer: None,
            clone_selection: false,
            bitmap_preview_bounds: None,
            bitmap_transform_origin: None,
            cached_siblings: None,
            kind,
        });
    }

    pub(crate) fn begin_bit_fill(&mut self, point: Point, global: bool) {
        let before = self.document.clone();
        let px = (point.x.floor() as i32, point.y.floor() as i32);
        if let Document::Bitmap(bitmap) = &mut self.document
            && let Some(dirty) = bitmap.fill(point, self.fill, global)
        {
            self.invalidate_bitmap_rect(dirty);
        }
        self.gesture = Some(Gesture {
            start: point,
            original: before,
            floating: self.floating.clone(),
            selection: self.selection.clone(),
            restore_selection: None,
            last_modifiers: egui::Modifiers::NONE,
            last_pointer: None,
            clone_selection: false,
            bitmap_preview_bounds: None,
            bitmap_transform_origin: None,
            cached_siblings: None,
            kind: GestureKind::BitFill { last_pixel: px },
        });
    }

    pub(crate) fn insert_anchor(
        &mut self,
        path: NodePath,
        bez: &kurbo::BezPath,
        index: usize,
        world: Point,
    ) {
        let before = self.document.clone();
        if let Document::Vector(vector) = &mut self.document {
            vector.replace_path_at(&path, bez);
        }
        let anchor_ref = AnchorRef {
            path: path.clone(),
            index,
        };
        self.reshape_target = Some(path);
        self.anchors = vec![anchor_ref.clone()];
        self.invalidate();
        self.record(before);
        self.begin(
            world,
            GestureKind::Anchor {
                primary: anchor_ref.clone(),
                anchors: vec![anchor_ref],
                control: None,
            },
        );
    }

    pub(crate) fn is_editable_text(&self, index: usize) -> bool {
        matches!(
            &self.document,
            Document::Vector(vector)
                if vector
                    .items
                    .get(index)
                    .and_then(|item| item.editable_text())
                    .is_some()
        )
    }

    pub(crate) fn clone_on_drag(&mut self, enabled: bool) {
        if let Some(gesture) = &mut self.gesture {
            gesture.clone_selection = enabled;
        }
    }

    pub(crate) fn update_gesture(
        &mut self,
        point: Point,
        screen: egui::Pos2,
        modifiers: egui::Modifiers,
    ) {
        let Some(mut gesture) = self.gesture.take() else {
            return;
        };
        let delta = point - gesture.start;
        let modifiers_changed = gesture.last_modifiers != modifiers;
        let pointer = (point, screen, self.view.zoom);
        // Paper dispatches tool drag callbacks on input (rect-tool.js:37-39,94-116),
        // so a repaint alone must not rebuild the same drawing or anchor preview.
        if !modifiers_changed
            && gesture.last_pointer == Some(pointer)
            && matches!(
                gesture.kind,
                GestureKind::Paint { .. } | GestureKind::Anchor { .. }
            )
        {
            self.gesture = Some(gesture);
            return;
        }
        gesture.last_pointer = Some(pointer);
        gesture.last_modifiers = modifiers;
        match &mut gesture.kind {
            GestureKind::Pan {
                center,
                screen: start,
            } => {
                let delta = screen - *start;
                self.view.center =
                    *center - Vec2::new(f64::from(delta.x), f64::from(delta.y)) / self.view.zoom;
            }
            GestureKind::BitFill { last_pixel } => {
                let px = (point.x.floor() as i32, point.y.floor() as i32);
                if px != *last_pixel {
                    *last_pixel = px;
                    if let Document::Bitmap(bitmap) = &mut self.document
                        && let Some(dirty) = bitmap.fill(point, self.fill, modifiers.shift)
                    {
                        self.invalidate_bitmap_rect(dirty);
                    }
                }
            }
            GestureKind::Marquee { end, .. } => *end = point,
            GestureKind::Transform {
                handle,
                bounds,
                last,
            } => {
                if point.distance(*last) >= 0.01 || (modifiers_changed && delta.hypot2() > 0.0) {
                    match (&mut self.document, &gesture.original) {
                        (Document::Vector(vector), Document::Vector(original)) => {
                            vector.reset_gesture_preview(original, None);
                            for &index in gesture.selection.items() {
                                vector.items[index] = original.items[index].clone();
                            }
                        }
                        _ => {}
                    }
                    if gesture.bitmap_transform_origin.is_none() {
                        self.floating = gesture.floating.clone();
                        self.selection = gesture.selection.clone();
                    }
                    self.snap_guides.clear();
                    let transform = match *handle {
                        Handle::Move => {
                            let offset = self.board.center() - bounds.center();
                            let mut movement = if modifiers.shift {
                                snap_angle(delta)
                            } else if let Some(snap) = &self.snap_state {
                                let moved = Rect::new(
                                    bounds.x0 + delta.x,
                                    bounds.y0 + delta.y,
                                    bounds.x1 + delta.x,
                                    bounds.y1 + delta.y,
                                );
                                let siblings = gesture
                                    .cached_siblings
                                    .get_or_insert_with(|| self.sibling_bounds());
                                let ([sx, sy], guides) = compute_snap_move(
                                    snap,
                                    [moved.x0, moved.y0, moved.x1, moved.y1],
                                    [delta.x, delta.y],
                                    [self.board.x0, self.board.y0, self.board.x1, self.board.y1],
                                    siblings,
                                    self.view.zoom,
                                );
                                self.snap_guides = guides;
                                delta + Vec2::new(sx, sy)
                            } else if (offset - delta).hypot() <= 4.0 / self.view.zoom {
                                // scratch-paint helper/selection-tools/move-tool.js:13,140 (SNAPPING_THRESHOLD = 4)
                                offset
                            } else {
                                delta
                            };
                            if self.document.is_bitmap() {
                                movement = Vec2::new(movement.x.round(), movement.y.round());
                            }
                            if gesture.clone_selection && gesture.bitmap_transform_origin.is_none()
                            {
                                match (&mut self.document, &self.selection) {
                                    (Document::Vector(vector), Selection::Vector(items)) => {
                                        let copied = vector.copy(items);
                                        self.selection =
                                            Selection::Vector(vector.paste(&copied, Vec2::ZERO));
                                    }
                                    (Document::Bitmap(bitmap), Selection::Bitmap(rect)) => {
                                        let pixels = if let Some(floating) = &self.floating {
                                            let mut selected = Bitmap::new(self.board);
                                            selected.place(&floating.pixels, floating.transform);
                                            selected.copy(*rect)
                                        } else {
                                            bitmap.copy(*rect)
                                        };
                                        self.floating = Some(FloatingBitmap::new(
                                            bitmap.clone(),
                                            pixels,
                                            rect.origin(),
                                        ));
                                    }
                                    _ => {}
                                }
                            }
                            Affine::translate(movement)
                        }
                        Handle::Scale { x, y } => self
                            .skew(*bounds, x, y, delta, modifiers)
                            .unwrap_or_else(|| {
                                let effective_delta = if !modifiers.shift
                                    && let Some(snap) = &self.snap_state
                                {
                                    let siblings = gesture
                                        .cached_siblings
                                        .get_or_insert_with(|| self.sibling_bounds());
                                    let ([dx, dy], guides) = compute_snap_scale(
                                        snap,
                                        [bounds.x0, bounds.y0, bounds.x1, bounds.y1],
                                        x,
                                        y,
                                        [delta.x, delta.y],
                                        [
                                            self.board.x0,
                                            self.board.y0,
                                            self.board.x1,
                                            self.board.y1,
                                        ],
                                        siblings,
                                        self.view.zoom,
                                    );
                                    self.snap_guides = guides;
                                    Vec2::new(dx, dy)
                                } else {
                                    delta
                                };
                                scale(
                                    *bounds,
                                    x,
                                    y,
                                    effective_delta,
                                    x != 0 && y != 0 && !modifiers.shift,
                                    modifiers.alt,
                                )
                            }),
                        Handle::Rotate => {
                            let center = bounds.center();
                            let start = gesture.start - center;
                            let end = point - center;
                            let mut angle = end.atan2() - start.atan2();
                            if modifiers.shift {
                                let step = std::f64::consts::FRAC_PI_4;
                                angle = (angle / step).round() * step;
                            }
                            Affine::rotate_about(angle, center)
                        }
                        Handle::Center => Affine::translate(-delta),
                    };
                    let mut bitmap_dirty = None;
                    if let (Document::Bitmap(bitmap), Selection::Bitmap(rect)) =
                        (&mut self.document, &mut self.selection)
                    {
                        let selection = self.floating.get_or_insert_with(|| {
                            let pixels = bitmap.copy(*rect);
                            let mut base = bitmap.clone();
                            base.clear(*rect);
                            FloatingBitmap::new(base, pixels, rect.origin())
                        });
                        let origin = *gesture
                            .bitmap_transform_origin
                            .get_or_insert(selection.transform);
                        let previous = gesture.bitmap_preview_bounds.unwrap_or(*rect);
                        bitmap.restore_rect(&selection.base, previous);
                        selection.transform = transform * origin;
                        bitmap.place(&selection.pixels, selection.transform);
                        *rect = selection.bounds(bitmap);
                        gesture.bitmap_preview_bounds = Some(*rect);
                        bitmap_dirty = Some(previous.union(*rect));
                    } else if matches!(self.document, Document::Vector(_)) {
                        self.transform(transform);
                        let selected = self.selection.items().to_vec();
                        let [a, b, c, d, tx, ty] = transform.as_coeffs();
                        let is_translation = (a - 1.0).abs() < 1e-9
                            && b.abs() < 1e-9
                            && c.abs() < 1e-9
                            && (d - 1.0).abs() < 1e-9;
                        let used_drag = if !gesture.clone_selection
                            && let Document::Vector(orig_vector) = &gesture.original
                        {
                            if self.drag_scene.is_none() {
                                self.init_drag_scene(orig_vector, &selected);
                            }
                            if self.drag_scene.is_some() {
                                if is_translation {
                                    self.update_drag_scene_translation(Vec2::new(tx, ty))
                                } else {
                                    self.update_drag_scene_rebuild_active()
                                }
                            } else {
                                false
                            }
                        } else {
                            self.drag_scene = None;
                            false
                        };
                        if !used_drag {
                            self.invalidate_vector_items(&selected);
                        }
                    }
                    if let Some(dirty) = bitmap_dirty {
                        self.invalidate_bitmap_rect(dirty);
                    }
                    *last = point;
                }
            }
            GestureKind::Anchor {
                primary,
                anchors,
                control,
            } => {
                if let Document::Vector(orig_vector) = &gesture.original {
                    if let Some(ctrl) = *control {
                        if let Some((path, transform)) = orig_vector.anchors_at(&primary.path)
                            && transform.determinant().abs() > 1e-9
                        {
                            let target_pt = transform.inverse() * (transform * ctrl.point + delta);
                            let moved = geometry::move_control(
                                &path,
                                primary.index,
                                ctrl,
                                target_pt,
                                modifiers.alt,
                            );
                            if let Document::Vector(vector) = &mut self.document
                                && let Some(index) = primary.path.top()
                            {
                                vector.items[index] = orig_vector.items[index].clone();
                                vector.replace_path_at(&primary.path, &moved);
                                if self.drag_scene.is_none() {
                                    self.init_drag_scene(orig_vector, &[index]);
                                }
                                if !self.update_drag_scene_rebuild_active() {
                                    self.invalidate_vector_items(&[index]);
                                }
                            }
                        }
                    } else {
                        let movement = if modifiers.shift {
                            snap_angle(delta)
                        } else {
                            delta
                        };
                        let mut by_path: BTreeMap<NodePath, Vec<usize>> = BTreeMap::new();
                        for a in anchors.iter() {
                            by_path.entry(a.path.clone()).or_default().push(a.index);
                        }
                        let mut changed = Vec::new();
                        if let Document::Vector(vector) = &mut self.document {
                            changed.extend(by_path.keys().filter_map(NodePath::top));
                            changed.dedup();
                            for &index in &changed {
                                vector.items[index] = orig_vector.items[index].clone();
                            }
                            for (node_path, indices) in by_path {
                                if let Some((bez, transform)) = orig_vector.anchors_at(&node_path)
                                    && transform.determinant().abs() > 1e-9
                                {
                                    let inv = transform.inverse();
                                    let local_delta =
                                        inv * (Point::ORIGIN + movement) - inv * Point::ORIGIN;
                                    let moved = geometry::move_points(&bez, &indices, local_delta);
                                    vector.replace_path_at(&node_path, &moved);
                                }
                            }
                        }
                        if !changed.is_empty() {
                            if self.drag_scene.is_none() {
                                self.init_drag_scene(orig_vector, &changed);
                            }
                            if !self.update_drag_scene_rebuild_active() {
                                self.invalidate_vector_items(&changed);
                            }
                        }
                    }
                }
            }
            GestureKind::Paint {
                points,
                current,
                constrain,
                centered,
                line_start_hit,
                last_bitmap_point,
                stroke_mask,
            } => {
                *current = point;
                *constrain = modifiers.shift;
                *centered = modifiers.alt;

                // O(1) incremental Bitmap Brush & Eraser (with dirty rect for set_partial!)
                if self.document.is_bitmap() && matches!(self.mode, Mode::Brush | Mode::Eraser) {
                    if last_bitmap_point.distance(point) > 0.25 {
                        points.push(point);
                        let prev = *last_bitmap_point;
                        *last_bitmap_point = point;
                        let is_erase = self.mode == Mode::Eraser;
                        let width = if is_erase {
                            self.bitmap_eraser
                        } else {
                            self.bitmap_brush
                        };
                        let color = if is_erase { None } else { self.fill.colors[0] };
                        if let (Document::Bitmap(bitmap), Document::Bitmap(orig)) =
                            (&mut self.document, &gesture.original)
                            && let Some(dirty) = bitmap.brush_segment(
                                orig,
                                stroke_mask,
                                prev,
                                point,
                                width,
                                color,
                                is_erase,
                            )
                        {
                            self.invalidate_bitmap_rect(dirty);
                        }
                    }
                    self.gesture = Some(gesture);
                    return;
                }

                // O(1) live Vector Brush & Eraser: collect points and paint live overlay in canvas.rs,
                // deferring full SVG path construction & resvg rebuild to pointerup (`end_gesture`).
                if !self.document.is_bitmap() && matches!(self.mode, Mode::Brush | Mode::Eraser) {
                    let min_step = (1.5 / self.view.zoom).clamp(0.5, 3.0);
                    if points
                        .last()
                        .is_none_or(|last| last.distance(point) > min_step)
                    {
                        points.push(point);
                    }
                    self.gesture = Some(gesture);
                    return;
                }

                if let (Document::Bitmap(bitmap), Document::Bitmap(original)) =
                    (&mut self.document, &gesture.original)
                {
                    let previous = gesture.bitmap_preview_bounds;
                    if let Some(rect) = previous {
                        bitmap.restore_rect(original, rect);
                    }
                    let end = if *constrain {
                        constrained(self.mode, gesture.start, point)
                    } else {
                        point
                    };
                    let next = match self.mode {
                        Mode::Line => {
                            stroke_mask.fill(0);
                            bitmap.brush_segment(
                                original,
                                stroke_mask,
                                gesture.start,
                                end,
                                self.bitmap_brush,
                                self.fill.colors[0],
                                false,
                            )
                        }
                        Mode::Rectangle | Mode::Oval => {
                            let rect = draw_rect(gesture.start, end, *centered);
                            bitmap.shape(
                                rect,
                                self.mode == Mode::Oval,
                                self.filled,
                                self.bitmap_brush,
                                self.fill,
                            )
                        }
                        _ => None,
                    };
                    gesture.bitmap_preview_bounds = next;
                    if let Some(dirty) = vector::union_bounds(previous.into_iter().chain(next)) {
                        self.invalidate_bitmap_rect(dirty);
                    }
                    self.gesture = Some(gesture);
                    return;
                }

                let start_hit = *line_start_hit;
                if self.can_patch_vector && matches!(self.mode, Mode::Rectangle | Mode::Oval) {
                    let path = shape_path(self.mode, gesture.start, point, *constrain, *centered);
                    let preview = (path.bounding_box().area() >= 0.01).then(|| {
                        let mut preview = Vector::new(self.board);
                        let item = painted_path(
                            &mut preview,
                            &path,
                            self.fill,
                            self.stroke,
                            self.stroke_width,
                        );
                        preview.items.push(item);
                        preview
                    });
                    self.set_shape_preview(preview);
                    self.gesture = Some(gesture);
                    return;
                }
                match (&mut self.document, &gesture.original) {
                    (Document::Vector(vector), Document::Vector(original)) => {
                        vector.reset_gesture_preview(original, start_hit.map(|hit| hit.item));
                    }
                    (document, original) => *document = original.clone(),
                }
                self.apply_draw(
                    gesture.start,
                    point,
                    points,
                    *constrain,
                    *centered,
                    start_hit,
                    false,
                );
            }
        }
        self.gesture = Some(gesture);
    }

    pub(crate) fn set_gesture_selection_restore(&mut self, selection: Selection) {
        if let Some(gesture) = &mut self.gesture {
            gesture.restore_selection = Some(selection);
        }
    }

    pub(crate) fn end_gesture(&mut self) {
        self.snap_guides.clear();
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let was_line = self.mode == Mode::Line;
        let previous = gesture
            .restore_selection
            .as_ref()
            .unwrap_or(&gesture.selection)
            .clone();
        match gesture.kind {
            GestureKind::Paint {
                points,
                current,
                constrain,
                centered,
                line_start_hit,
                ..
            } => {
                // Incremental bitmap brush already wrote all segments directly into `self.document`!
                if self.document.is_bitmap() && matches!(self.mode, Mode::Brush | Mode::Eraser) {
                    if points.len() == 1 {
                        // Single click dot
                        let is_erase = self.mode == Mode::Eraser;
                        let width = if is_erase {
                            self.bitmap_eraser
                        } else {
                            self.bitmap_brush
                        };
                        let color = if is_erase { None } else { self.fill.colors[0] };
                        if let Document::Bitmap(bitmap) = &mut self.document {
                            if let Some(dirty) = bitmap.brush_dirty(&points, width, color, is_erase)
                            {
                                self.invalidate_bitmap_rect(dirty);
                            }
                        }
                    }
                } else {
                    self.document = gesture.original.clone();
                    self.apply_draw(
                        gesture.start,
                        current,
                        &points,
                        constrain,
                        centered,
                        line_start_hit,
                        true,
                    );
                }
            }
            GestureKind::BitFill { .. } => {}
            GestureKind::Marquee { end, extend } => {
                let rect = Rect::from_points(gesture.start, end);
                match &self.document {
                    Document::Vector(vector) => {
                        if self.mode == Mode::Reshape {
                            let mut selected_anchors = if extend {
                                self.anchors.clone()
                            } else {
                                Vec::new()
                            };
                            let paths = if let Some(t) = &self.reshape_target {
                                vec![t.clone()]
                            } else {
                                vector.all_leaf_paths()
                            };
                            for p in paths {
                                if let Some((bez, tr)) = vector.anchors_at(&p) {
                                    for (idx, local_pt) in geometry::unique_anchors(&bez) {
                                        if rect.contains(tr * local_pt) {
                                            let r = AnchorRef {
                                                path: p.clone(),
                                                index: idx,
                                            };
                                            if !selected_anchors.contains(&r) {
                                                selected_anchors.push(r);
                                            }
                                        }
                                    }
                                }
                            }
                            selected_anchors.sort();
                            selected_anchors.dedup();
                            if self.reshape_target.is_none()
                                && let Some(first) = selected_anchors.first()
                            {
                                self.reshape_target = Some(first.path.clone());
                            }
                            self.anchors = selected_anchors;
                        } else {
                            let mut indices = if extend {
                                gesture.selection.items().to_vec()
                            } else {
                                Vec::new()
                            };
                            if let Some(tree) = self.scene.as_deref() {
                                for i in 0..vector.items.len() {
                                    if vector.item_intersects_marquee(tree, i, rect) {
                                        if extend {
                                            if let Some(pos) =
                                                indices.iter().position(|&idx| idx == i)
                                            {
                                                indices.remove(pos);
                                            } else {
                                                indices.push(i);
                                            }
                                        } else {
                                            indices.push(i);
                                        }
                                    }
                                }
                            }
                            indices.sort_unstable();
                            indices.dedup();
                            self.selection = Selection::Vector(indices);
                        }
                    }
                    Document::Bitmap(bitmap) => {
                        self.floating = None;
                        self.selection = bitmap
                            .bounds_in(rect)
                            .map_or(Selection::None, Selection::Bitmap);
                    }
                }
            }
            GestureKind::Transform {
                handle: Handle::Center,
                ..
            } => {
                self.selection = gesture.restore_selection.unwrap_or(gesture.selection);
                self.floating = None;
            }
            _ => {}
        }
        if self.drag_scene.take().is_some() {
            self.rebuild_scene();
        }
        self.record(gesture.original);
        if !was_line {
            self.refresh_styles(&previous);
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.snap_guides.clear();
        // Escape must discard a Fill hover preview, exactly like moving the pointer off the canvas.
        self.clear_fill_preview();
        self.drag_scene = None;
        if let Some(gesture) = self.gesture.take() {
            self.document = gesture.original;
            self.floating = gesture.floating;
            self.selection = gesture.restore_selection.unwrap_or(gesture.selection);
            self.invalidate();
        } else {
            self.commit_floating();
            self.clear_selection();
            self.anchors.clear();
            self.reshape_target = None;
        }
        if let Some(entry) = self.text.take() {
            let (before, font) = entry.original;
            self.font = font;
            if let Some((undo, redo)) = entry.history_before_edit {
                self.undo = undo;
                self.redo = redo;
                self.dirty = true;
            }
            if self.document != before {
                self.document = before;
                self.invalidate();
            }
        }
        self.eyedropper = None;
        self.stage_loupe = None;
        self.eyedropper_pressed_in_stage = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_draw(
        &mut self,
        start: Point,
        current: Point,
        points: &[Point],
        constrain: bool,
        centered: bool,
        line_start_hit: Option<EndpointHit>,
        finished: bool,
    ) {
        let end = if constrain {
            constrained(self.mode, start, current)
        } else {
            current
        };
        let threshold = 6.0 / self.view.zoom;

        // Vector Line tool: polyline continuation, self-closing polygons, and joining two open paths!
        if self.mode == Mode::Line
            && let Document::Vector(vector) = &mut self.document
        {
            let start_pt = line_start_hit.map_or(start, |h| h.point);
            let mut end_pt = end;
            let active_item = line_start_hit.map(|h| h.item);

            // Check self-close first (when continuing an open path with >= 2 segments -> >= 3 vertices)
            let mut self_close = false;
            let mut join_hit: Option<EndpointHit> = None;

            let allow_snap = |candidate: Point| -> bool {
                if !constrain {
                    return true;
                }
                let d_cand = candidate - start_pt;
                let d_end = end - start_pt;
                let l1 = d_cand.hypot();
                let l2 = d_end.hypot();
                if l1 < 1e-6 || l2 < 1e-6 {
                    return true;
                }
                let cos = d_cand.dot(d_end) / (l1 * l2);
                (1.0 - cos).abs() < 1e-2
            };

            if let Some(hit) = line_start_hit
                && let Some((_, _, first_pt, last_pt, elem_count)) = vector.open_path_info(hit.item)
            {
                let close_target = if hit.is_first { last_pt } else { first_pt };
                if elem_count >= 3
                    && close_target.distance(end) < threshold
                    && allow_snap(close_target)
                {
                    end_pt = close_target;
                    self_close = true;
                }
            }
            if !self_close
                && let Some(hit) = vector.snap_endpoint(end, threshold, active_item)
                && allow_snap(hit.point)
            {
                end_pt = hit.point;
                join_hit = Some(hit);
            }

            if finished && start_pt.distance(end_pt) < 0.5 && !self_close && join_hit.is_none() {
                self.invalidate();
                return;
            }
            if !finished && start_pt.distance(end_pt) < 0.01 && !self_close {
                if active_item.is_none() && self.can_patch_vector {
                    self.set_shape_preview(None);
                    self.line_preview_endpoints = None;
                } else {
                    let index = active_item.unwrap_or(vector.items.len());
                    self.invalidate_vector_items(&[index]);
                }
                return;
            }
            if !finished && active_item.is_none() && self.can_patch_vector {
                let mut preview = Vector::new(self.board);
                let (stroke, opacity) = preview.paint_parts(self.stroke);
                let item = line_item(
                    start_pt,
                    end_pt,
                    &stroke,
                    opacity.as_deref(),
                    self.stroke_width,
                );
                preview.items.push(item);
                self.set_shape_preview(Some(preview));
                self.line_preview_endpoints = Some([start_pt, end_pt]);
                return;
            }

            let (stroke_val, stroke_op) = vector.paint_parts(self.stroke);
            let sw = self.stroke_width;

            if let Some(start_hit) = line_start_hit
                && let Some((orig_path, transform, _, _, _)) = vector.open_path_info(start_hit.item)
                && transform.determinant().abs() > 1e-9
            {
                let mut path = if start_hit.is_first {
                    geometry::reverse_path(&orig_path)
                } else {
                    orig_path
                };
                let inv = transform.inverse();
                if finished && self_close {
                    geometry::close_line_path(&mut path);
                } else if finished
                    && let Some(other) = join_hit
                    && other.item != start_hit.item
                    && let Some((other_path, other_tr, _, _, _)) = vector.open_path_info(other.item)
                {
                    let mut mapped_other = if !other.is_first {
                        geometry::reverse_path(&other_path)
                    } else {
                        other_path
                    };
                    mapped_other.apply_affine(inv * other_tr);
                    path = geometry::join_open_paths(&path, &mapped_other);
                    vector.replace_path(start_hit.item, &path);
                    let target_idx = start_hit.item;
                    if let Some(item) = vector.items.get_mut(target_idx) {
                        item.node
                            .set_paint_attr("stroke", &stroke_val, stroke_op.as_deref());
                        let scale = transform.determinant().abs().sqrt().max(1e-6);
                        item.node
                            .set("stroke-width", vector::format_num(sw / scale));
                    }
                    vector.items.remove(other.item);
                    self.invalidate();
                    return;
                } else {
                    geometry::append_line_segment(&mut path, inv * end_pt);
                }
                vector.replace_path(start_hit.item, &path);
                if let Some(item) = vector.items.get_mut(start_hit.item) {
                    item.node
                        .set_paint_attr("stroke", &stroke_val, stroke_op.as_deref());
                    let scale = transform.determinant().abs().sqrt().max(1e-6);
                    item.node
                        .set("stroke-width", vector::format_num(sw / scale));
                }
                if finished {
                    self.invalidate();
                } else {
                    self.invalidate_vector_items(&[start_hit.item]);
                }
                return;
            }

            // Starting fresh, possibly ending on an existing open path `join_hit`
            if finished
                && let Some(other) = join_hit
                && let Some((other_path, other_tr, _, _, _)) = vector.open_path_info(other.item)
                && other_tr.determinant().abs() > 1e-9
            {
                let mut existing = if other.is_first {
                    other_path
                } else {
                    geometry::reverse_path(&other_path)
                };
                let mut prefix =
                    geometry::line(other_tr.inverse() * start_pt, other_tr.inverse() * end_pt);
                prefix = geometry::join_open_paths(&prefix, &existing);
                existing = prefix;
                vector.replace_path(other.item, &existing);
                if let Some(item) = vector.items.get_mut(other.item) {
                    item.node
                        .set_paint_attr("stroke", &stroke_val, stroke_op.as_deref());
                    let scale = other_tr.determinant().abs().sqrt().max(1e-6);
                    item.node
                        .set("stroke-width", vector::format_num(sw / scale));
                }
                self.invalidate();
                return;
            }

            let item = line_item(start_pt, end_pt, &stroke_val, stroke_op.as_deref(), sw);
            let index = vector.items.len();
            vector.items.push(item);
            if finished {
                self.invalidate();
            } else {
                self.invalidate_vector_items(&[active_item.unwrap_or(index), index]);
            }
            return;
        }

        let rect = draw_rect(
            start,
            end,
            centered && matches!(self.mode, Mode::Oval | Mode::Rectangle),
        );
        let item = match &mut self.document {
            Document::Vector(vector) => {
                let path = match self.mode {
                    Mode::Brush => geometry::brush(points, self.vector_brush),
                    Mode::Eraser => {
                        if finished
                            && let Some(next_sel) = vector.erase(
                                &geometry::brush(points, self.vector_eraser),
                                self.selection.items(),
                            )
                        {
                            self.selection = if next_sel.is_empty() {
                                Selection::None
                            } else {
                                Selection::Vector(next_sel)
                            };
                        }
                        self.invalidate();
                        return;
                    }
                    Mode::Oval | Mode::Rectangle => {
                        shape_path(self.mode, start, current, constrain, centered)
                    }
                    _ => return,
                };
                if matches!(self.mode, Mode::Oval | Mode::Rectangle)
                    && path.bounding_box().area() < 0.01
                {
                    let index = vector.items.len();
                    if finished {
                        self.invalidate();
                    } else {
                        self.invalidate_vector_items(&[index]);
                    }
                    return;
                }
                let index = vector.items.len();
                let width = if self.mode == Mode::Brush {
                    0.0
                } else {
                    self.stroke_width
                };
                let item = painted_path(vector, &path, self.fill, self.stroke, width);
                vector.items.push(item);
                if finished && self.mode == Mode::Brush {
                    vector.merge_brush(index);
                }
                Some(index)
            }
            Document::Bitmap(bitmap) => {
                match self.mode {
                    Mode::Brush => {
                        bitmap.brush(points, self.bitmap_brush, self.fill.colors[0], false)
                    }
                    Mode::Eraser => bitmap.brush(points, self.bitmap_eraser, None, true),
                    Mode::Line => {
                        bitmap.brush(&[start, end], self.bitmap_brush, self.fill.colors[0], false)
                    }
                    Mode::Oval | Mode::Rectangle => {
                        if finished {
                            if let Some(floating) = FloatingBitmap::new_shape(
                                bitmap.clone(),
                                rect,
                                self.mode == Mode::Oval,
                                self.filled,
                                self.bitmap_brush,
                                self.fill,
                            ) {
                                let bounds = floating.compose(bitmap);
                                self.selection = Selection::Bitmap(bounds);
                                self.floating = Some(floating);
                            }
                        } else {
                            let _ = bitmap.shape(
                                rect,
                                self.mode == Mode::Oval,
                                self.filled,
                                self.bitmap_brush,
                                self.fill,
                            );
                        }
                    }
                    _ => {}
                }
                None
            }
        };
        // Only auto-select newly created Oval & Rectangle (NEVER Line!).
        if finished
            && matches!(self.mode, Mode::Oval | Mode::Rectangle)
            && let Some(index) = item
        {
            self.selection = Selection::Vector(vec![index]);
        }
        if !finished && let Some(index) = item {
            self.invalidate_vector_items(&[index]);
        } else {
            self.invalidate();
        }
    }

    pub(crate) fn fill_at(&mut self, point: Point, global: bool) {
        // A click that lands on the hover preview target commits exactly what was shown.
        self.clear_fill_preview();
        let before = self.document.clone();
        let hit = self.hit(point);
        match &mut self.document {
            Document::Vector(vector) => {
                vector.fill_at(point, self.fill, 2.0 / self.view.zoom, hit);
            }
            Document::Bitmap(bitmap) => {
                bitmap.fill(point, self.fill, global);
            }
        }
        if before != self.document {
            self.invalidate();
            self.record(before);
        }
    }

    /// Live Fill-tool hover preview (vector only).
    ///
    /// scratch-paint helper/tools/fill-tool.js:162-164 (`onMouseMove` -> `updateFillPreview`) recolours
    /// the hovered item's fill or stroke on every mouse move and returns the item to
    /// `fillItemOrigColor` when the pointer leaves (:117-127). Nothing reaches the undo stack until
    /// the click (`handleMouseUp`, :165-201, is the only `onUpdateImage`), and
    /// `bit-tools/fill-tool.js` has no `onMouseMove` at all, so bitmap filling stays preview-free.
    ///
    /// The preview is produced by running the very same `Vector::fill_at` on a scratch copy, so what
    /// the pointer shows is exactly what the click will commit (including compound-path holes).
    pub(crate) fn preview_fill_hover(&mut self, point: Option<Point>) {
        if self.mode != Mode::Fill || self.document.is_bitmap() {
            self.clear_fill_preview();
            return;
        }
        // Hit-test against the pristine artwork, never against the preview itself, so recolouring
        // the hovered item cannot change which item is under the pointer (no fill/stroke flicker).
        // scratch-paint relies on `hitUnstrokedPaths` (helper/tools/fill-tool.js:66-72) for the same
        // stability; testing the untouched document achieves it without a special case.
        let base = self.fill_preview.as_ref().unwrap_or(&self.document);
        let paint = self.fill;
        // The hit result owns its data, so the shared borrow of `self` ends here.
        let hit = match (point, base) {
            (Some(point), Document::Vector(vector)) => vector
                // scratch-paint helper/tools/fill-tool.js:8-10,73 (TOLERANCE = 2 / paper.view.zoom).
                .fill_hit_at(point, 2.0 / self.view.zoom)
                .map(|item| (item, point, paint)),
            _ => None,
        };
        // A solid or gradient fill does not depend on where inside the item the pointer is
        // (scratch-paint only re-derives the item's colour when the *target* changes, or for a
        // radial gradient per move - helper/tools/fill-tool.js:106-116), so moving within one item
        // must not restart the preview.
        let unchanged = match (&self.fill_hover, &hit) {
            (Some((hovered, _, shown)), Some((current, _, paint))) => {
                hovered == current && shown == paint
            }
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        // Always rebuild from the pristine document so moving between items cannot accumulate edits.
        self.restore_fill_preview();
        let Some((item, point, _)) = hit else {
            self.fill_hover = None;
            return;
        };
        let before = self.document.clone();
        let mut preview = before.clone();
        if let Document::Vector(vector) = &mut preview {
            vector.fill_at(point, self.fill, 2.0 / self.view.zoom, Some(item));
        }
        self.fill_hover = Some((item, point, paint));
        if preview == before {
            return;
        }
        // Swap in the preview and only re-raster the recoloured item's pixels when the document can
        // be patched, so moving across shapes stays as cheap as the existing shape preview.
        self.document = preview;
        self.fill_preview = Some(before);
        self.invalidate_vector_items(&[item]);
    }

    /// Drop the Fill-tool hover preview and put the document back exactly as it was.
    pub(crate) fn clear_fill_preview(&mut self) {
        // Restore first: `restore_fill_preview` uses `fill_hover` to pick the texture patch.
        self.restore_fill_preview();
        self.fill_hover = None;
    }

    fn restore_fill_preview(&mut self) {
        let Some(before) = self.fill_preview.take() else {
            return;
        };
        if self.document == before {
            return;
        }
        let item = self.fill_hover.map(|(index, _, _)| index);
        self.document = before;
        if let Some(index) = item {
            self.invalidate_vector_items(&[index]);
        } else {
            self.invalidate();
        }
    }

    pub(crate) fn open_text_item(&mut self, index: usize) -> bool {
        let existing = match &self.document {
            Document::Vector(vector) => vector
                .items
                .get(index)
                .and_then(|item| item.editable_text()),
            Document::Bitmap(_) => None,
        };
        let Some((point, text, family, size)) = existing else {
            return false;
        };
        let previous = std::mem::replace(&mut self.selection, Selection::Vector(vec![index]));
        self.refresh_styles(&previous);
        self.font.clone_from(&family);
        let serial = self.next_text_serial;
        self.next_text_serial = self.next_text_serial.wrapping_add(1);
        self.text = Some(TextEntry {
            serial,
            point,
            text,
            focus: true,
            size,
            item: Some(index),
            original: (self.document.clone(), family),
            history_before_edit: None,
            last_typed_at: None,
        });
        true
    }

    pub(crate) fn begin_text(&mut self, point: Point) {
        let was_editing = self.text.is_some();
        let was_floating_text = matches!(
            self.floating,
            Some(FloatingBitmap {
                kind: FloatingKind::Text { .. },
                ..
            })
        );
        self.commit_text();
        if was_floating_text {
            self.commit_floating();
            return;
        }
        self.commit_floating();
        let existing = match (&self.document, self.scene.as_deref()) {
            (Document::Vector(vector), Some(tree)) => vector
                .items
                .iter()
                .enumerate()
                .rev()
                .find_map(|(index, item)| {
                    vector
                        .item_bounds_indexed(tree, &self.scene_bounds, index)
                        .filter(|bounds| {
                            // scratch-paint helper/tools/text-tool.js:24-26,118 (TOLERANCE = 2)
                            bounds
                                .inflate(2.0 / self.view.zoom, 2.0 / self.view.zoom)
                                .contains(point)
                        })
                        .and_then(|_| item.editable_text())
                        .map(|_| index)
                }),
            _ => None,
        };
        if let Some(index) = existing {
            self.open_text_item(index);
        } else if !was_editing {
            self.clear_selection();
            let serial = self.next_text_serial;
            self.next_text_serial = self.next_text_serial.wrapping_add(1);
            self.text = Some(TextEntry {
                serial,
                point,
                text: String::new(),
                focus: true,
                size: 40.0, // scratch-paint helper/tools/text-tool.js:253 (fontSize: 40)
                item: None,
                original: (self.document.clone(), self.font.clone()),
                history_before_edit: None,
                last_typed_at: None,
            });
        }
    }

    pub(crate) fn update_text(&mut self, time: f64) {
        // scratch-paint helper/tools/text-tool.js:38-40 (TYPING_TIMEOUT_MILLIS)
        const TYPING_TIMEOUT_SECONDS: f64 = 1.0;
        let previous = self.text.as_ref().and_then(|entry| entry.last_typed_at);
        let should_record =
            previous.is_none_or(|previous| time - previous > TYPING_TIMEOUT_SECONDS);
        let before = should_record.then(|| self.document.clone());
        if !self.preview_text() {
            return;
        }
        self.dirty = true;
        if let Some(before) = before {
            self.record(before);
        }
        if let Some(entry) = &mut self.text {
            entry.last_typed_at = Some(time);
        }
    }

    fn preview_text(&mut self) -> bool {
        let Some(entry) = &mut self.text else {
            return false;
        };
        enum TextInvalidation {
            Full,
            VectorItem(usize),
            BitmapRect(Rect),
        }
        let invalidation = match &mut self.document {
            Document::Vector(vector) => {
                if let Some(index) = entry.item {
                    let Some(item) = vector.items.get_mut(index) else {
                        return false;
                    };
                    let Some((_, text, font, _)) = item.editable_text() else {
                        return false;
                    };
                    if text == entry.text && font == self.font {
                        return false;
                    }
                    item.replace_text(
                        &entry.text,
                        (font != self.font).then_some(self.font.as_str()),
                    );
                    TextInvalidation::VectorItem(index)
                } else if !entry.text.trim().is_empty() {
                    let mut node = Element::text(entry.point, &entry.text, &self.font);
                    let (fill, opacity) = vector.paint_parts(self.fill);
                    node.set_paint_attr("fill", &fill, opacity.as_deref());
                    let index = vector.items.len();
                    vector.items.push(Item::new(node));
                    entry.item = Some(index);
                    self.selection = Selection::Vector(vec![index]);
                    TextInvalidation::Full
                } else {
                    return false;
                }
            }
            Document::Bitmap(bitmap) => {
                let Document::Bitmap(base) = &entry.original.0 else {
                    return false;
                };
                if let Some(FloatingBitmap {
                    kind:
                        FloatingKind::Text {
                            text, font, paint, ..
                        },
                    ..
                }) = &self.floating
                    && text == &entry.text
                    && font == &self.font
                    && *paint == self.fill
                {
                    return false;
                }
                if self.floating.is_none() && entry.text.trim().is_empty() {
                    return false;
                }
                let prev_rect = match self.selection {
                    Selection::Bitmap(rect) => Some(rect),
                    _ => None,
                };
                self.floating = if entry.text.trim().is_empty() {
                    None
                } else {
                    FloatingBitmap::new_text(
                        base.clone(),
                        entry.point,
                        entry.text.clone(),
                        self.font.clone(),
                        f64::from(entry.size),
                        self.fill,
                        self.board,
                        &self.project_fonts,
                    )
                };
                let next_rect = if let Some(floating) = &self.floating {
                    let rect = floating.compose(bitmap);
                    self.selection = Selection::Bitmap(rect);
                    Some(rect)
                } else {
                    *bitmap = base.clone();
                    self.selection = Selection::None;
                    None
                };
                match vector::union_bounds(prev_rect.into_iter().chain(next_rect)) {
                    Some(dirty) => TextInvalidation::BitmapRect(dirty),
                    None => TextInvalidation::Full,
                }
            }
        };
        match invalidation {
            TextInvalidation::Full => self.invalidate(),
            TextInvalidation::VectorItem(index) => self.invalidate_vector_items(&[index]),
            TextInvalidation::BitmapRect(rect) => self.invalidate_bitmap_rect(rect),
        }
        true
    }

    /// End text editing, keeping the item selected.
    ///
    /// scratch-paint `TextTool.endTextEdit()` (helper/tools/text-tool.js:377-408) ends text edit mode
    /// without touching the selection: the item is still paper-selected, which is why switching to
    /// the Select tool shows the blue box (`SelectTool` re-publishes the selection in its
    /// constructor, helper/selection-tools/select-tool.js:64-66). Only empty text, which is removed
    /// with `this.textBox.remove()`, also drops the selection.
    pub(crate) fn commit_text(&mut self) {
        if self.text.is_none() {
            return;
        }
        self.cancel_font_preview();
        self.update_text(0.0);
        let Some(entry) = self.text.take() else {
            return;
        };
        if entry.text.trim().is_empty()
            && let Document::Vector(vector) = &mut self.document
            && let Some(index) = entry.item
            && index < vector.items.len()
        {
            vector.items.remove(index);
            self.clear_selection();
            self.invalidate();
            self.dirty = true;
        }
    }

    pub(crate) fn color_at(&self, point: Point) -> Option<Color32> {
        match &self.document {
            Document::Bitmap(bitmap) => bitmap.pixel(point),
            Document::Vector(_) => self.scene.as_deref().and_then(|tree| {
                let scale = (self.view.zoom * 3.0) as f32;
                let pixmap = vector::render(
                    tree,
                    1,
                    1,
                    scale,
                    0.5 - point.x as f32 * scale,
                    0.5 - point.y as f32 * scale,
                )?;
                let color = pixmap.pixel(0, 0)?.demultiply();
                Some(Color32::from_rgba_unmultiplied(
                    color.red(),
                    color.green(),
                    color.blue(),
                    color.alpha(),
                ))
            }),
        }
    }

    pub(crate) fn sample(&mut self, point: Point) {
        let Some((field, stop)) = self.eyedropper.take() else {
            return;
        };
        if let Some(color) = self.color_at(point) {
            self.apply_sample(field, stop, color);
        }
    }

    fn apply_sample(&mut self, field: ColorField, stop: usize, color: Color32) {
        let mut paint = match field {
            ColorField::Fill => self.fill,
            ColorField::Stroke => self.stroke,
        };
        paint.colors[stop] = (color.a() > 0).then_some(color);
        self.style(field, paint);
    }

    fn skew(
        &self,
        bounds: Rect,
        x: i8,
        y: i8,
        delta: Vec2,
        modifiers: egui::Modifiers,
    ) -> Option<Affine> {
        // Enabled for BOTH Vector and Bitmap modes!
        if (x != 0 && y != 0) || !(modifiers.ctrl || modifiers.mac_cmd) {
            return None;
        }
        let area = egui::Rect::from_min_max(
            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
        );
        let handle = area.center()
            + egui::vec2(area.width() * f32::from(x), area.height() * f32::from(y)) / 2.0;
        // `addons/paint-skew/userscript.js:61-70,77-131`: the shear is recomputed on the original
        // `skewBounds` with `delta = event.point - this.pivot`, where `pivot` is the original
        // opposite-corner reference the scale tool captured on mouse down. `bounds` here is the
        // untouched gesture snapshot and `delta` is measured from the press point.
        let (pivot, shear) = self.addon_settings.as_deref()?.paint_shear(
            area,
            handle,
            egui::vec2(delta.x as f32, delta.y as f32),
            modifiers.alt,
        )?;
        Some(Affine::new([
            1.0,
            f64::from(shear.y),
            f64::from(shear.x),
            1.0,
            -f64::from(shear.x * pivot.y),
            -f64::from(shear.y * pivot.x),
        ]))
    }

    pub(crate) fn keys(&mut self, ui: &mut Ui, visible: Rect) {
        use egui::{Key, Modifiers};
        if self.input_blocked || ui.ctx().text_edit_focused() || self.text.is_some() {
            return;
        }
        let mut action = None;
        let mut delta = Vec2::ZERO;
        let popover_open = self.popover_open || egui::Popup::is_any_open(ui.ctx());
        if popover_open {
            // While a color picker or font dropdown popover is open, only Escape dismisses it;
            // never let canvas shortcuts (e.g. Cmd/Ctrl+A or tool hotkeys) hijack input or switch modes.
            let close = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
            if close {
                egui::Popup::close_all(ui.ctx());
                self.commit_style();
                self.cancel_font_preview();
            }
            return;
        }

        let consume_cmd = |input: &mut egui::InputState, key: Key, shift: bool| -> bool {
            let cmd_mod = if shift {
                Modifiers::COMMAND | Modifiers::SHIFT
            } else {
                Modifiers::COMMAND
            };
            let ctrl_mod = if shift {
                Modifiers::CTRL | Modifiers::SHIFT
            } else {
                Modifiers::CTRL
            };
            input.consume_key(cmd_mod, key) || input.consume_key(ctrl_mod, key)
        };

        ui.input_mut(|input| {
            // Handle egui Clipboard events emitted by browser shortcuts on wasm32.
            let mut copy_ev = false;
            let mut cut_ev = false;
            let mut paste_ev = false;
            if input.events.iter().any(|ev| {
                matches!(
                    ev,
                    egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                )
            }) {
                input.events.retain(|ev| match ev {
                    egui::Event::Copy => {
                        copy_ev = true;
                        false
                    }
                    egui::Event::Cut => {
                        cut_ev = true;
                        false
                    }
                    egui::Event::Paste(_) => {
                        paste_ev = true;
                        false
                    }
                    _ => true,
                });
            }
            if copy_ev {
                action = Some(Action::Copy);
            }
            if paste_ev {
                action = Some(Action::Paste);
            }
            if cut_ev {
                self.action(Action::Copy);
                action = Some(Action::Delete);
            }

            if consume_cmd(input, Key::Z, true) || consume_cmd(input, Key::Y, false) {
                action = Some(Action::Redo);
            } else if consume_cmd(input, Key::Z, false) {
                action = Some(Action::Undo);
            }
            if consume_cmd(input, Key::C, false) {
                action = Some(Action::Copy);
            }
            if consume_cmd(input, Key::V, false) {
                // scratch-paint hocs/keyboard-shortcuts-hoc.jsx:88-90 calls
                // `changeToASelectMode()` *before* pasting. `hocs/copy-paste-hoc.jsx:61-64`
                // clears the selection and then returns early when the clipboard is empty, so
                // the mode switch (and the selection clear) happen even with nothing to paste.
                // RustWarp's `Action::Paste` cannot run then - `can()` needs a clipboard - so
                // without this the shortcut did nothing at all.
                self.paste_mode();
                action = Some(Action::Paste);
            }
            if consume_cmd(input, Key::G, true) {
                action = Some(Action::Ungroup);
            } else if consume_cmd(input, Key::G, false) {
                action = Some(Action::Group);
            }
            if consume_cmd(input, Key::A, false) {
                if !matches!(self.mode, Mode::Reshape | Mode::Text) {
                    self.set_mode(Mode::Select);
                }
                self.select_all();
            }
            if consume_cmd(input, Key::X, false) {
                self.action(Action::Copy);
                action = Some(Action::Delete);
            }
            if input.consume_key(Modifiers::NONE, Key::Escape) {
                self.cancel();
            }
            if input.consume_key(Modifiers::NONE, Key::Delete)
                || input.consume_key(Modifiers::NONE, Key::Backspace)
            {
                action = Some(Action::Delete);
            }
            for (key, mode) in [
                (Key::S, Mode::Select),
                (Key::A, Mode::Reshape),
                (Key::B, Mode::Brush),
                (Key::E, Mode::Eraser),
                (Key::F, Mode::Fill),
                (Key::T, Mode::Text),
                (Key::L, Mode::Line),
                (Key::C, Mode::Oval),
                (Key::R, Mode::Rectangle),
            ] {
                if (mode != Mode::Reshape || !self.document.is_bitmap())
                    && (input.consume_key(Modifiers::NONE, key)
                        || input.consume_key(Modifiers::SHIFT, key))
                {
                    self.set_mode(mode);
                }
            }
            for (key, direction) in [
                (Key::ArrowUp, Vec2::new(0.0, -1.0)),
                (Key::ArrowDown, Vec2::new(0.0, 1.0)),
                (Key::ArrowLeft, Vec2::new(-1.0, 0.0)),
                (Key::ArrowRight, Vec2::new(1.0, 0.0)),
            ] {
                if input.consume_key(Modifiers::SHIFT, key) {
                    // scratch-paint helper/selection-tools/nudge-tool.js:6,29-30 (NUDGE_MORE_MULTIPLIER = 15)
                    delta += direction * 15.0 / self.view.zoom;
                } else if input.consume_key(Modifiers::NONE, key) {
                    delta += direction / self.view.zoom;
                }
            }
        });
        if let Some(action) = action {
            self.action(action);
        }
        if delta != Vec2::ZERO {
            if self.mode == Mode::Reshape
                && !self.anchors.is_empty()
                && let Document::Vector(vector) = &mut self.document
            {
                let before = Document::Vector(vector.clone());
                let mut by_path: BTreeMap<NodePath, Vec<usize>> = BTreeMap::new();
                for a in &self.anchors {
                    by_path.entry(a.path.clone()).or_default().push(a.index);
                }
                let mut moved_any = false;
                for (path, indices) in by_path {
                    if let Some((bez, transform)) = vector.anchors_at(&path)
                        && transform.determinant().abs() > 1e-9
                    {
                        let inv = transform.inverse();
                        let local_delta = inv * (Point::ORIGIN + delta) - inv * Point::ORIGIN;
                        let moved = geometry::move_points(&bez, &indices, local_delta);
                        vector.replace_path_at(&path, &moved);
                        moved_any = true;
                    }
                }
                if moved_any {
                    self.invalidate();
                    self.record(before);
                }
            } else if let Some(selection) = self.selection_bounds() {
                let bounds = self.action_bounds(visible);
                let limit = |movement: f64, low: f64, high: f64| {
                    if movement == 0.0 {
                        0.0
                    } else {
                        movement.clamp(low.min(high), high.max(low))
                    }
                };
                let delta = Vec2::new(
                    limit(
                        delta.x,
                        bounds.x0 - selection.x1 + 1.0,
                        bounds.x1 - selection.x0 - 1.0,
                    ),
                    limit(
                        delta.y,
                        bounds.y0 - selection.y1 + 1.0,
                        bounds.y1 - selection.y0 - 1.0,
                    ),
                );
                let before = self.document.clone();
                self.transform(Affine::translate(delta));
                self.invalidate();
                self.record(before);
            }
        }
    }

    pub(crate) fn select_for_center(&mut self) {
        self.floating = None;
        self.selection = match &self.document {
            Document::Vector(vector) => Selection::Vector((0..vector.items.len()).collect()),
            Document::Bitmap(_) => Selection::Bitmap(self.board),
        };
    }
}

fn raw(runtime: &mut dyn Runtime, method: &str, args: serde_json::Value) {
    runtime.send(Command::Raw {
        method: method.into(),
        args_json: args.to_string(),
    });
}

/// `ColorStyleReducerWrapper.set` (`addons/default-costume-editor-color/userscript.js:120-137`):
/// write the primary colour; only a gradient-supporting tool also rewrites the secondary colour
/// and gradient type, so a gradient made in the fill tool survives the other tools.
fn set_primary(paint: &mut Paint, primary: Option<Color32>, supports_gradient: bool) {
    paint.colors[0] = primary.filter(|color| color.a() > 0);
    if supports_gradient {
        paint.colors[1] = None;
        paint.gradient = Gradient::Solid;
    }
}
fn scale(bounds: Rect, x: i8, y: i8, delta: Vec2, constrain: bool, centered: bool) -> Affine {
    let anchor = if centered {
        bounds.center()
    } else {
        Point::new(
            if x > 0 {
                bounds.x0
            } else if x < 0 {
                bounds.x1
            } else {
                bounds.center().x
            },
            if y > 0 {
                bounds.y0
            } else if y < 0 {
                bounds.y1
            } else {
                bounds.center().y
            },
        )
    };
    let delta = delta * if centered { 2.0 } else { 1.0 };
    let mut sx = 1.0 + f64::from(x) * delta.x / bounds.width().max(1.0);
    let mut sy = 1.0 + f64::from(y) * delta.y / bounds.height().max(1.0);
    if constrain {
        let factor = sx.abs().max(sy.abs());
        sx = factor.copysign(sx);
        sy = factor.copysign(sy);
    }
    let clamp = |value: f64| {
        if value.abs() < 0.0001 {
            0.0001_f64.copysign(value)
        } else {
            value
        }
    };
    around(Affine::scale_non_uniform(clamp(sx), clamp(sy)), anchor)
}

fn constrained(mode: Mode, start: Point, end: Point) -> Point {
    let delta = end - start;
    if mode == Mode::Line {
        start + snap_angle(delta)
    } else if matches!(mode, Mode::Oval | Mode::Rectangle) {
        let size = delta.x.abs().max(delta.y.abs());
        start + Vec2::new(size.copysign(delta.x), size.copysign(delta.y))
    } else {
        end
    }
}

fn shape_path(
    mode: Mode,
    start: Point,
    end: Point,
    constrain: bool,
    centered: bool,
) -> kurbo::BezPath {
    let end = if constrain {
        constrained(mode, start, end)
    } else {
        end
    };
    let rect = draw_rect(start, end, centered);
    let (start, end) = (rect.origin(), Point::new(rect.x1, rect.y1));
    match mode {
        Mode::Oval => geometry::ellipse(start, end),
        _ => geometry::rectangle(start, end),
    }
}

fn draw_rect(start: Point, end: Point, centered: bool) -> Rect {
    if centered {
        let half = (end - start) / 2.0;
        Rect::from_points(start - half, start + half)
    } else {
        Rect::from_points(start, end)
    }
}

fn line_item(start: Point, end: Point, stroke: &str, opacity: Option<&str>, width: f64) -> Item {
    let mut node = Element::path(&geometry::line(start, end));
    node.set_paint_attr("fill", "none", None);
    if width > 0.0 {
        node.set_paint_attr("stroke", stroke, opacity);
        node.set("stroke-width", vector::format_num(width));
        node.set("stroke-linejoin", "round");
        node.set("stroke-linecap", "round");
    }
    Item::new(node)
}

fn painted_path(
    vector: &mut Vector,
    path: &kurbo::BezPath,
    fill: Paint,
    stroke: Paint,
    width: f64,
) -> Item {
    let mut node = Element::path(path);
    let (fill_val, fill_op) = vector.paint_parts(fill);
    node.set_paint_attr("fill", &fill_val, fill_op.as_deref());
    if width > 0.0 && !stroke.is_transparent() {
        let (stroke_val, stroke_op) = vector.paint_parts(stroke);
        node.set_paint_attr("stroke", &stroke_val, stroke_op.as_deref());
        node.set("stroke-width", vector::format_num(width));
        // Rectangle & Oval use sharp miter/butt corners (only Line uses round/round).
        node.set("stroke-linejoin", "miter");
        node.set("stroke-linecap", "butt");
    }
    Item::new(node)
}

fn snap_angle(delta: Vec2) -> Vec2 {
    let step = std::f64::consts::FRAC_PI_4;
    let angle = (delta.atan2() / step).round() * step;
    let direction = Vec2::from_angle(angle);
    direction * delta.dot(direction)
}

fn around(transform: Affine, origin: Point) -> Affine {
    Affine::translate(origin.to_vec2()) * transform * Affine::translate(-origin.to_vec2())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[derive(Default)]
    struct TestRuntime(Vec<Command>);

    impl Runtime for TestRuntime {
        fn send(&mut self, command: Command) {
            self.0.push(command);
        }
        fn poll(&mut self) -> Vec<Event> {
            Vec::new()
        }
        fn set_stage_rect(&mut self, _: Option<[f32; 4]>) {}
    }

    fn opaque_bitmap(x0: u32, y0: u32, width: u32, height: u32) -> Bitmap {
        let mut image = RgbaImage::new(ARTBOARD.width() as u32, ARTBOARD.height() as u32);
        for y in y0..y0 + height {
            for x in x0..x0 + width {
                image.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        Bitmap::from_image(image)
    }

    fn load_svg_costume(
        editor: &mut Editor,
        runtime: &mut TestRuntime,
        index: usize,
        asset_id: &str,
        svg: &str,
        center: [f64; 2],
    ) {
        let costume = Costume {
            asset_id: asset_id.into(),
            name: asset_id.into(),
            data_format: "svg".into(),
            rotation_center_x: center[0],
            rotation_center_y: center[1],
            ..Default::default()
        };
        editor.sync(Some(("sprite", index, &costume)), runtime);
        editor.on_event(&Event::CostumeAsset {
            target: "sprite".into(),
            index,
            asset_id: asset_id.into(),
            data_url: format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)),
        });
        editor.sync(Some(("sprite", index, &costume)), runtime);
    }

    #[test]
    fn stationary_rectangle_drag_reuses_scene_until_modifiers_change() {
        let mut editor = Editor {
            mode: Mode::Rectangle,
            ..Default::default()
        };
        let start = Point::new(480.0, 360.0);
        let end = Point::new(560.0, 400.0);
        let screen = egui::pos2(120.0, 80.0);
        editor.invalidate();
        editor.begin(
            start,
            GestureKind::Paint {
                points: vec![start],
                current: start,
                constrain: false,
                centered: false,
                line_start_hit: None,
                last_bitmap_point: start,
                stroke_mask: Vec::new(),
            },
        );
        editor.update_gesture(end, screen, egui::Modifiers::NONE);
        let preview = editor.shape_preview.clone().unwrap();
        let generation = editor.generation;
        editor.update_gesture(end, screen, egui::Modifiers::NONE);
        assert_eq!(editor.generation, generation);
        assert!(Arc::ptr_eq(
            editor.shape_preview.as_ref().unwrap(),
            &preview
        ));
        editor.update_gesture(end, screen, egui::Modifiers::SHIFT);
        assert_ne!(editor.generation, generation);
    }

    #[test]
    fn vector_text_exports_while_editing_and_groups_typing_by_pause() {
        let mut editor = Editor::default();
        let point = ARTBOARD.center();
        editor.active = Some(ActiveCostume {
            key: CostumeKey {
                target: "sprite".into(),
                index: 0,
                asset_id: "costume".into(),
            },
            loaded: true,
            full_name: "costume".into(),
            last_name: "costume".into(),
            pending_updates: VecDeque::new(),
        });
        editor.begin_text(point);
        let mut runtime = TestRuntime::default();

        for (time, text) in [(0.0, "A"), (0.5, "AB"), (1.6, "ABC")] {
            editor.text.as_mut().unwrap().text = text.into();
            editor.update_text(time);
            editor.flush(&mut runtime);
            let Some(Command::Raw { method, args_json }) = runtime.0.last() else {
                panic!("missing SVG update");
            };
            assert_eq!(method, "updateSvg");
            let args: serde_json::Value = serde_json::from_str(args_json).unwrap();
            assert!(args[1].as_str().unwrap().contains(text));
            assert_eq!(editor.text.as_ref().unwrap().item, Some(0));
        }
        assert_eq!(runtime.0.len(), 3);
        assert_eq!(editor.undo.len(), 2);

        editor.action(Action::Undo);
        let Document::Vector(vector) = &editor.document else {
            panic!("vector costume expected");
        };
        assert_eq!(vector.items[0].editable_text().unwrap().1, "AB");
        editor.action(Action::Undo);
        assert!(editor.is_empty_artwork());
    }

    #[test]
    fn bitmap_text_replaces_its_live_pixels_and_cancel_restores_the_costume() {
        let mut editor = Editor {
            document: Document::Bitmap(Bitmap::default()),
            fill: Paint::solid(Some(Color32::BLACK)),
            ..Default::default()
        };
        let before = editor.document.clone();
        editor.begin_text(ARTBOARD.center());
        editor.text.as_mut().unwrap().text = "Bitmap text".into();
        editor.update_text(0.0);
        assert!(editor.dirty);
        assert!(editor.has_text_selection());
        assert!(editor.document != before);

        editor.dirty = false;
        editor.text.as_mut().unwrap().text = "B".into();
        editor.update_text(0.25);
        let Some(floating) = &editor.floating else {
            panic!("missing floating text");
        };
        let Document::Bitmap(base) = &before else {
            panic!("bitmap costume expected");
        };
        assert_eq!(&floating.base, base);
        assert!(editor.dirty);
        assert_eq!(editor.undo.len(), 1);

        editor.dirty = false;
        editor.cancel();
        assert!(editor.document == before);
        assert!(editor.dirty);
        assert!(editor.undo.is_empty());
        assert!(editor.floating.is_none());
    }

    #[test]
    fn paste_offset_follows_the_disable_paste_offset_transitions() {
        // addons/disable-paste-offset/userscript.js:3-22 against
        // scratch-paint reducers/clipboard.js:20-32 (SET → 1, INCREMENT → +1, CLEAR → 0) and
        // hocs/copy-paste-hoc.jsx:83-84,97 (each paste moves the item 10 × pasteOffset px).
        let mut editor = Editor::default();

        // Addon not installed: ordinary Scratch behaviour, 0 then 10.
        assert_eq!(editor.next_paste_offset(), Vec2::ZERO);
        assert_eq!(editor.next_paste_offset(), Vec2::new(10.0, 10.0));

        // Enable: CLEAR → 0 and every paste stays at 0.
        editor.sync_paste_offset_addon(Some(true));
        assert_eq!(editor.next_paste_offset(), Vec2::ZERO);
        assert_eq!(editor.next_paste_offset(), Vec2::ZERO);

        // Disable: CLEAR then INCREMENT → the *next* paste takes exactly one default step.
        editor.sync_paste_offset_addon(Some(false));
        assert_eq!(editor.next_paste_offset(), Vec2::new(10.0, 10.0));
        assert_eq!(editor.next_paste_offset(), Vec2::new(20.0, 20.0));

        // Re-enable: CLEAR → 0 again (no stale counter).
        editor.sync_paste_offset_addon(Some(true));
        assert_eq!(editor.next_paste_offset(), Vec2::ZERO);

        // Late enable when the counter was advanced before load: CLEAR.
        let mut late = Editor {
            paste_offset_addon: None,
            paste_offset_count: 3,
            ..Default::default()
        };
        late.sync_paste_offset_addon(Some(true));
        assert_eq!(late.paste_offset_count, 0);
        assert_eq!(late.next_paste_offset(), Vec2::ZERO);
    }

    #[test]
    fn tool_defaults_apply_only_the_components_the_tool_resets() {
        // addons/default-costume-editor-color/userscript.js:56-100 (TOOL_INFO) and :236-285.
        let defaults = rw_addons::paint::PaintDefaults {
            fill: Color32::from_rgb(0x99, 0x66, 0xFF),
            stroke: Color32::BLACK,
            stroke_width: 4.0,
            persist_last_colors: true,
        };
        let mut editor = Editor {
            addon_defaults: Some(defaults),
            fill: Paint::solid(Some(Color32::RED)),
            stroke: Paint::solid(Some(Color32::GREEN)),
            stroke_width: 9.0,
            ..Default::default()
        };
        // BRUSH resets the fill but leaves the stroke/width alone.
        editor.mode = Mode::Select;
        editor.set_mode(Mode::Brush);
        assert_eq!(editor.fill.colors[0], Some(defaults.fill));
        assert_eq!(editor.stroke.colors[0], Some(Color32::GREEN));
        assert_eq!(editor.stroke_width, 9.0);

        // LINE resets the stroke to the default width and colour but keeps the fill.
        editor.fill = Paint::solid(Some(Color32::BLUE));
        editor.set_mode(Mode::Line);
        assert_eq!(editor.fill.colors[0], Some(Color32::BLUE));
        assert_eq!(editor.stroke.colors[0], Some(defaults.stroke));
        assert_eq!(editor.stroke_width, f64::from(defaults.stroke_width));

        // ERASER resets nothing.
        editor.fill = Paint::solid(Some(Color32::RED));
        editor.stroke = Paint::solid(Some(Color32::GREEN));
        editor.set_mode(Mode::Eraser);
        assert_eq!(editor.fill.colors[0], Some(Color32::RED));
        assert_eq!(editor.stroke.colors[0], Some(Color32::GREEN));
    }

    #[test]
    fn zero_stroke_default_becomes_one_for_line_tools() {
        // applyStrokeWidth(requiresNonZero) — userscript.js:143-147.
        let defaults = rw_addons::paint::PaintDefaults {
            fill: Color32::WHITE,
            stroke: Color32::BLACK,
            stroke_width: 0.0,
            persist_last_colors: true,
        };
        let mut editor = Editor {
            addon_defaults: Some(defaults),
            ..Default::default()
        };
        editor.set_mode(Mode::Select);
        editor.stroke_width = 5.0;
        editor.set_mode(Mode::Line);
        assert_eq!(editor.stroke_width, 1.0);
        // A rectangle is allowed a zero width stroke (it renders fill only), so it keeps 0.
        editor.set_mode(Mode::Rectangle);
        editor.stroke_width = 0.0;
        editor.set_mode(Mode::Rectangle);
        editor.set_mode(Mode::Select);
        editor.set_mode(Mode::Rectangle);
        assert_eq!(editor.stroke_width, 0.0);
    }

    #[test]
    fn persistence_records_the_last_valid_colour_and_width() {
        // addons/default-costume-editor-color/userscript.js:226-235.
        let defaults = rw_addons::paint::PaintDefaults {
            fill: Color32::WHITE,
            stroke: Color32::BLACK,
            stroke_width: 4.0,
            persist_last_colors: true,
        };
        let mut editor = Editor {
            addon_defaults: Some(defaults),
            ..Default::default()
        };
        editor.preview_style(ColorField::Fill, Paint::solid(Some(Color32::RED)));
        editor.commit_style();
        assert_eq!(editor.addon_defaults.unwrap().fill, Color32::RED);

        // A MIXED colour is not persisted (`isValidColorToPersist`), and neither is a null.
        editor.fill_mixed = true;
        editor.preview_style(ColorField::Fill, Paint::solid(Some(Color32::BLUE)));
        // preview clears mixed, so re-set it before committing to model the mixed state.
        editor.fill_mixed = true;
        editor.commit_style();
        assert_eq!(
            editor.addon_defaults.unwrap().fill,
            Color32::RED,
            "mixed must not persist"
        );

        editor.stroke_width = 12.0;
        editor.preview_style(ColorField::Stroke, Paint::solid(Some(Color32::GREEN)));
        editor.commit_style();
        let stored = editor.addon_defaults.unwrap();
        assert_eq!(stored.stroke, Color32::GREEN);
        assert_eq!(stored.stroke_width, 12.0);
    }

    #[test]
    fn outline_width_refreshes_only_for_a_changed_selection() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="360">
            <rect x="10" y="10" width="20" height="20" stroke="#000" stroke-width="2"/>
            <rect x="50" y="50" width="20" height="20" stroke="#000" stroke-width="4"/>
        </svg>"##;
        let vector = Vector::import(svg, (240.0, 180.0).into(), ARTBOARD).unwrap();
        let mut editor = Editor {
            document: Document::Vector(vector),
            ..Default::default()
        };
        editor.invalidate();

        assert!(editor.select_hit(0, false));
        assert_eq!(editor.stroke_width, 4.0);
        editor.outline_width(3.0);
        let style = vector::selection_style(editor.scene.as_deref().unwrap(), &[0]).unwrap();
        assert_eq!(style.width, Some(3.0));

        editor.outline_width(-1.0);
        assert_eq!(editor.stroke_width, 0.0);
        editor.outline_width(101.0);
        assert_eq!(editor.stroke_width, 100.0);
        editor.outline_width(3.0);

        // Re-clicking the same selection must keep the live width,
        // even when the scene reports a different width (e.g. after scaling the object).
        editor.transform(Affine::scale(2.0));
        editor.invalidate();
        assert!(editor.select_hit(0, false));
        assert_eq!(editor.stroke_width, 3.0);
        assert!(editor.select_hit(1, false));
        assert_eq!(editor.stroke_width, 8.0);
    }

    #[test]
    fn live_fill_change_survives_subsequent_typing_during_text_edit() {
        let original = Element::text(Point::new(100.0, 100.0), "Hi", "Sans Serif");
        let mut vector = Vector::default();
        vector.items.push(Item::new(original));
        let mut editor = Editor {
            document: Document::Vector(vector),
            ..Default::default()
        };
        editor.invalidate();
        assert!(editor.open_text_item(0));
        editor.style(ColorField::Fill, Paint::solid(Some(Color32::RED)));
        editor.text.as_mut().unwrap().text = "Hello".into();
        editor.update_text(0.0);
        editor.commit_text();
        let style = vector::selection_style(editor.scene.as_deref().unwrap(), &[0]).unwrap();
        assert_eq!(style.fill, Some(Paint::solid(Some(Color32::RED))));
    }

    #[test]
    fn font_preview_cancel_restores_original_font_without_losing_new_text() {
        let original = Element::text(Point::new(100.0, 100.0), "Test", "Sans Serif");
        let mut vector = Vector::default();
        vector.items.push(Item::new(original));
        let mut editor = Editor {
            document: Document::Vector(vector),
            selection: Selection::Vector(vec![0]),
            ..Default::default()
        };
        editor.invalidate();
        editor.preview_font("Marker");
        assert_eq!(editor.font, "Marker");
        editor.cancel_font_preview();
        assert_eq!(editor.font, "Sans Serif");
        let Document::Vector(vector) = &editor.document else {
            panic!("Vector costume expected");
        };
        assert_eq!(vector.items[0].editable_text().unwrap().2, "Sans Serif");
    }

    #[test]
    fn switching_to_text_mode_with_selected_text_clears_selection() {
        let original = Element::text(Point::new(100.0, 100.0), "Editable", "Serif");
        let mut vector = Vector::default();
        vector.items.push(Item::new(original));
        let mut editor = Editor {
            document: Document::Vector(vector),
            selection: Selection::Vector(vec![0]),
            mode: Mode::Select,
            ..Default::default()
        };
        editor.invalidate();
        editor.set_mode(Mode::Text);
        assert!(editor.text.is_none());
        assert!(editor.selection.is_empty());
    }

    #[test]
    fn edits_existing_vector_text_and_undo_restores_the_original_item() {
        let original = Element::text(Point::new(100.0, 100.0), "Original", "Serif");
        let mut vector = Vector::default();
        let mut item = Item::new(original);
        item.transform = Affine::translate((25.0, 10.0));
        let transform = item.transform;
        vector.items.push(item);
        let mut editor = Editor {
            document: Document::Vector(vector),
            ..Default::default()
        };
        editor.invalidate();

        let bounds = vector::bounds(editor.scene.as_deref().unwrap(), 0).unwrap();
        editor.begin_text(bounds.center());
        assert_eq!(editor.text.as_ref().unwrap().text, "Original");
        editor.text.as_mut().unwrap().text = "Edited\ntext".into();
        editor.update_text(0.0);
        editor.commit_text();

        let Document::Vector(vector) = &editor.document else {
            panic!("Vector costume expected");
        };
        assert_eq!(vector.items.len(), 1);
        assert_eq!(vector.items[0].transform, transform);
        assert_eq!(vector.items[0].editable_text().unwrap().1, "Edited\ntext");
        editor.action(Action::Undo);
        let Document::Vector(vector) = &editor.document else {
            panic!("Vector costume expected");
        };
        assert_eq!(vector.items[0].editable_text().unwrap().1, "Original");
    }

    #[test]
    fn resizing_the_artboard_preserves_costume_coordinates_and_rotation_center() {
        let board = Rect::new(0.0, 0.0, 1280.0, 960.0);
        let mut bitmap = Bitmap::default();
        bitmap.brush(
            &[ARTBOARD.center() + Vec2::new(20.0, -5.0)],
            3.0,
            Some(Color32::RED),
            false,
        );
        let (png, center, _) = bitmap.export().unwrap();
        let mut editor = Editor {
            document: Document::Bitmap(bitmap),
            ..Default::default()
        };

        editor.resize_board(board);
        let Document::Bitmap(bitmap) = editor.document else {
            panic!("Bitmap costume expected");
        };
        let (resized_png, resized_center, _) = bitmap.export().unwrap();
        assert_eq!(png, resized_png);
        assert_eq!(center, resized_center);
        assert_eq!(bitmap.board(), board);
    }

    #[test]
    fn moving_a_bitmap_selection_twice_restores_pixels_it_passed_over() {
        let mut bitmap = Bitmap::default();
        bitmap.brush(&[(20.0, 20.0).into()], 1.0, Some(Color32::RED), false);
        bitmap.brush(&[(30.0, 20.0).into()], 1.0, Some(Color32::BLUE), false);
        let mut editor = Editor {
            document: Document::Bitmap(bitmap),
            ..Editor::default()
        };
        editor.selection = Selection::Bitmap(Rect::new(20.0, 20.0, 21.0, 21.0));
        editor.transform(Affine::translate((10.0, 0.0)));
        editor.transform(Affine::translate((10.0, 0.0)));
        let Document::Bitmap(bitmap) = &editor.document else {
            unreachable!()
        };
        assert_eq!(bitmap.pixel((30.0, 20.0).into()), Some(Color32::BLUE));
        assert_eq!(bitmap.pixel((40.0, 20.0).into()), Some(Color32::RED));
    }

    #[test]
    fn draws_the_empty_editor_at_the_reference_viewport() {
        let ctx = egui::Context::default();
        let mut editor = Editor::default();
        let mut state = AppState::default();
        let mut runtime = TestRuntime::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            editor.show(ui, &mut state, &mut runtime, &Theme::default());
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
    }

    #[test]
    fn first_dango_view_fits_and_centers_the_artwork_after_import() {
        use crate::default_costume::{DANGO, ROTATION_CENTER};

        let mut editor = Editor::default();
        let mut runtime = TestRuntime::default();
        let costume = Costume {
            asset_id: "dango".into(),
            data_format: "svg".into(),
            rotation_center_x: ROTATION_CENTER.x,
            rotation_center_y: ROTATION_CENTER.y,
            ..Default::default()
        };
        // Paper view size in the 1280×720 TurboWarp audit fixture: the 469px-wide, 399px-tall
        // canvas-container (paint-editor.css:128-137) minus its 1px border and 1px paper-canvas inset
        // (paper-canvas.css:2-5). The fitted zoom is 1.11839 (the reference's checkerboard tile is
        // 8.9471px = 8 × 1.11839).
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(465.0, 395.0));
        editor.sync(Some(("sprite", 0, &costume)), &mut runtime);
        editor.fit(canvas);
        assert!(editor.fit_next, "fit must wait for the asset");
        editor.on_event(&Event::CostumeAsset {
            target: "sprite".into(),
            index: 0,
            asset_id: costume.asset_id.clone(),
            data_url: format!("data:image/svg+xml;base64,{}", STANDARD.encode(DANGO)),
        });
        editor.sync(Some(("sprite", 0, &costume)), &mut runtime);
        editor.fit(canvas);

        let bounds = editor.vector_artwork_bounds().unwrap();
        let expected = (f64::from(canvas.width()) / (ZOOM_FIT_PADDING * bounds.width()))
            .min(f64::from(canvas.height()) / (ZOOM_FIT_PADDING * bounds.height()));
        assert!((editor.view.zoom - expected).abs() < 0.001);
        assert!(editor.view.center.distance(bounds.center()) < 0.001);
        assert!(!editor.fit_next);
    }

    #[test]
    fn first_view_zooms_out_until_large_artwork_fits() {
        let svg = concat!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 960 720'>",
            "<rect width='960' height='720' fill='#4c97ff'/>",
            "</svg>",
        );
        let mut editor = Editor::default();
        let mut runtime = TestRuntime::default();
        let costume = Costume {
            asset_id: "large".into(),
            data_format: "svg".into(),
            rotation_center_x: 480.0,
            rotation_center_y: 360.0,
            ..Default::default()
        };
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(465.0, 395.0));
        editor.sync(Some(("sprite", 0, &costume)), &mut runtime);
        editor.on_event(&Event::CostumeAsset {
            target: "sprite".into(),
            index: 0,
            asset_id: costume.asset_id.clone(),
            data_url: format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)),
        });
        editor.sync(Some(("sprite", 0, &costume)), &mut runtime);
        editor.fit(canvas);

        let bounds = editor.vector_artwork_bounds().unwrap();
        assert!(editor.view.zoom < 0.5);
        assert!(
            editor.view.zoom * bounds.width()
                <= f64::from(canvas.width()) / ZOOM_FIT_PADDING + 0.001
        );
        assert!(
            editor.view.zoom * bounds.height()
                <= f64::from(canvas.height()) / ZOOM_FIT_PADDING + 0.001
        );
        assert!(editor.view.center.distance(bounds.center()) < 0.001);
    }

    #[test]
    fn switching_to_a_small_svg_fits_it_instead_of_keeping_the_old_view() {
        let large = concat!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='960' height='720' viewBox='0 0 960 720'>",
            "<rect width='960' height='720' fill='#4c97ff'/>",
            "</svg>",
        );
        let small = concat!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='56' height='31' viewBox='0 0 56 31'>",
            "<rect x='10' y='5' width='36' height='21' fill='#4c97ff' stroke='#000000' ",
            "stroke-width='4' stroke-linejoin='round'/>",
            "</svg>",
        );
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(465.0, 395.0));
        let mut editor = Editor::default();
        let mut runtime = TestRuntime::default();
        load_svg_costume(&mut editor, &mut runtime, 0, "large", large, [480.0, 360.0]);
        editor.fit(canvas);
        assert!(editor.view.zoom < DEFAULT_ZOOM);

        load_svg_costume(&mut editor, &mut runtime, 1, "small", small, [28.0, 15.5]);
        editor.fit(canvas);

        let bounds = editor.vector_artwork_bounds().unwrap();
        assert!((bounds.width() - 80.0).abs() < 0.001, "bounds={bounds:?}");
        let expected_width = f64::from(canvas.width()) / ZOOM_FIT_PADDING;
        assert!((editor.view.zoom * bounds.width() - expected_width).abs() < 0.001);
        assert!(editor.view.center.distance(bounds.center()) < 0.001);
    }

    #[test]
    fn first_view_zooms_small_bitmap_to_fill_most_of_the_canvas() {
        let mut editor = Editor {
            document: Document::Bitmap(opaque_bitmap(200, 100, 56, 31)),
            fit_next: true,
            ..Default::default()
        };
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(465.0, 395.0));
        editor.fit(canvas);

        let bounds = editor.artwork_bounds().unwrap();
        let expected_width = f64::from(canvas.width()) / ZOOM_FIT_PADDING;
        assert!((editor.view.zoom * bounds.width() - expected_width).abs() < 0.001);
        assert!(editor.view.zoom < DEFAULT_ZOOM * MAX_FIT_MAGNIFICATION);
        assert!(editor.view.center.distance(bounds.center()) < 0.001);
    }

    #[test]
    fn first_view_zoom_is_capped_for_a_tiny_bitmap() {
        let mut editor = Editor {
            document: Document::Bitmap(opaque_bitmap(200, 100, 4, 4)),
            fit_next: true,
            ..Default::default()
        };
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(465.0, 395.0));
        editor.fit(canvas);

        assert!((editor.view.zoom - DEFAULT_ZOOM * MAX_FIT_MAGNIFICATION).abs() < 0.001);
    }

    #[test]
    fn first_view_keeps_large_bitmap_zoomed_out_with_its_margin() {
        let mut editor = Editor {
            document: Document::Bitmap(opaque_bitmap(20, 40, 900, 600)),
            fit_next: true,
            ..Default::default()
        };
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(465.0, 395.0));
        editor.fit(canvas);

        let padded_width = 950.0;
        let ratio = DEFAULT_ZOOM * ZOOM_FIT_PADDING * padded_width / f64::from(canvas.width());
        assert!((editor.view.zoom - DEFAULT_ZOOM / ratio).abs() < 0.001);
        assert!(editor.view.zoom < DEFAULT_ZOOM);
    }

    #[test]
    fn requests_selected_asset_and_saves_edits_to_its_target() {
        let mut editor = Editor::default();
        let mut runtime = TestRuntime::default();
        let mut meta = Costume {
            asset_id: "current".into(),
            name: "costume1".into(),
            data_format: "svg".into(),
            rotation_center_x: 8.0,
            rotation_center_y: 8.0,
            ..Default::default()
        };
        editor.sync(Some(("sprite", 2, &meta)), &mut runtime);
        assert!(
            matches!(&runtime.0[0], Command::GetCostumeAsset { target, index: 2 } if target == "sprite")
        );
        let source =
            r#"<svg width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#;
        let data_url = format!("data:image/svg+xml;base64,{}", STANDARD.encode(source));
        editor.on_event(&Event::CostumeAsset {
            target: "sprite".into(),
            index: 2,
            asset_id: "stale".into(),
            data_url: data_url.clone(),
        });
        editor.sync(Some(("sprite", 2, &meta)), &mut runtime);
        assert!(!editor.ready());
        editor.on_event(&Event::CostumeAsset {
            target: "sprite".into(),
            index: 2,
            asset_id: "current".into(),
            data_url,
        });
        editor.sync(Some(("sprite", 2, &meta)), &mut runtime);
        assert!(editor.ready());

        editor.set_mode(Mode::Rectangle);
        editor.begin(
            (500.0, 380.0).into(),
            GestureKind::Paint {
                points: vec![(500.0, 380.0).into()],
                current: (520.0, 400.0).into(),
                constrain: false,
                centered: false,
                line_start_hit: None,
                last_bitmap_point: (500.0, 380.0).into(),
                stroke_mask: Vec::new(),
            },
        );
        editor.end_gesture();
        editor.flush(&mut runtime);
        let Command::Raw { method, args_json } = &runtime.0[1] else {
            panic!("missing SVG update")
        };
        assert_eq!(method, "updateSvg");
        let args: serde_json::Value = serde_json::from_str(args_json).unwrap();
        assert_eq!(args[0], 2);
        assert_eq!(args[4], "sprite");
        assert!(args[1].as_str().unwrap().contains("<path"));

        meta.asset_id = "edited".into();
        meta.rotation_center_x = args[2].as_f64().unwrap();
        meta.rotation_center_y = args[3].as_f64().unwrap();
        editor.on_event(&Event::TargetsUpdate {
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                costumes: vec![Costume::default(), Costume::default(), meta.clone()],
                ..Default::default()
            }],
            editing_target: Some("sprite".into()),
        });
        editor.sync(Some(("sprite", 2, &meta)), &mut runtime);
        assert_eq!(runtime.0.len(), 2);
        assert!(editor.can(Action::Undo));
    }

    #[test]
    fn external_history_record_ignores_unchanged_document() {
        let mut editor = Editor::default();
        editor.external_history = true;
        let before = editor.document.clone();
        editor.record(before);
        assert!(!editor.dirty);
    }

    #[test]
    fn switching_to_text_mode_with_empty_selection_does_not_panic() {
        let mut editor = Editor::default();
        editor.set_mode(Mode::Text);
        assert!(editor.mode == Mode::Text);
        assert!(editor.text.is_none());
    }

    #[test]
    fn line_polyline_join_close_and_fill_fills_interior_red() {
        let mut editor = Editor::default();
        editor.active = Some(ActiveCostume {
            key: CostumeKey {
                target: "s".into(),
                index: 0,
                asset_id: "a".into(),
            },
            loaded: true,
            full_name: "c".into(),
            last_name: "c".into(),
            pending_updates: VecDeque::new(),
        });
        editor.view = View {
            center: ARTBOARD.center(),
            zoom: 0.5,
        };
        editor.fill = Paint::solid(Some(Color32::from_rgb(0x99, 0x66, 0xff)));
        editor.stroke = Paint::solid(Some(Color32::BLACK));
        editor.stroke_width = 4.0;
        editor.set_mode(Mode::Line);

        let to_world = |sx: f64, sy: f64| -> Point {
            Point::new(480.0 + (sx - 526.5) * 2.0, 360.0 + (sy - 434.5) * 2.0)
        };
        let drags = [
            ((460.0, 380.0), (560.0, 380.0)),
            ((561.0, 381.0), (560.0, 480.0)),
            ((559.0, 481.0), (460.0, 480.0)),
            ((459.0, 479.0), (461.0, 381.0)),
        ];
        for ((x0, y0), (x1, y1)) in drags {
            let p0 = to_world(x0, y0);
            let p1 = to_world(x1, y1);
            let line_start_hit = if let Document::Vector(vector) = &editor.document {
                vector.snap_endpoint(p0, 6.0 / editor.view.zoom, None)
            } else {
                None
            };
            let start = line_start_hit.map_or(p0, |h| h.point);
            editor.begin(
                start,
                GestureKind::Paint {
                    points: vec![start],
                    current: start,
                    constrain: false,
                    centered: false,
                    line_start_hit,
                    last_bitmap_point: start,
                    stroke_mask: Vec::new(),
                },
            );
            editor.update_gesture(p1, egui::pos2(x1 as f32, y1 as f32), egui::Modifiers::NONE);
            editor.end_gesture();
        }
        let Document::Vector(v) = &editor.document else {
            panic!("vector");
        };
        assert_eq!(v.items.len(), 1);
        let (svg_before, _) = v.export(editor.scene.as_deref());
        assert!(
            svg_before.contains(" Z\""),
            "expected closed path: {svg_before}"
        );

        // Switch to Fill mode and verify Ctrl+A while color popover is open does NOT switch to Select.
        editor.set_mode(Mode::Fill);
        let ctx = egui::Context::default();
        let mut state = AppState::default();
        state.editing_target = Some("s".into());
        state.targets.push(rw_core::Target {
            id: "s".into(),
            costumes: vec![Costume {
                asset_id: "a".into(),
                name: "c".into(),
                data_format: "svg".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut runtime = TestRuntime::default();
        let theme = Theme::default();
        let detail_rect =
            egui::Rect::from_min_max(egui::pos2(153.0, 95.0), egui::pos2(779.0, 719.0));
        let run_frame = |editor: &mut Editor,
                         state: &mut AppState,
                         runtime: &mut TestRuntime,
                         events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(detail_rect));
                editor.show(&mut child, state, runtime, &theme);
            });
            out.textures_delta.clear();
        };
        let click = |editor: &mut Editor,
                     state: &mut AppState,
                     runtime: &mut TestRuntime,
                     x: f32,
                     y: f32| {
            let pos = egui::pos2(x, y);
            run_frame(editor, state, runtime, vec![egui::Event::PointerMoved(pos)]);
            run_frame(
                editor,
                state,
                runtime,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            run_frame(
                editor,
                state,
                runtime,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            run_frame(editor, state, runtime, vec![]);
        };
        run_frame(&mut editor, &mut state, &mut runtime, vec![]);
        // Open Fill popover, then send Ctrl+A BEFORE clicking hex input (simulating same-frame focus race)
        click(&mut editor, &mut state, &mut runtime, 210.0, 183.0);
        assert!(editor.popover_open);
        run_frame(
            &mut editor,
            &mut state,
            &mut runtime,
            vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
        );
        assert_eq!(
            editor.mode,
            Mode::Fill,
            "Ctrl+A while popover is open must not kick editor out of Fill mode"
        );
        // Close popover and fill interior red
        click(&mut editor, &mut state, &mut runtime, 740.0, 200.0);
        editor.fill = Paint::solid(Some(Color32::from_rgb(255, 0, 0)));
        click(&mut editor, &mut state, &mut runtime, 510.0, 430.0);
        let Document::Vector(v) = &editor.document else {
            panic!("vector");
        };
        let (svg_after, _) = v.export(editor.scene.as_deref());
        assert!(
            svg_after.contains(r##"fill="#ff0000""##),
            "after={svg_after}"
        );
    }

    /// `Cmd/Ctrl+V` must switch to a selection tool even when the clipboard is empty:
    /// `scratch-paint hocs/keyboard-shortcuts-hoc.jsx:88-90` calls `changeToASelectMode()`
    /// (":119-127") *before* `onPasteFromClipboard`, and `hocs/copy-paste-hoc.jsx:61-64` only
    /// returns after clearing the selection when there is nothing to paste. RustWarp's
    /// `Action::Paste` is gated on `clipboard.is_some()` (see `can`), so without the explicit
    /// switch the shortcut was a complete no-op in that case.
    #[test]
    fn paste_shortcut_switches_to_a_selection_mode_first() {
        let rect_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="360" viewBox="0 0 480 360"><rect x="140" y="100" width="200" height="160" fill="#9966ff"/></svg>"##;

        // Vector artwork: Brush/Line/Fill must all reach Select, and Reshape is kept.
        for (mode, expected) in [
            (Mode::Brush, Mode::Select),
            (Mode::Line, Mode::Select),
            (Mode::Fill, Mode::Select),
            (Mode::Text, Mode::Select),
            (Mode::Reshape, Mode::Reshape),
            (Mode::Select, Mode::Select),
        ] {
            let vector = Vector::import(rect_svg, (240.0, 180.0).into(), ARTBOARD).unwrap();
            let mut editor = Editor {
                document: Document::Vector(vector),
                mode,
                ..Default::default()
            };
            assert!(editor.clipboard.is_none(), "start from an empty clipboard");
            editor.paste_mode();
            assert_eq!(
                editor.mode, expected,
                "{mode:?} must reach {expected:?} for Cmd+V"
            );
        }

        // Bitmap artwork always switches to the bitmap select tool.
        for mode in [Mode::Brush, Mode::Eraser, Mode::Text, Mode::Line] {
            let mut editor = Editor {
                document: Document::Bitmap(Bitmap::new(ARTBOARD)),
                mode,
                ..Default::default()
            };
            editor.paste_mode();
            assert_eq!(
                editor.mode,
                Mode::Select,
                "{mode:?} must switch to Select for a bitmap"
            );
        }

        // With artwork on the clipboard the paste still inserts it in Select.
        let vector = Vector::import(rect_svg, (240.0, 180.0).into(), ARTBOARD).unwrap();
        let mut editor = Editor {
            document: Document::Vector(vector),
            view: View {
                center: ARTBOARD.center(),
                zoom: 0.5,
            },
            ..Default::default()
        };
        editor.invalidate();
        editor.selection = Selection::Vector(vec![0]);
        editor.action(Action::Copy);
        assert!(editor.clipboard.is_some());
        editor.selection = Selection::None;
        editor.paste_mode();
        editor.action(Action::Paste);
        let Document::Vector(vector) = &editor.document else {
            panic!("vector");
        };
        assert_eq!(vector.items.len(), 2, "paste must add the copied item");
    }

    #[test]
    fn cmd_a_in_text_mode_keeps_text_mode_and_creates_text_over_selected_shape() {
        let rect_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="360" viewBox="0 0 480 360"><rect x="140" y="100" width="200" height="160" fill="#9966ff" stroke="#000000" stroke-width="4"/></svg>"##;
        let vector = Vector::import(rect_svg, (240.0, 180.0).into(), ARTBOARD).unwrap();
        let mut editor = Editor {
            document: Document::Vector(vector),
            view: View {
                center: ARTBOARD.center(),
                zoom: 0.5,
            },
            mode: Mode::Text,
            ..Default::default()
        };
        editor.invalidate();

        // Simulate Cmd/Ctrl+A while in Mode::Text via Editor::keys
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            editor.keys(ui, ARTBOARD);
        });
        out.textures_delta.clear();
        assert_eq!(
            editor.mode,
            Mode::Text,
            "Cmd/Ctrl+A must preserve Mode::Text"
        );
        assert_eq!(editor.selection.items(), &[0]);
        assert!(!editor.has_text_selection());

        // Clicking inside the selected non-text rect starts a new TextEntry (deselecting the rect)
        editor.begin_text(ARTBOARD.center());
        assert!(editor.text.is_some());
        assert!(editor.selection.is_empty());
        editor.text.as_mut().unwrap().text = "OVER".into();
        editor.commit_text();

        let Document::Vector(v) = &editor.document else {
            panic!("vector");
        };
        let (svg, _) = v.export(editor.scene.as_deref());
        assert!(svg.contains("<text"), "expected <text> in svg={svg}");
        assert!(svg.contains("OVER"), "expected OVER in svg={svg}");

        // Also verify Bitmap Mode::Text stays in Mode::Text across Cmd/Ctrl+A
        let mut bit_editor = Editor {
            document: Document::Bitmap(Bitmap::default()),
            mode: Mode::Text,
            ..Default::default()
        };
        let input2 = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
            ..Default::default()
        };
        let mut out2 = ctx.run_ui(input2, |ui| {
            bit_editor.keys(ui, ARTBOARD);
        });
        out2.textures_delta.clear();
        assert_eq!(
            bit_editor.mode,
            Mode::Text,
            "Cmd/Ctrl+A must preserve Bitmap Mode::Text"
        );
    }

    /// Builds a Fill-mode vector editor from `svg`, centred on the artboard.
    fn fill_test_editor(svg: &str) -> Editor {
        let vector = Vector::import(svg, (240.0, 180.0).into(), ARTBOARD).unwrap();
        let mut editor = Editor {
            document: Document::Vector(vector),
            mode: Mode::Fill,
            fill: Paint::solid(Some(Color32::from_rgb(0, 128, 255))),
            ..Default::default()
        };
        editor.invalidate();
        editor
    }

    const CIRCLE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="360">
        <circle cx="240" cy="180" r="80" fill="#ff0000"/>
    </svg>"##;

    #[test]
    fn text_tool_clears_selection_so_the_first_click_starts_text() {
        let make_editor = || {
            let original = Element::text(Point::new(100.0, 100.0), "Editable", "Serif");
            let mut vector = Vector::default();
            vector.items.push(Item::new(original));
            let mut editor = Editor {
                document: Document::Vector(vector),
                selection: Selection::Vector(vec![0]),
                mode: Mode::Select,
                ..Default::default()
            };
            editor.invalidate();
            editor
        };

        let mut empty_click = make_editor();
        empty_click.set_mode(Mode::Text);
        assert!(empty_click.text.is_none());
        assert!(empty_click.selection.is_empty());
        empty_click.begin_text(Point::new(500.0, 500.0));
        assert!(empty_click.text.is_some());
        assert_eq!(empty_click.text.as_ref().and_then(|entry| entry.item), None);

        let mut text_click = make_editor();
        text_click.set_mode(Mode::Text);
        text_click.begin_text(Point::new(100.0, 100.0));
        assert_eq!(
            text_click.text.as_ref().and_then(|entry| entry.item),
            Some(0)
        );
    }

    #[test]
    fn switching_from_text_to_select_keeps_the_edited_text_selected() {
        // Bug #46: TurboWarp commits the text on tool switch but leaves it selected, so the blue
        // box appears in Select mode.
        let original = Element::text(Point::new(100.0, 100.0), "Editable", "Serif");
        let mut vector = Vector::default();
        vector.items.push(Item::new(original));
        let mut editor = Editor {
            document: Document::Vector(vector),
            selection: Selection::Vector(vec![0]),
            mode: Mode::Select,
            ..Default::default()
        };
        editor.invalidate();
        editor.set_mode(Mode::Text);
        assert!(editor.open_text_item(0));
        assert_eq!(editor.text.as_ref().and_then(|entry| entry.item), Some(0));

        editor.text.as_mut().unwrap().text = "Committed".into();
        editor.set_mode(Mode::Select);
        assert!(editor.text.is_none());
        assert_eq!(editor.selection.items(), &[0]);
        let Document::Vector(vector) = &editor.document else {
            panic!("vector costume expected");
        };
        assert_eq!(vector.items[0].editable_text().unwrap().1, "Committed");
    }

    #[test]
    fn switching_away_from_text_drops_a_text_that_was_emptied() {
        // The item is removed and nothing stays selected (TextTool "Remove invisible textboxes").
        let original = Element::text(Point::new(100.0, 100.0), "Existing", "Serif");
        let mut vector = Vector::default();
        vector.items.push(Item::new(original));
        let mut editor = Editor {
            document: Document::Vector(vector),
            selection: Selection::Vector(vec![0]),
            ..Default::default()
        };
        editor.invalidate();
        editor.set_mode(Mode::Text);
        assert!(editor.open_text_item(0));
        editor.text.as_mut().unwrap().text = String::new();
        editor.set_mode(Mode::Select);
        let Document::Vector(vector) = &editor.document else {
            panic!("vector costume expected");
        };
        assert!(vector.items.is_empty());
        assert!(editor.selection.is_empty());
    }

    #[test]
    fn selection_contours_follow_the_shape_outline() {
        // Bug #48: TurboWarp strokes each selected leaf's own path on top of the bounding box.
        let vector = Vector::import(CIRCLE_SVG, (240.0, 180.0).into(), ARTBOARD).unwrap();
        let editor = Editor {
            document: Document::Vector(vector),
            selection: Selection::Vector(vec![0]),
            ..Default::default()
        };
        let Document::Vector(vector) = &editor.document else {
            panic!("vector costume expected");
        };
        let contours = vector.selection_contours(&[0]);
        assert_eq!(contours.len(), 1);
        // The contour traces the circle itself, not its bounding box: mapping it to the artboard
        // gives the 2x-imported 160 project-unit radius, i.e. a 320x320 circle.
        let (path, transform) = &contours[0];
        let mut world = path.clone();
        world.apply_affine(*transform);
        let bounds = world.bounding_box();
        assert!((bounds.width() - 320.0).abs() < 2.0, "bounds={bounds:?}");
        assert!((bounds.height() - 320.0).abs() < 2.0, "bounds={bounds:?}");
        assert!(vector.bounds_only_selection(&[0]).is_empty());

        // Text falls back to its bounding box.
        let mut text_vector = Vector::default();
        text_vector.items.push(Item::new(Element::text(
            Point::new(100.0, 100.0),
            "Hi",
            "Serif",
        )));
        assert!(text_vector.selection_contours(&[0]).is_empty());
        assert_eq!(text_vector.bounds_only_selection(&[0]), vec![0]);
    }

    #[test]
    fn fill_hover_previews_the_click_result_without_touching_history() {
        // Bug #49: hovering a vector shape must show the post-fill colour before the click.
        let mut editor = fill_test_editor(CIRCLE_SVG);
        let center = ARTBOARD.center();
        let before = editor.document.clone();

        editor.preview_fill_hover(Some(center));
        assert!(editor.fill_preview.is_some());
        assert!(editor.fill_hover.is_some());
        assert_ne!(
            editor.document, before,
            "hover must visibly preview the fill"
        );
        assert!(
            editor.undo.is_empty(),
            "hover must not touch the undo stack"
        );
        assert!(!editor.dirty, "hover must not mark the costume dirty");

        // Leaving the item restores the original artwork.
        editor.preview_fill_hover(Some(Point::new(5.0, 5.0)));
        assert_eq!(editor.document, before);
        assert!(editor.fill_preview.is_none());

        // Leaving the canvas restores it too.
        editor.preview_fill_hover(Some(center));
        assert!(editor.fill_preview.is_some());
        editor.preview_fill_hover(None);
        assert_eq!(editor.document, before);

        // Moving to another tool drops the preview.
        editor.preview_fill_hover(Some(center));
        editor.set_mode(Mode::Select);
        assert_eq!(editor.document, before);
        assert!(editor.fill_preview.is_none());
    }

    #[test]
    fn clicking_a_previewed_shape_commits_it_as_one_undo_step() {
        let mut editor = fill_test_editor(CIRCLE_SVG);
        let center = ARTBOARD.center();
        let before = editor.document.clone();
        editor.preview_fill_hover(Some(center));
        let previewed = editor.document.clone();
        editor.fill_at(center, false);
        assert!(editor.fill_preview.is_none());
        assert_eq!(
            editor.document, previewed,
            "click commits what the hover showed"
        );
        assert_eq!(editor.undo.len(), 1);
        assert!(editor.dirty);
        assert_ne!(editor.document, before);
    }

    #[test]
    fn fill_hover_is_vector_only() {
        // scratch-paint helper/bit-tools/fill-tool.js has no onMouseMove, so bitmaps never preview.
        let mut editor = Editor {
            document: Document::Bitmap(Bitmap::default()),
            mode: Mode::Fill,
            ..Default::default()
        };
        let before = editor.document.clone();
        editor.preview_fill_hover(Some(ARTBOARD.center()));
        assert!(editor.fill_preview.is_none());
        assert!(editor.fill_hover.is_none());
        assert_eq!(editor.document, before);
    }
}
