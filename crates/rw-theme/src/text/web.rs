//! Browser text rasterization.
//!
//! Runs are shaped, measured and rasterized by Chromium's Canvas2D text stack — the same Skia
//! glyph pipeline that paints the reference TurboWarp DOM/SVG text — and then composited by
//! egui. The invariants that keep the result pixel-comparable with the reference:
//!
//! - Coverage comes from a **CPU-backed** canvas (`willReadFrequently`), so masks are generated
//!   by the rasterizer the reference's raster tiles use, and every run is rasterized by the same
//!   pipeline (see [`Canvas::new`]).
//! - Runs are rasterized at the **device** size: [`super::paint`] keeps the CSS font size and
//!   applies `set_transform(scale)` with `scale = pixels_per_point`; the atlas callers
//!   (`super::rasterize_atlas_batch`) multiply zoom × DPR into the font size and pass
//!   `AtlasDraw::scale = 1`.
//! - The baseline is snapped to a **whole device row** (`pixel_phase_y`): Blink pixel-snaps
//!   horizontal text vertically, so a fractional baseline would smear every glyph.
//! - Horizontal position keeps a **1/64 device-pixel** phase (`X_PHASES`), Blink's `LayoutUnit`
//!   resolution, so at DPR 1 the tile is rasterized at the exact fractional origin the reference
//!   DOM text uses rather than a rounded one (PR #201); the tile itself is blitted on whole
//!   device pixels.
//! - Chromium's DOM shaper keeps kern pairs that cross a space. Both coverage modes draw
//!   words at the cached DOM caret positions for the run (PR #220).
//! - Tiles hold **premultiplied sRGB** texels (`ColorImage::from_rgba_unmultiplied`) and are
//!   sampled with `TextureOptions::NEAREST` 1:1 at device scale, so egui's gamma-space
//!   `src + dst * (1 - alpha)` blend reproduces Skia's 8-bit sRGB coverage blend: no
//!   linear-space blending and no bilinear softness.
//! - Text on an opaque surface uses [`super::paint_opaque`] instead, which lets Chromium add LCD
//!   subpixel coverage (see `opaque.rs`).

use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc};

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use unicode_segmentation::UnicodeSegmentation as _;
use wasm_bindgen::JsCast as _;
use web_sys::{
    CanvasRenderingContext2d, ContextAttributes2d, FontFace, HtmlCanvasElement, TextMetrics,
};

use super::{CostumeFont, Font, RunMetrics, TextStyle, Weight};

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    type CanvasDirectionExt;

    #[wasm_bindgen(method, setter = direction)]
    fn set_direction(this: &CanvasDirectionExt, value: &str);

    /// `CanvasRenderingContext2D.letterSpacing` — CSS `letter-spacing` for canvas text.
    /// Not bound by `web-sys` 0.3.107 yet, so it shares this extern block with `direction`.
    type CanvasLetterSpacingExt;

    #[wasm_bindgen(method, setter = letterSpacing)]
    fn set_letter_spacing(this: &CanvasLetterSpacingExt, value: &str);
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct RunKey {
    text: String,
    font: Font,
    weight: Weight,
    italic: bool,
    kana_language: Option<String>,
    size: u32,
    letter_spacing: u32,
    rtl: bool,
}

impl RunKey {
    fn new(text: &str, style: TextStyle) -> Self {
        Self {
            text: text.to_owned(),
            font: style.font,
            weight: style.weight,
            italic: style.italic,
            kana_language: kana_language(text, style),
            size: style.size.to_bits(),
            letter_spacing: style.letter_spacing.to_bits(),
            rtl: style.resolved_direction().is_rtl(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextureKey {
    // Text, font, spacing and direction also determine the cached DOM word offsets.
    run: RunKey,
    color: Color32,
    scale: u32,
    phase: [u8; 2],
}

#[derive(Clone)]
struct RunTexture {
    handle: TextureHandle,
    offset: [i32; 2],
}

type TextureCache = super::TextTiles<TextureKey, RunTexture>;

#[derive(Clone, Copy)]
struct Measurements {
    metrics: RunMetrics,
    ink_left: f64,
    ink_right: f64,
    ink_ascent: f64,
    ink_descent: f64,
}

struct PositionedSpan {
    bytes: Range<usize>,
    x: f64,
}

struct DomRun {
    width: f32,
    spans: Vec<PositionedSpan>,
}

#[derive(Default)]
struct DomRuns {
    entries: HashMap<RunKey, Rc<DomRun>>,
    text_bytes: usize,
}

type LineMetricsCache = HashMap<(RunKey, Option<u32>), (f32, f32)>;

struct Canvas {
    element: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    last_font: Option<(Font, Weight, u32, bool)>,
    last_letter_spacing: Option<u32>,
    last_rtl: Option<bool>,
}

thread_local! {
    static CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
    static ATLAS_CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
    static MEASUREMENTS: RefCell<HashMap<RunKey, Measurements>> = RefCell::new(HashMap::new());
    static LINE_METRICS: RefCell<LineMetricsCache> = RefCell::new(HashMap::new());
    static DOM_RUNS: RefCell<DomRuns> = RefCell::new(DomRuns::default());
    static FONTS_INSTALLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn register_fonts() {
    FONTS_INSTALLED.with(|installed| {
        if installed.get() {
            return;
        }
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        for family in CostumeFont::ALL {
            if let Ok(face) = FontFace::new_with_u8_array(family.name(), family.woff2()) {
                let _ = document.fonts().add(&face);
            }
        }
        MEASUREMENTS.with_borrow_mut(HashMap::clear);
        LINE_METRICS.with_borrow_mut(HashMap::clear);
        DOM_RUNS.with_borrow_mut(|cache| *cache = DomRuns::default());
        installed.set(true);
    });
}

impl Canvas {
    fn new() -> Option<Self> {
        let document = web_sys::window()?.document()?;
        let element = document
            .create_element("canvas")
            .ok()?
            .dyn_into::<HtmlCanvasElement>()
            .ok()?;
        let attributes = ContextAttributes2d::new();
        // Rasterize on Chromium's CPU Skia pipeline, which is the one that paints the
        // reference's HTML/SVG text (`reference/scratch-gui/src/css/typography.css:1-3`) into
        // its raster tiles. A GPU-backed 2D canvas instead draws runs through Skia's GPU text
        // path (glyph atlas with its own coverage rounding), and because every run is read
        // back with `getImageData`, Chromium would also switch a GPU canvas to CPU mid-session
        // anyway, leaving the first cached textures rasterized differently from later ones.
        // Pinning `willReadFrequently` keeps all runs on the reference's rasterizer and makes
        // the switch impossible. Every other text rasterizer in RustWarp already pins CPU
        // readback (`text/opaque.rs:110`, `rw-gui` menu-bar/backpack label tiles,
        // `rw-blocks` `browser_text`, `rw-paint` `text_raster`).
        attributes.set_will_read_frequently(true);
        let ctx = element
            .get_context_with_context_options("2d", &attributes)
            .ok()??
            .dyn_into::<CanvasRenderingContext2d>()
            .ok()?;
        ctx.set_text_align("left");
        ctx.set_text_baseline("alphabetic");
        Some(Self {
            element,
            ctx,
            last_font: None,
            last_letter_spacing: None,
            last_rtl: None,
        })
    }

    fn set_font(&mut self, style: TextStyle) {
        // `letter-spacing: 0px` is not the same as the initial `normal`. With an explicit value
        // Chromium shapes the run word by word, which drops the `kern` pairs that straddle a
        // space; Blink's DOM text has no `letter-spacing` for the library card labels
        // (`components/library-item/library-item.css:91-104`) and keeps them. Chromium's canvas
        // parser only accepts a length, so a canvas that once had `0.4px` (`modal.css:105`)
        // cannot go back to `normal` -- rebuild it instead, which is the only way to restore the
        // default shaping and the metrics that go with it.
        if style.letter_spacing == 0.0 && self.last_letter_spacing.is_some_and(|bits| bits != 0) {
            if let Some(fresh) = Canvas::new() {
                *self = fresh;
            }
            self.last_letter_spacing = Some(0);
        }
        let key = (style.font, style.weight, style.size.to_bits(), style.italic);
        if self.last_font != Some(key) {
            self.ctx.set_font(&style.canvas_font());
            self.last_font = Some(key);
        }
        // `CanvasRenderingContext2D.letterSpacing` (Chromium 99+) applies CSS `letter-spacing`
        // to `fillText` and `measureText`, including the extra advance after the last glyph,
        // which is what Blink's own text layout does for `modal.css:105` (`0.4px`). `web-sys`
        // 0.3.107 has no binding for it yet, so it goes through the same extern pattern as
        // `direction` below. A style without spacing leaves the property at `normal` (a fresh
        // canvas already is), which is what keeps `kern` pairs around spaces.
        let bits = style.letter_spacing.to_bits();
        if style.letter_spacing == 0.0 {
            self.last_letter_spacing = Some(0);
        } else if self.last_letter_spacing != Some(bits) {
            let value = format!("{}px", style.letter_spacing);
            self.ctx
                .unchecked_ref::<CanvasLetterSpacingExt>()
                .set_letter_spacing(&value);
            self.last_letter_spacing = Some(bits);
        }
    }

    fn set_direction(&mut self, rtl: bool) {
        if self.last_rtl != Some(rtl) {
            self.ctx
                .unchecked_ref::<CanvasDirectionExt>()
                .set_direction(if rtl { "rtl" } else { "ltr" });
            self.ctx.set_text_align("left");
            self.last_rtl = Some(rtl);
        }
    }
}

fn with_canvas<R>(run: impl FnOnce(&mut Canvas) -> Option<R>) -> Option<R> {
    CANVAS.with_borrow_mut(|state| {
        if state.is_none() {
            *state = Canvas::new();
        }
        run(state.as_mut()?)
    })
}

fn measurements(key: &RunKey, style: TextStyle) -> Option<Measurements> {
    // One cache per browser thread. Layout can ask for many prefixes of a single large run.
    let cacheable = key.text.len() <= 256;
    if cacheable && let Some(cached) = MEASUREMENTS.with_borrow(|cache| cache.get(key).copied()) {
        return Some(cached);
    }

    let result = with_canvas(|canvas| {
        canvas.set_font(style);
        canvas.set_direction(key.rtl);
        let metrics = canvas.ctx.measure_text(&key.text).ok()?;
        Some(read_metrics(metrics, style.size))
    })?;
    if cacheable {
        MEASUREMENTS.with_borrow_mut(|cache| {
            if cache.len() >= 32768 {
                cache.clear();
            }
            cache.insert(key.clone(), result);
        });
    }
    Some(result)
}

fn read_metrics(metrics: TextMetrics, size: f32) -> Measurements {
    let ascent = metrics.font_bounding_box_ascent() as f32;
    let descent = metrics.font_bounding_box_descent() as f32;
    let (ascent, descent) = if (ascent + descent).is_finite() && ascent + descent > 0.0 {
        (ascent, descent)
    } else {
        (size * 0.8, size * 0.2)
    };
    Measurements {
        metrics: RunMetrics {
            width: metrics.width() as f32,
            ascent,
            descent,
        },
        ink_left: metrics.actual_bounding_box_left(),
        ink_right: metrics.actual_bounding_box_right(),
        ink_ascent: metrics.actual_bounding_box_ascent(),
        ink_descent: metrics.actual_bounding_box_descent(),
    }
}

/// Chromium rounds Canvas font bounds independently of the HTML line box.
pub(super) fn line_metrics(
    value: &str,
    style: TextStyle,
    line_height: Option<f32>,
) -> Option<(f32, f32)> {
    // An ASCII run uses the primary font. Fallbacks such as Japanese/CJK, Arabic, Hebrew, and
    // emoji can make the normal line box taller; bucket known scripts to compact deterministic
    // probe keys so non-English locales trigger one DOM reflow per script class instead of per run.
    let sample = super::line_metrics_probe(value);
    let sample = sample.as_ref();
    let key = (RunKey::new(sample, style), line_height.map(f32::to_bits));
    if let Some(metrics) = LINE_METRICS.with_borrow(|cache| cache.get(&key).copied()) {
        return Some(metrics);
    }

    let document = web_sys::window()?.document()?;
    let row = document
        .create_element("div")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    let marker = document
        .create_element("span")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    let line_height = line_height.map_or_else(|| "normal".into(), |px| format!("{px}px"));
    // CSS `letter-spacing` must be part of the probe so a spaced run gets its own line box
    // (`components/modal/modal.css:105`), and the cache key above already carries it.
    let letter_spacing = style.letter_spacing;
    row.style().set_css_text(&format!(
        "all:initial;position:absolute;left:-10000px;visibility:hidden;white-space:pre;display:block;font:{};line-height:{line_height};letter-spacing:{letter_spacing}px",
        style.canvas_font(),
    ));
    marker
        .style()
        .set_css_text("all:initial;display:inline-block;width:0;height:0;");
    row.set_text_content(Some(sample));
    row.append_child(&marker).ok()?;
    document.body()?.append_child(&row).ok()?;
    let rect = row.get_bounding_client_rect();
    let baseline = marker.get_bounding_client_rect().top() - rect.top();
    row.remove();

    let result = (rect.height() as f32, baseline as f32);
    if sample.len() <= 256 {
        LINE_METRICS.with_borrow_mut(|cache| {
            if cache.len() >= 8192 {
                cache.clear();
            }
            cache.insert(key, result);
        });
    }
    Some(result)
}

pub(super) fn measure(value: &str, style: TextStyle) -> Option<RunMetrics> {
    let key = RunKey::new(value, style);
    let mut metrics = measurements(&key, style)?.metrics;
    if let Some(run) = corrected_dom_run(&key, style, metrics.width) {
        metrics.width = run.width;
    }
    Some(metrics)
}

pub(super) fn measure_ink(value: &str, style: TextStyle) -> Option<super::TextInk> {
    let m = measurements(&RunKey::new(value, style), style)?;
    let (line_height, baseline) =
        line_metrics(value, style, style.line_height).unwrap_or_else(|| {
            let natural = m.metrics.ascent + m.metrics.descent;
            (natural, m.metrics.ascent)
        });
    Some(super::TextInk {
        width: m.metrics.width,
        line_height,
        baseline,
        ink_left: m.ink_left,
        ink_right: m.ink_right,
        ink_ascent: m.ink_ascent,
        ink_descent: m.ink_descent,
    })
}

pub(super) fn word_offsets(value: &str, style: TextStyle) -> Option<Vec<f32>> {
    let key = RunKey::new(value, style);
    if !can_position_words(&key) {
        return None;
    }
    let run = dom_run(&key, style)?;
    (run.spans.len() >= 2).then(|| run.spans.iter().map(|word| word.x as f32).collect())
}

/// Width of `value` as one line of DOM text, in CSS px.
///
/// The canvas' `measureText` drops the `kern` pairs that straddle a space but Blink's line box
/// keeps them, so a centred label measured with the canvas lands `kern / 2` too far left:
/// `A Bass` is 50.37px through `fillText` and 49.49px as DOM text, which is the 0.44px the
/// `library-sound` names were off by. `inline-block` makes the probe box hug the line, and
/// `white-space: pre` keeps the run on one line.
pub(super) fn dom_width(value: &str, style: TextStyle) -> Option<f32> {
    if value.is_empty() {
        return None;
    }
    Some(dom_run(&RunKey::new(value, style), style)?.width)
}

fn can_position_words(key: &RunKey) -> bool {
    // Canvas normalizes these control characters to spaces, while CSS `white-space: pre`
    // preserves line breaks and gives tabs their own advance. Keep the existing canvas behavior.
    // RTL and reordered words also need whole-run bidi shaping.
    // Block geometry and the block text atlas share Canvas2D measurements at different scales.
    // Keep their advances in sync until the atlas and block layout can be updated together.
    key.font != Font::Blocks
        && !key.rtl
        && key.text.contains(' ')
        && !key.text.contains(['\t', '\n', '\r', '\x0c'])
}

pub(super) fn kana_language(text: &str, style: TextStyle) -> Option<String> {
    if style.font != Font::Gui
        || style.letter_spacing != 0.0
        || style.resolved_direction().is_rtl()
        || !super::is_simple_hiragana_run(text)
    {
        return None;
    }
    // scratch-gui containers/language-selector.jsx:16,22 sets the inherited shaping language.
    let language = web_sys::window()?
        .document()?
        .document_element()?
        .get_attribute("lang")?;
    language
        .split('-')
        .next()?
        .eq_ignore_ascii_case("ja")
        .then_some(language)
}

fn can_position_spans(key: &RunKey) -> bool {
    key.kana_language.is_some() || can_position_words(key)
}

fn corrected_dom_run(key: &RunKey, style: TextStyle, canvas_width: f32) -> Option<Rc<DomRun>> {
    // Explicit letter spacing already selects word-by-word shaping in Canvas and Blink.
    if style.letter_spacing != 0.0 || !can_position_spans(key) {
        return None;
    }
    let run = dom_run(key, style)?;
    // Blink rounds box widths to LayoutUnits. A difference within that rounding alone
    // does not indicate cross-space kerning, and splitting such a run can shift glyph phases.
    (run.spans.len() >= 2 && (run.width - canvas_width).abs() > X_PHASES.recip()).then_some(run)
}

fn dom_run(key: &RunKey, style: TextStyle) -> Option<Rc<DomRun>> {
    if let Some(run) = DOM_RUNS.with_borrow(|cache| cache.entries.get(key).cloned()) {
        return Some(run);
    }
    let run = Rc::new(measure_dom_run(key, style)?);
    DOM_RUNS.with_borrow_mut(|cache| {
        // Match the old WORD_OFFSETS entry and string limits in aggregate, so a long line can
        // stay cached without letting user-provided text grow the cache without bound.
        const MAX_RUNS: usize = 4096;
        const MAX_TEXT_BYTES: usize = MAX_RUNS * 256;
        let len = key.text.len();
        if len <= MAX_TEXT_BYTES {
            if cache.entries.len() >= MAX_RUNS || cache.text_bytes + len > MAX_TEXT_BYTES {
                *cache = DomRuns::default();
            }
            cache.entries.insert(key.clone(), Rc::clone(&run));
            cache.text_bytes += len;
        }
    });
    Some(run)
}

fn measure_dom_run(key: &RunKey, style: TextStyle) -> Option<DomRun> {
    let document = web_sys::window()?.document()?;
    let row = document
        .create_element("div")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    let spacing = if style.letter_spacing == 0.0 {
        "normal".into()
    } else {
        format!("{}px", style.letter_spacing)
    };
    let direction = if key.rtl { "rtl" } else { "ltr" };
    row.style().set_css_text(&format!(
        "all:initial;position:absolute;left:-10000px;top:0;visibility:hidden;white-space:pre;display:inline-block;font:{};letter-spacing:{spacing};direction:{direction}",
        style.canvas_font(),
    ));
    row.set_text_content(Some(&key.text));
    document.body()?.append_child(&row).ok()?;
    let rect = row.get_bounding_client_rect();
    let width = rect.width() as f32;
    let spans = if can_position_spans(key) {
        measure_spans(&document, &row, key, rect.left()).unwrap_or_default()
    } else {
        Vec::new()
    };
    row.remove();
    width.is_finite().then_some(DomRun { width, spans })
}

fn measure_spans(
    document: &web_sys::Document,
    row: &web_sys::HtmlElement,
    key: &RunKey,
    left: f64,
) -> Option<Vec<PositionedSpan>> {
    let value = &key.text;
    let node = row.first_child()?;
    let range = document.create_range().ok()?;
    // The GUI HTML uses the default kerning (scratch-gui css/typography.css:1-3 and
    // components/menu/menu.css:23-30). On macOS at 12px its caret for "ょ" in "ひょうじ"
    // lands before x=12; Canvas2D advances by 12px with every fontKerning setting.
    // Plain Hiragana has one UTF-16 unit per glyph here. Keep joined, combining and mixed
    // scripts on their existing whole-run path.
    if key.kana_language.is_some() {
        return value
            .char_indices()
            .enumerate()
            .map(|(index, (start, ch))| {
                range.set_start(&node, index as u32).ok()?;
                range.set_end(&node, index as u32).ok()?;
                let x = range.get_bounding_client_rect().left() - left;
                x.is_finite().then_some(PositionedSpan {
                    bytes: start..start + ch.len_utf8(),
                    x,
                })
            })
            .collect();
    }
    let mut words = Vec::<PositionedSpan>::new();
    // Range offsets count UTF-16 units. Split only at standalone ASCII space graphemes,
    // so (for example) a combining mark attached to a space stays in its original run.
    if !value.is_ascii()
        && value
            .graphemes(true)
            .any(|grapheme| grapheme != " " && grapheme.contains(' '))
    {
        return None;
    }
    let mut byte = 0;
    let mut offset = 0;
    for word in value.split(' ') {
        let end = byte + word.len();
        let end_offset = offset + word.encode_utf16().count() as u32;
        if !word.is_empty() {
            // Blink's visual caret position includes any kerning across the preceding space.
            range.set_start(&node, offset).ok()?;
            range.set_end(&node, offset).ok()?;
            let x = range.get_bounding_client_rect().left() - left;
            if !x.is_finite() || words.last().is_some_and(|prev| prev.x > x) {
                return None;
            }
            if !word.is_ascii() {
                range.set_end(&node, end_offset).ok()?;
                if range.get_bounding_client_rect().left() - left < x {
                    return None;
                }
            }
            words.push(PositionedSpan {
                bytes: byte..end,
                x,
            });
        }
        byte = end + 1;
        offset = end_offset + 1;
    }
    Some(words)
}

pub(super) fn fill_run(
    ctx: &CanvasRenderingContext2d,
    value: &str,
    style: TextStyle,
    y: f64,
) -> Option<()> {
    let key = RunKey::new(value, style);
    let run = if style.letter_spacing == 0.0 && can_position_spans(&key) {
        measurements(&key, style).and_then(|ink| corrected_dom_run(&key, style, ink.metrics.width))
    } else {
        None
    };
    fill_spans(ctx, value, run.as_deref(), y)
}

fn fill_spans(
    ctx: &CanvasRenderingContext2d,
    value: &str,
    run: Option<&DomRun>,
    y: f64,
) -> Option<()> {
    if let Some(run) = run {
        for word in &run.spans {
            ctx.fill_text(&value[word.bytes.clone()], word.x, y).ok()?;
        }
    } else {
        ctx.fill_text(value, 0.0, y).ok()?;
    }
    Some(())
}

fn draw_atlas_into_canvas(
    canvas: &mut Canvas,
    width: u32,
    height: u32,
    draws: &[super::AtlasDraw<'_>],
) -> Option<()> {
    if canvas.element.width() != width {
        canvas.element.set_width(width);
        canvas.last_font = None;
        canvas.last_letter_spacing = None;
        canvas.last_rtl = None;
    }
    if canvas.element.height() != height {
        canvas.element.set_height(height);
        canvas.last_font = None;
        canvas.last_letter_spacing = None;
        canvas.last_rtl = None;
    }
    let ctx = &canvas.ctx;
    ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0).ok()?;
    ctx.clear_rect(0.0, 0.0, f64::from(width), f64::from(height));
    ctx.set_text_align("left");
    ctx.set_text_baseline("alphabetic");
    ctx.set_fill_style_str("#ffffff");
    for draw in draws {
        // Set font and direction before `save()` so `restore()` preserves them and the canvas'
        // `last_*` caches stay valid. A batch mixes block labels with number fields, so the
        // direction is per run: `-23` must not inherit a neighbouring RTL label's `direction`.
        canvas.set_font(draw.style);
        canvas.set_direction(draw.style.resolved_direction().is_rtl());
        let ctx = &canvas.ctx;
        ctx.save();
        // Clip in unscaled strip canvas pixels so glyphs that exceed `actualBoundingBox`
        // (common for CJK, emoji, and accented scripts) can never bleed into adjacent shelves.
        ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0).ok()?;
        ctx.begin_path();
        ctx.rect(
            draw.clip_rect[0],
            draw.clip_rect[1],
            draw.clip_rect[2],
            draw.clip_rect[3],
        );
        ctx.clip();
        ctx.set_transform(
            draw.scale,
            0.0,
            0.0,
            draw.scale,
            draw.origin_x,
            draw.origin_y,
        )
        .ok()?;
        let _ = ctx.fill_text(draw.text, 0.0, 0.0);
        ctx.restore();
    }
    Some(())
}

pub(super) fn rasterize_atlas_canvas(
    width: u32,
    height: u32,
    draws: &[super::AtlasDraw<'_>],
) -> Option<HtmlCanvasElement> {
    if width == 0 || height == 0 || draws.is_empty() {
        return None;
    }
    ATLAS_CANVAS.with_borrow_mut(|state| {
        if state.is_none() {
            *state = Canvas::new();
        }
        let canvas = state.as_mut()?;
        draw_atlas_into_canvas(canvas, width, height, draws)?;
        Some(canvas.element.clone())
    })
}

pub(super) fn rasterize_atlas_batch(
    width: u32,
    height: u32,
    draws: &[super::AtlasDraw<'_>],
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || draws.is_empty() {
        return None;
    }
    ATLAS_CANVAS.with_borrow_mut(|state| {
        if state.is_none() {
            *state = Canvas::new();
        }
        let canvas = state.as_mut()?;
        draw_atlas_into_canvas(canvas, width, height, draws)?;
        // Single readback for the entire batch (universal across WebGPU & WebGL2).
        let mut pixels = canvas
            .ctx
            .get_image_data(0.0, 0.0, f64::from(width), f64::from(height))
            .ok()?
            .data()
            .0;
        // Premultiply RGBA while preserving color emoji RGB channels:
        // monochrome white glyphs (255, 255, 255, a) become (a, a, a, a),
        // while color emoji retain their true premultiplied RGB.
        for px in pixels.chunks_exact_mut(4) {
            let a = u16::from(px[3]);
            if a == 0 {
                px[0] = 0;
                px[1] = 0;
                px[2] = 0;
            } else if a < 255 {
                px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
                px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
                px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
            }
        }
        Some(pixels)
    })
}

pub(super) fn paint(
    painter: &Painter,
    baseline: Pos2,
    value: &str,
    style: TextStyle,
    color: Color32,
) -> bool {
    let scale = painter.pixels_per_point();
    let (x, phase_x) = pixel_phase_x(baseline.x * scale);
    let (y, phase_y) = pixel_phase_y(baseline.y * scale);
    let key = TextureKey {
        run: RunKey::new(value, style),
        color,
        scale: scale.to_bits(),
        phase: [phase_x, phase_y],
    };
    let ctx = painter.ctx();

    let cached = ctx.memory_mut(|memory| memory.caches.cache::<TextureCache>().get(&key).cloned());
    let texture = match cached {
        Some(cached) => cached,
        None => {
            let Some(ink) = measurements(&key.run, style) else {
                return false;
            };
            if ink.ink_left + ink.ink_right <= 0.0 || ink.ink_ascent + ink.ink_descent <= 0.0 {
                return true;
            }
            let max_side = ctx.input(|input| input.max_texture_side.min(8192));
            let Some((image, offset)) = rasterize(ink, &key, style, max_side) else {
                return false;
            };
            let handle = ctx.load_texture("Scratch GUI text", image, TextureOptions::NEAREST);
            let texture = RunTexture { handle, offset };
            ctx.memory_mut(|memory| {
                memory
                    .caches
                    .cache::<TextureCache>()
                    .set(key, texture.clone())
            });
            texture
        }
    };

    let [left, top] = texture.offset;
    let [w, h] = texture.handle.size();
    let rect = Rect::from_min_size(
        pos2((x + left) as f32 / scale, (y + top) as f32 / scale),
        vec2(w as f32 / scale, h as f32 / scale),
    );
    painter.image(
        texture.handle.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    true
}

// Blink lays inline text out on its `LayoutUnit` grid (1/64 CSS px), so at DPR 1 a 64-phase
// device-pixel tile origin is exact for reference DOM text. PR #201 measured DOM text at
// x=226.59375 and Canvas2D `fillText` at 226.59375 byte-identical (L1 2/255) while a
// quarter-rounded 226.5 differed by L1 63,764, so the old 4-phase bucket was the residual.
// 64 phases also keep the number of cached tiles per run bounded (see `TextTiles::MAX_TILES`).
const X_PHASES: f32 = 64.0;
// Blink pixel-snaps the baseline vertically, so the tile origin is always a whole device row.
const Y_PHASES: f32 = 1.0;

fn pixel_phase_x(coordinate: f32) -> (i32, u8) {
    let bucket = (coordinate * X_PHASES).round() as i64;
    let step = X_PHASES as i64;
    (
        bucket.div_euclid(step) as i32,
        bucket.rem_euclid(step) as u8,
    )
}

fn pixel_phase_y(coordinate: f32) -> (i32, u8) {
    (coordinate.round() as i32, 0)
}

fn rasterize(
    mut ink: Measurements,
    key: &TextureKey,
    style: TextStyle,
    max_side: usize,
) -> Option<(ColorImage, [i32; 2])> {
    let run = corrected_dom_run(&key.run, style, ink.metrics.width);
    if let Some(run) = &run {
        // A kern pair can move a span past the original run's ink bounds.
        // Use the positioned spans' ink bounds to size the tile.
        ink.ink_left = f64::NEG_INFINITY;
        ink.ink_right = f64::NEG_INFINITY;
        for word in &run.spans {
            let key = RunKey::new(&key.run.text[word.bytes.clone()], style);
            let word_ink = measurements(&key, style)?;
            ink.ink_left = ink.ink_left.max(word_ink.ink_left - word.x);
            ink.ink_right = ink.ink_right.max(word_ink.ink_right + word.x);
            ink.ink_ascent = ink.ink_ascent.max(word_ink.ink_ascent);
            ink.ink_descent = ink.ink_descent.max(word_ink.ink_descent);
        }
    }
    let scale = f64::from(f32::from_bits(key.scale));
    let x = f64::from(key.phase[0]) / f64::from(X_PHASES);
    let y = f64::from(key.phase[1]) / f64::from(Y_PHASES);
    // Include the ink overhang and a transparent pixel around the antialiasing fringe.
    let left = (x - ink.ink_left * scale).floor() as i32 - 1;
    let right = (x + ink.ink_right * scale).ceil() as i32 + 1;
    let top = (y - ink.ink_ascent * scale).floor() as i32 - 1;
    let bottom = (y + ink.ink_descent * scale).ceil() as i32 + 1;
    let width = usize::try_from(right - left).ok()?;
    let height = usize::try_from(bottom - top).ok()?;
    if width == 0 || height == 0 || width > max_side || height > max_side {
        return None;
    }

    with_canvas(|canvas| {
        // Restore the default letter spacing before sizing. That transition replaces the canvas.
        canvas.set_font(style);
        if canvas.element.width() < width as u32 {
            canvas.element.set_width(width.next_power_of_two() as u32);
            canvas.last_font = None;
            canvas.last_letter_spacing = None;
            canvas.last_rtl = None;
        }
        if canvas.element.height() < height as u32 {
            canvas.element.set_height(height.next_power_of_two() as u32);
            canvas.last_font = None;
            canvas.last_letter_spacing = None;
            canvas.last_rtl = None;
        }
        canvas.set_font(style);
        canvas.set_direction(key.run.rtl);
        let ctx = &canvas.ctx;
        ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0).ok()?;
        ctx.clear_rect(0.0, 0.0, width as f64, height as f64);
        ctx.set_transform(
            scale,
            0.0,
            0.0,
            scale,
            x - f64::from(left),
            y - f64::from(top),
        )
        .ok()?;
        ctx.set_text_align("left");
        ctx.set_text_baseline("alphabetic");
        let [r, g, b, a] = key.color.to_srgba_unmultiplied();
        ctx.set_fill_style_str(&format!("#{r:02x}{g:02x}{b:02x}{a:02x}"));
        fill_spans(ctx, &key.run.text, run.as_deref(), 0.0)?;
        let pixels = ctx
            .get_image_data(0.0, 0.0, width as f64, height as f64)
            .ok()?
            .data();
        let image = ColorImage::from_rgba_unmultiplied([width, height], &pixels.0);
        Some((image, [left, top]))
    })
}
