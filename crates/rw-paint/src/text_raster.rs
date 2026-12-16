//! PointText layout and Canvas2D rasterization for the web costume editor.
//!
//! Canvas2D can measure and draw the browser's CJK, Arabic and emoji fallback fonts.
//! The selection uses typographic advances independently of the rendered glyph pixels.

use image::RgbaImage;
use kurbo::Rect;
#[cfg(target_arch = "wasm32")]
use kurbo::{Affine, Point};

use crate::{
    fonts::ProjectFonts,
    vector::{Element, Paint},
};

#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
};

#[cfg(target_arch = "wasm32")]
thread_local! {
    static REGISTERED: RefCell<HashMap<(String, usize), web_sys::FontFace>> = RefCell::new(HashMap::new());
    static PENDING: Cell<usize> = const { Cell::new(0) };
    static REPAINT_ON_FONT_LOAD: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn register_web_font(family: &str, bytes: &[u8]) {
    let key = (family.to_owned(), bytes.len());
    let already = REGISTERED.with_borrow(|set| set.contains_key(&key));
    if already {
        return;
    }
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    if let Ok(face) = web_sys::FontFace::new_with_u8_array(family, bytes) {
        let _ = document.fonts().add(&face);
        if let Ok(promise) = face.load() {
            PENDING.with(|pending| pending.set(pending.get() + 1));
            wasm_bindgen_futures::spawn_local(async move {
                let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                let remaining = PENDING.with(|pending| {
                    let remaining = pending.get() - 1;
                    pending.set(remaining);
                    remaining
                });
                let context = REPAINT_ON_FONT_LOAD.with_borrow_mut(|slot| {
                    if remaining == 0 {
                        slot.take()
                    } else {
                        slot.clone()
                    }
                });
                if let Some(ctx) = context {
                    ctx.request_repaint();
                }
            });
        }
        REGISTERED.with_borrow_mut(|set| {
            set.insert(key, face);
        });
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn font_state() -> (usize, usize) {
    (
        REGISTERED.with_borrow(HashMap::len),
        PENDING.with(Cell::get),
    )
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn font_state_for_canvas(ctx: &egui::Context) -> (usize, usize) {
    let state = font_state();
    if state.1 != 0 {
        REPAINT_ON_FONT_LOAD.with_borrow_mut(|slot| *slot = Some(ctx.clone()));
    }
    state
}

/// Returns true when a `<text>` element should be rasterized via browser Canvas2D instead of
/// `usvg`'s embedded Latin-only fontdb (CJK/Arabic/non-Latin, system fonts, bold weight).
#[cfg(target_arch = "wasm32")]
pub(crate) fn needs_browser_text(elem: &Element, project: &ProjectFonts) -> bool {
    if elem.tag_name() != "text" {
        return false;
    }
    let text = elem.text_content_pub();
    if text.chars().any(|c| (c as u32) > 0x024F) {
        return true;
    }
    if let Some(weight) = elem.property_pub("font-weight")
        && is_bold_weight(weight)
    {
        return true;
    }
    if let Some(family) = elem.property_pub("font-family") {
        let trimmed = family.trim().trim_matches(|c| c == '"' || c == '\'');
        if project.is_system_font(trimmed)
            || crate::fonts::CJK_FAMILIES
                .iter()
                .any(|&(_, f)| f == family || f == trimmed)
        {
            return true;
        }
    }
    false
}

#[cfg(target_arch = "wasm32")]
fn is_bold_weight(weight: &str) -> bool {
    let w = weight.trim();
    w.eq_ignore_ascii_case("bold")
        || w.eq_ignore_ascii_case("bolder")
        || w.parse::<u16>().is_ok_and(|n| n >= 600)
}

// scratch-paint helper/tools/text-tool.js:253-260
pub(crate) const TOOL_LEADING_RATIO: f64 = 46.15 / 40.0;
const BASELINE_RATIO: f64 = 0.75; // paper-full.js:11576

// @turbowarp/paper 0.13.0 paper-full.js:11565-11577 (PointText measured bounds).
pub(crate) fn measured_bounds(elem: &Element, width: f64) -> Rect {
    let origin = elem.text_origin();
    let leading = elem.text_leading(elem.text_size());
    let text = elem.text_content_pub();
    let lines = text.split('\n').count();
    let x = origin.x
        - match elem.property_pub("text-anchor") {
            Some("middle") => width / 2.0,
            Some("end") => width,
            _ => 0.0,
        };
    let y = origin.y - baseline_offset(leading);
    Rect::new(x, y, x + width, y + lines as f64 * leading)
}

pub(crate) fn baseline_offset(leading: f64) -> f64 {
    BASELINE_RATIO * leading
}

#[cfg(target_arch = "wasm32")]
fn canvas_font(elem: &Element) -> String {
    let size = elem.text_size();
    let family = crate::fonts::canvas_family(elem.property_pub("font-family"));
    let weight = elem.property_pub("font-weight").unwrap_or("normal");
    let style = elem.property_pub("font-style").unwrap_or("normal");
    format!("{style} {weight} {size}px {family}")
}

#[cfg(target_arch = "wasm32")]
fn canvas_context(
    readback: bool,
) -> Option<(
    web_sys::HtmlCanvasElement,
    web_sys::CanvasRenderingContext2d,
)> {
    use wasm_bindgen::JsCast as _;
    let document = web_sys::window()?.document()?;
    let canvas = document
        .create_element("canvas")
        .ok()?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .ok()?;
    let attrs = web_sys::ContextAttributes2d::new();
    attrs.set_will_read_frequently(readback);
    let ctx = canvas
        .get_context_with_context_options("2d", &attrs)
        .ok()??
        .dyn_into()
        .ok()?;
    Some((canvas, ctx))
}

/// The scratch canvas used for measuring and for `rasterize_text_element`.
///
/// `document.create_element("canvas")` allocates a DOM node and a backing store every call; the
/// element and its 2D context are reusable, so keep one per thread and only resize it. The
/// context is created with `willReadFrequently` because the raster path always calls
/// `getImageData`, and the extra readback flag costs nothing on the measure-only path.
#[cfg(target_arch = "wasm32")]
struct ScratchCanvas {
    canvas: web_sys::HtmlCanvasElement,
    ctx: web_sys::CanvasRenderingContext2d,
}

#[cfg(target_arch = "wasm32")]
fn scratch_canvas() -> Option<(
    web_sys::HtmlCanvasElement,
    web_sys::CanvasRenderingContext2d,
)> {
    thread_local! {
        static SCRATCH: RefCell<Option<ScratchCanvas>> = const { RefCell::new(None) };
    }
    SCRATCH.with_borrow_mut(|slot| {
        if slot.is_none() {
            let (canvas, ctx) = canvas_context(true)?;
            *slot = Some(ScratchCanvas { canvas, ctx });
        }
        let scratch = slot.as_ref()?;
        // `web_sys` handles are refcounted JS object references, so this is a pointer bump, not a
        // DOM copy.
        Some((scratch.canvas.clone(), scratch.ctx.clone()))
    })
}

/// Resets every piece of 2D state a previous draw may have left behind (transform, alpha, font,
/// styles, alignment, RTL direction or line caps) so nothing leaks between draws.
#[cfg(target_arch = "wasm32")]
fn reset_scratch_state(ctx: &web_sys::CanvasRenderingContext2d) {
    let _ = ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
    ctx.set_global_alpha(1.0);
    ctx.set_font("10px sans-serif");
    ctx.set_text_align("left");
    ctx.set_text_baseline("alphabetic");
    ctx.set_line_width(1.0);
    ctx.set_line_join("miter");
    ctx.set_line_cap("butt");
    ctx.set_fill_style_str("#000000");
    ctx.set_stroke_style_str("#000000");
    let _ = js_sys::Reflect::set(
        ctx.as_ref(),
        &wasm_bindgen::JsValue::from_str("direction"),
        &wasm_bindgen::JsValue::from_str("ltr"),
    );
}

/// Resizes the scratch canvas to `width × height`, clears the backing store and resets the 2D
/// state so no transform, style, alignment or RTL direction leaks between draws.
#[cfg(target_arch = "wasm32")]
fn prepare_scratch(
    canvas: &web_sys::HtmlCanvasElement,
    ctx: &web_sys::CanvasRenderingContext2d,
    width: u32,
    height: u32,
) {
    let resized = canvas.width() != width || canvas.height() != height;
    if canvas.width() != width {
        canvas.set_width(width);
    }
    if canvas.height() != height {
        canvas.set_height(height);
    }
    reset_scratch_state(ctx);
    // A size assignment yields a transparent backing store; an unchanged one still holds the
    // previous draw's pixels, which must not show through the next text.
    if !resized {
        ctx.clear_rect(0.0, 0.0, f64::from(width), f64::from(height));
    }
}

/// Measured advance widths for point texts.
#[cfg(target_arch = "wasm32")]
struct WidthCache {
    registered: usize,
    pending: usize,
    widths: HashMap<(String, u64, String), f64>,
}

#[cfg(target_arch = "wasm32")]
impl WidthCache {
    /// Empties the cache when the web-font state moved (advances change as fonts arrive) or the
    /// cache grew past its bound.
    fn prepare(&mut self, state: (usize, usize)) {
        if self.registered != state.0 || self.pending != state.1 || self.widths.len() >= 256 {
            self.widths.clear();
            self.registered = state.0;
            self.pending = state.1;
        }
    }

    fn matches(&self, state: (usize, usize)) -> bool {
        self.registered == state.0 && self.pending == state.1
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn measured_width(elem: &Element) -> Option<f64> {
    // `selection_bounds()` walks the whole artwork and asks for every point text's width, so the
    // same layout can be measured ten times in one frame. Cache `(font, size bits, text)`; the
    // cache is dropped whenever the web-font state changes because advances shift as fonts load.
    thread_local! {
        static WIDTHS: RefCell<WidthCache> = RefCell::new(WidthCache {
            registered: 0,
            pending: 0,
            widths: HashMap::new(),
        });
    }
    let state = font_state();
    let key = (canvas_font(elem), elem.text_size().to_bits(), elem.text_content_pub());

    if let Some(width) = WIDTHS.with_borrow(|cache| {
        if cache.matches(state) {
            cache.widths.get(&key).copied()
        } else {
            None
        }
    }) {
        return Some(width);
    }

    let width = {
        let (_, ctx) = scratch_canvas()?;
        // The scratch context is shared with the raster path, which may leave `direction: rtl`
        // or a transformed state behind; measurement must start from a clean context.
        reset_scratch_state(&ctx);
        ctx.set_font(&key.0);
        key.2.split('\n').try_fold(0.0_f64, |width, line| {
            Some(width.max(ctx.measure_text(line).ok()?.width()))
        })?
    };

    WIDTHS.with_borrow_mut(|cache| {
        cache.prepare(state);
        cache.widths.insert(key, width);
    });
    Some(width)
}

#[cfg(target_arch = "wasm32")]
fn has_rtl_chars(s: &str) -> bool {
    s.chars().any(|c| {
        let cp = c as u32;
        matches!(cp, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
    })
}

/// LRU cache of rasterized `<text>` data URLs, keyed by serialized element + font state +
/// viewport.
#[cfg(target_arch = "wasm32")]
struct TextCache {
    entries: HashMap<String, (String, Rect)>,
    /// Insertion/usage order, oldest first, for LRU eviction.
    order: VecDeque<String>,
}

/// Rasterize an SVG `<text>` element into a PNG data URL + tight logical `Rect`.
///
/// The result is cached by serialized element + font state + viewport in a small LRU so redrawing
/// unchanged text (every frame while another property changes) never re-invokes Canvas2D.
#[cfg(target_arch = "wasm32")]
pub(crate) fn rasterize_text_data_url(
    elem: &Element,
    resources: &[Element],
    viewport: Option<(Affine, Rect)>,
) -> Option<(String, Rect)> {
    /// Maximum number of rasterized texts kept. Matches the old ring-buffer bound.
    const CACHE_LIMIT: usize = 64;

    thread_local! {
        static CACHE: RefCell<TextCache> = RefCell::new(TextCache {
            entries: HashMap::new(),
            order: VecDeque::new(),
        });
    }

    let mut key = String::new();
    elem.write_pub(&mut key);
    key.push_str(&format!("@{:?}:{viewport:?}", font_state()));
    // Include referenced gradient resource if any
    for prop in ["fill", "stroke"] {
        if let Some(val) = elem.property_pub(prop)
            && let Some(id) = extract_url_id(val)
            && let Some(res) = resources.iter().find(|r| r.id_matches(id))
        {
            res.write_pub(&mut key);
        }
    }

    if let Some(hit) = CACHE.with_borrow_mut(|cache| {
        let hit = cache.entries.get(&key).cloned()?;
        // Refresh recency so the LRU keeps entries that are still on screen.
        if let Some(position) = cache.order.iter().position(|cached| cached == &key)
            && let Some(touched) = cache.order.remove(position)
        {
            cache.order.push_back(touched);
        }
        Some(hit)
    }) {
        return Some(hit);
    }

    let (img, rect) = rasterize_text_element(elem, resources, viewport)?;
    let png = crate::bitmap::png_bytes(&img).ok()?;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let url = format!("data:image/png;base64,{}", STANDARD.encode(&png));

    CACHE.with_borrow_mut(|cache| {
        // The lookup above already missed, so this key is new: evict the oldest entries first.
        while cache.entries.len() >= CACHE_LIMIT {
            let Some(oldest) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&oldest);
        }
        cache.order.push_back(key.clone());
        cache.entries.insert(key, (url.clone(), rect));
    });

    Some((url, rect))
}

#[cfg(target_arch = "wasm32")]
fn extract_url_id(value: &str) -> Option<&str> {
    let inner = value.trim().strip_prefix("url(")?.strip_suffix(')')?.trim();
    inner
        .trim_matches(|c| c == '"' || c == '\'')
        .strip_prefix('#')
}

/// One entry of the bitmap-text raster cache.
#[cfg(target_arch = "wasm32")]
#[derive(PartialEq, Eq)]
struct BitmapTextKey {
    x: u64,
    y: u64,
    text: String,
    font: String,
    size: u64,
    paint: [Option<[u8; 4]>; 2],
    gradient: u8,
}

/// Recently rasterized bitmap texts; tiny because typing invalidates the previous entry anyway.
#[cfg(target_arch = "wasm32")]
struct BitmapTextCache {
    registered: usize,
    pending: usize,
    entries: VecDeque<(BitmapTextKey, RgbaImage, Rect)>,
}

#[cfg(target_arch = "wasm32")]
impl BitmapTextCache {
    /// Small bound: typing replaces the previous entry anyway, and each value is a full RGBA tile.
    const LIMIT: usize = 8;
    /// Skip caching pathological rasters (a full float: text is bounded by its ink crop, so this
    /// only excludes absurd inputs and keeps the cache from pinning hundreds of MB).
    const MAX_PIXELS: u64 = 4_000_000;

    fn matches(&self, state: (usize, usize)) -> bool {
        self.registered == state.0 && self.pending == state.1
    }

    fn get(&self, state: (usize, usize), key: &BitmapTextKey) -> Option<(RgbaImage, Rect)> {
        if !self.matches(state) {
            return None;
        }
        self.entries
            .iter()
            .find(|(cached, _, _)| cached == key)
            .map(|(_, image, rect)| (image.clone(), *rect))
    }

    fn insert(
        &mut self,
        state: (usize, usize),
        key: BitmapTextKey,
        image: RgbaImage,
        rect: Rect,
    ) {
        if u64::from(image.width()) * u64::from(image.height()) > Self::MAX_PIXELS {
            return;
        }
        if !self.matches(state) || self.entries.len() >= Self::LIMIT {
            self.entries.clear();
            self.registered = state.0;
            self.pending = state.1;
        }
        self.entries.push_back((key, image, rect));
    }
}

/// Rasterize a Bitmap text entry directly via browser Canvas2D (on wasm32) or `None` on native
/// (where native falls back to `usvg` with `load_system_fonts()`).
///
/// While typing, the floating bitmap text is re-rendered whenever *any* tool property changes, so
/// an unchanged `(anchor, text, font, size, paint)` hits a small cache instead of invoking Canvas2D
/// `getImageData` again.
#[cfg(target_arch = "wasm32")]
pub(crate) fn rasterize_bitmap_text(
    point: kurbo::Point,
    text: &str,
    font: &str,
    size: f64,
    paint: Paint,
    _project: &ProjectFonts,
) -> Option<(RgbaImage, Rect)> {
    thread_local! {
        static CACHE: RefCell<BitmapTextCache> = RefCell::new(BitmapTextCache {
            registered: 0,
            pending: 0,
            entries: VecDeque::new(),
        });
    }

    let state = font_state();
    let key = BitmapTextKey {
        x: point.x.to_bits(),
        y: point.y.to_bits(),
        text: text.to_owned(),
        font: font.to_owned(),
        size: size.to_bits(),
        paint: paint.colors.map(|color| color.map(|c| c.to_array())),
        gradient: match paint.gradient {
            crate::vector::Gradient::Solid => 0,
            crate::vector::Gradient::Horizontal => 1,
            crate::vector::Gradient::Vertical => 2,
            crate::vector::Gradient::Radial => 3,
        },
    };

    if let Some(hit) = CACHE.with_borrow(|cache| cache.get(state, &key)) {
        return Some(hit);
    }

    let mut node = Element::text_with_size(point, text, font, size);
    let mut dummy_resources = Vec::new();
    match paint.gradient {
        crate::vector::Gradient::Solid => {
            if let Some(c) = paint.colors[0] {
                node.set("fill", crate::vector::color_hex(c));
                if c.a() < 255 {
                    node.set("fill-opacity", (f64::from(c.a()) / 255.0).to_string());
                }
            } else {
                node.set("fill", "none");
            }
        }
        _ => {
            let mut vec = crate::vector::Vector::default();
            let fill_ref = vec.paint(paint);
            node.set("fill", fill_ref);
            dummy_resources = vec.resources_clone();
        }
    }
    let (image, rect) = rasterize_text_element(&node, &dummy_resources, None)?;
    CACHE.with_borrow_mut(|cache| cache.insert(state, key, image.clone(), rect));
    Some((image, rect))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn rasterize_bitmap_text(
    _point: kurbo::Point,
    _text: &str,
    _font: &str,
    _size: f64,
    _paint: Paint,
    _project: &ProjectFonts,
) -> Option<(RgbaImage, Rect)> {
    None
}

#[cfg(target_arch = "wasm32")]
fn rasterize_text_element(
    elem: &Element,
    resources: &[Element],
    viewport: Option<(Affine, Rect)>,
) -> Option<(RgbaImage, Rect)> {
    let text = elem.text_content_pub();
    if text.is_empty() {
        return None;
    }
    let Point { x, y } = elem.text_origin();
    let css_font = canvas_font(elem);
    let line_height = elem.text_leading(elem.text_size());
    let canvas_align = match elem.property_pub("text-anchor") {
        Some("middle") => "center",
        Some("end") => "right",
        _ => "left",
    };
    let (canvas, ctx) = scratch_canvas()?;
    // Measure with a clean context; there is no need to resize the canvas just to measure.
    reset_scratch_state(&ctx);
    let set_text_style = || {
        ctx.set_font(&css_font);
        ctx.set_text_baseline("alphabetic");
        ctx.set_text_align(canvas_align);
        // Reset RTL explicitly: the scratch context is reused, so a previous right-to-left draw
        // would otherwise leave `direction: rtl` and mirror this one.
        let _ = js_sys::Reflect::set(
            ctx.as_ref(),
            &wasm_bindgen::JsValue::from_str("direction"),
            &wasm_bindgen::JsValue::from_str(if has_rtl_chars(&text) { "rtl" } else { "ltr" }),
        );
    };
    set_text_style();

    let lines: Vec<&str> = text.split('\n').collect();
    let mut ink: Option<Rect> = None;
    for (i, line) in lines.iter().enumerate() {
        let ly = y + (i as f64) * line_height;
        let metrics = ctx.measure_text(line).ok()?;
        // Ink bounds are only used to crop the raster. Paper's selection uses measured_bounds.
        let rect = Rect::new(
            x - metrics.actual_bounding_box_left(),
            ly - metrics.actual_bounding_box_ascent(),
            x + metrics.actual_bounding_box_right(),
            ly + metrics.actual_bounding_box_descent(),
        );
        if rect.width() > 0.0 && rect.height() > 0.0 {
            ink = Some(ink.map_or(rect, |bounds| bounds.union(rect)));
        }
    }
    let ink = ink?;
    let stroke_width = elem
        .property_pub("stroke-width")
        .and_then(|value| crate::vector::parse_css_length(value, 0.0))
        .unwrap_or(0.0);
    let has_stroke = elem
        .property_pub("stroke")
        .is_some_and(|s| !s.eq_ignore_ascii_case("none") && !s.is_empty())
        && stroke_width > 0.0;
    let stroke_pad = if has_stroke { stroke_width } else { 0.0 };
    let ink = ink.inflate(stroke_pad, stroke_pad);

    let (transform, clip) = viewport.unwrap_or((
        Affine::IDENTITY,
        Rect::new(
            ink.x0.floor(),
            ink.y0.floor(),
            ink.x0.floor() + 4096.0,
            ink.y0.floor() + 4096.0,
        ),
    ));
    // Keep a device pixel for antialiasing and crop to the actual visible backing store.
    let pixels = transform.transform_rect_bbox(ink).inflate(1.0, 1.0);
    let rect = Rect::new(
        pixels.x0.floor(),
        pixels.y0.floor(),
        pixels.x1.ceil(),
        pixels.y1.ceil(),
    )
    .intersect(clip);
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let px_w = rect.width() as u32;
    let px_h = rect.height() as u32;
    if px_w == 0 || px_h == 0 {
        return None;
    }
    prepare_scratch(&canvas, &ctx, px_w, px_h);
    let [a, b, c, d, x_px, y_px] = transform.as_coeffs();
    ctx.set_transform(a, b, c, d, x_px - rect.x0, y_px - rect.y0)
        .ok()?;
    set_text_style();

    let fill_str = elem.property_pub("fill").unwrap_or("#000000");
    let fill_opacity: f64 = elem
        .property_pub("fill-opacity")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.0);
    let elem_opacity: f64 = elem
        .property_pub("opacity")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.0);

    if has_stroke {
        let stroke_str = elem.property_pub("stroke").unwrap_or("#000000");
        let stroke_opacity: f64 = elem
            .property_pub("stroke-opacity")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0);
        ctx.set_global_alpha((stroke_opacity * elem_opacity).clamp(0.0, 1.0));
        ctx.set_line_width(stroke_width);
        ctx.set_line_join("round");
        ctx.set_line_cap("round");
        apply_canvas_style(&ctx, stroke_str, resources, ink, true);
        for (i, line) in lines.iter().enumerate() {
            let ly = y + (i as f64) * line_height;
            let _ = ctx.stroke_text(line, x, ly);
        }
    }

    if !fill_str.eq_ignore_ascii_case("none") {
        ctx.set_global_alpha((fill_opacity * elem_opacity).clamp(0.0, 1.0));
        apply_canvas_style(&ctx, fill_str, resources, ink, false);
        for (i, line) in lines.iter().enumerate() {
            let ly = y + (i as f64) * line_height;
            let _ = ctx.fill_text(line, x, ly);
        }
    }

    let data = ctx
        .get_image_data(0.0, 0.0, f64::from(px_w), f64::from(px_h))
        .ok()?
        .data()
        .0;
    let img = RgbaImage::from_raw(px_w, px_h, data)?;
    Some((img, rect))
}

#[cfg(target_arch = "wasm32")]
fn apply_canvas_style(
    ctx: &web_sys::CanvasRenderingContext2d,
    paint_str: &str,
    resources: &[Element],
    rect: Rect,
    is_stroke: bool,
) {
    if let Some(id) = extract_url_id(paint_str)
        && let Some(grad) = resources.iter().find(|r| r.id_matches(id))
    {
        let canvas_grad = if grad.tag_name() == "radialGradient" {
            let cx = rect.center().x;
            let cy = rect.center().y;
            let r = (rect.width().max(rect.height()) / 2.0).max(1.0);
            ctx.create_radial_gradient(cx, cy, 0.0, cx, cy, r).ok()
        } else {
            let vertical = grad.get_pub("y2").is_some_and(|v| v != "0%" && v != "0");
            if vertical {
                Some(ctx.create_linear_gradient(rect.x0, rect.y0, rect.x0, rect.y1))
            } else {
                Some(ctx.create_linear_gradient(rect.x0, rect.y0, rect.x1, rect.y0))
            }
        };
        if let Some(canvas_grad) = canvas_grad {
            for (offset, color) in grad.gradient_stops_pub() {
                let _ = canvas_grad.add_color_stop(offset as f32, &color);
            }
            if is_stroke {
                ctx.set_stroke_style_canvas_gradient(&canvas_grad);
            } else {
                ctx.set_fill_style_canvas_gradient(&canvas_grad);
            }
            return;
        }
    }
    if is_stroke {
        ctx.set_stroke_style_str(paint_str);
    } else {
        ctx.set_fill_style_str(paint_str);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_text_bounds_use_advance_baseline_and_leading() {
        let mut elem = Element::text(kurbo::Point::new(200.0, 150.0), "Hi\n\nthere", "Sans Serif");
        elem.set("text-anchor", "middle");
        let bounds = measured_bounds(&elem, 60.0);
        assert_eq!(bounds.x0, 170.0);
        assert_eq!(bounds.x1, 230.0);
        assert!((bounds.y0 - 115.3875).abs() < 1e-8);
        assert!((bounds.height() - 138.45).abs() < 1e-8);
    }
}
