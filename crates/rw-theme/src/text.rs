//! Measure and paint shaped text in logical pixels.
//!
//! # Examples
//!
//! ```
//! use rw_theme::text::{self, Label, Overflow, TextStyle};
//!
//! # let ctx = egui::Context::default();
//! # rw_theme::Theme::default().install(&ctx);
//! # ctx.run_ui(Default::default(), |ui| {
//! let style = TextStyle::gui(12.0).bold();
//! let width = text::measure(ui.ctx(), "My Blocks", style).x;
//! let layout = text::layout(ui.ctx(), "A long sprite name", style, Overflow::Ellipsis(120.0));
//! layout.paint(ui.painter(), ui.cursor().min, egui::Color32::BLACK);
//!
//! let response = ui.add(Label::new("Costumes").style(style).ellipsis());
//! # }).drop_without_applying_deltas();
//! ```

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_arch = "wasm32")]
use egui::Rect;
use egui::{
    Align2, Color32, Context, Painter, Pos2, Response, Sense, Ui, Vec2, Widget, pos2, vec2,
};

static RTL: AtomicBool = AtomicBool::new(false);

/// Set the current UI text direction (`true` for RTL locales such as Arabic/Hebrew).
pub fn set_rtl(rtl: bool) {
    RTL.store(rtl, Ordering::Relaxed);
}

/// Whether the current UI text direction is right-to-left.
pub fn is_rtl() -> bool {
    RTL.load(Ordering::Relaxed)
}
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation as _;

pub use crate::fonts::{CostumeFont, Font, Weight};

// The DOM correction in text/web.rs draws independent glyphs at the browser's caret positions.
#[cfg(any(test, target_arch = "wasm32"))]
fn is_simple_hiragana_run(text: &str) -> bool {
    text.len() >= 6 && text.chars().all(|ch| matches!(ch, '\u{3041}'..='\u{3096}'))
}

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::register_fonts as register_web_fonts;

#[cfg(target_arch = "wasm32")]
mod opaque;
#[cfg(target_arch = "wasm32")]
pub use opaque::{paint_opaque_into, paint_opaque_raw};

/// Whether Blink would currently use LCD (subpixel) text coverage for chrome painted over an
/// opaque panel.
///
/// Reference TurboWarp renders the sprite-info / stage-selector / sprite-list labels as HTML, and
/// Chromium silently drops to grayscale coverage once the page is zoomed in far enough. Captures
/// from `verify_zoom_pixeldiff.mjs` show the flip between workspace zoom `1.0` and `2.0`:
/// at `0.3` / `0.675` / `1.0` the `Sprite` label edge pixels carry colored fringes
/// (chroma `>30` on 135 px), at `2.0` / `3.0` the same crop has none. Camera-based chrome such as
/// the menu bar keeps LCD at every zoom, so only the target-pane panels consult this.
///
/// The zoom is published by `rw_blocks::Editor::show` under `rw_workspace_zoom`.
pub fn lcd_text_enabled(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<f32>(egui::Id::unique("rw_workspace_zoom")))
        .is_none_or(|zoom| zoom < 2.0)
}

/// Paint `layout` (positioned by its CSS line box at `rect`) onto an opaque `background` tile
/// using the browser's LCD rasterizer.
///
/// Returns `None` when the caller must fall back to the regular grayscale painter: non-web builds,
/// zoomed-in pages where the reference also uses grayscale coverage, or a tile that cannot be
/// allocated.
#[cfg(target_arch = "wasm32")]
pub fn paint_opaque(
    ctx: &Context,
    painter: &Painter,
    rect: Rect,
    layout: &TextLayout,
    foreground: Color32,
    background: Color32,
) -> Option<()> {
    if !lcd_text_enabled(ctx) {
        return None;
    }
    paint_opaque_raw(painter, rect, layout, foreground, background)
}

/// Retain rasterized runs across frames so scroll-away/return does not rebuild textures.
#[cfg(target_arch = "wasm32")]
struct TextTiles<Key, Value> {
    entries: std::collections::HashMap<Key, Value>,
    order: std::collections::VecDeque<Key>,
}

#[cfg(target_arch = "wasm32")]
impl<Key, Value> Default for TextTiles<Key, Value> {
    fn default() -> Self {
        Self {
            entries: Default::default(),
            order: Default::default(),
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl<Key: Eq + std::hash::Hash + Clone, Value> TextTiles<Key, Value> {
    fn get(&self, key: &Key) -> Option<&Value> {
        self.entries.get(key)
    }

    fn set(&mut self, key: Key, value: Value) {
        if self.entries.contains_key(&key) {
            return;
        }
        // Limit texture handles independently for grayscale runs and LCD tiles.
        const MAX_TILES: usize = 2048;
        if self.entries.len() >= MAX_TILES
            && let Some(old) = self.order.pop_front()
        {
            self.entries.remove(&old);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }
}

#[cfg(target_arch = "wasm32")]
impl<Key, Value> egui::cache::CacheTrait for TextTiles<Key, Value>
where
    Key: 'static + Send + Sync,
    Value: 'static + Send + Sync,
{
    fn update(&mut self) {}

    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub font: Font,
    pub size: f32,
    pub weight: Weight,
    pub italic: bool,
    /// Explicit CSS line-height in logical pixels. The default uses the font's metrics.
    pub line_height: Option<f32>,
    /// CSS `letter-spacing` in logical pixels, added after every glyph cluster (`0.0` = normal).
    pub letter_spacing: f32,
    /// CSS `direction` for this run, or `None` for the UI locale's direction ([`is_rtl`]).
    ///
    /// Scratch Blocks puts its whole workspace inside `<container dir="LTR">`
    /// (`scratch-blocks/core/inject.js:88-92`) and re-orders right-to-left *field* text itself with
    /// a bidi embedding (`scratch-blocks/core/field.js:641-648`). A run that inherited the UI
    /// locale's `direction: "rtl"` would move the neutral `-` of `-23` behind the digits and paint
    /// `23-`, so `rw-blocks` pins the direction of every block run here.
    pub direction: Option<TextDirection>,
}

/// CSS `direction` for a shaped run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextDirection {
    Ltr,
    Rtl,
}

impl TextDirection {
    pub fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }
}

/// The direction to shape an optional run with: the explicit one, else the UI locale's.
fn resolve_direction(direction: Option<TextDirection>) -> TextDirection {
    direction.unwrap_or(if is_rtl() {
        TextDirection::Rtl
    } else {
        TextDirection::Ltr
    })
}

impl TextStyle {
    pub const fn new(font: Font, size: f32) -> Self {
        Self {
            font,
            size,
            weight: Weight::Regular,
            italic: false,
            line_height: None,
            letter_spacing: 0.0,
            direction: None,
        }
    }

    /// Force this run's CSS `direction`, overriding the UI locale.
    pub const fn direction(mut self, direction: TextDirection) -> Self {
        self.direction = Some(direction);
        self
    }

    /// The direction this style shapes with.
    pub fn resolved_direction(self) -> TextDirection {
        resolve_direction(self.direction)
    }

    pub const fn gui(size: f32) -> Self {
        Self::new(Font::Gui, size)
    }

    pub fn custom_family(family: &str, size: f32) -> Self {
        Self::new(Font::custom(family), size)
    }

    pub const fn weight(mut self, weight: Weight) -> Self {
        self.weight = weight;
        self
    }

    pub const fn bold(self) -> Self {
        self.weight(Weight::Bold)
    }

    pub const fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub const fn line_height(mut self, height: f32) -> Self {
        self.line_height = Some(height);
        self
    }

    /// CSS `letter-spacing` in logical pixels (`components/modal/modal.css:105` uses `0.4px`).
    pub const fn letter_spacing(mut self, spacing: f32) -> Self {
        self.letter_spacing = spacing;
        self
    }

    pub fn egui_id(self) -> egui::FontId {
        self.font.egui_id(self.size, self.weight)
    }

    fn normalized(self) -> Self {
        Self {
            size: valid_length(self.size).unwrap_or(12.0),
            ..self
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn canvas_font(self) -> String {
        let family = self.font.css_family();
        let weight = self.weight.css();
        let size = self.size;
        let face = if self.italic { "italic " } else { "" };
        match self.font {
            Font::Costume(_) => format!("{face}{weight} {size}px \"{family}\", sans-serif"),
            Font::Custom(_) => {
                if family.contains(',') || family.contains('"') || family.contains('\'') {
                    format!("{face}{weight} {size}px {family}")
                } else {
                    format!("{face}{weight} {size}px \"{family}\", sans-serif")
                }
            }
            _ => format!("{face}{weight} {size}px {family}"),
        }
    }
}

fn valid_length(value: f32) -> Option<f32> {
    (value.is_finite() && value > 0.0).then_some(value)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Overflow {
    #[default]
    Visible,
    /// Break on Unicode line boundaries. A word wider than the row breaks at grapheme boundaries
    /// (CSS `overflow-wrap: break-word`).
    Wrap(f32),
    /// Break on Unicode line boundaries only; a word wider than the row overflows instead of
    /// breaking (CSS default `overflow-wrap: normal`). Chromium keeps `Променливи` on one line
    /// in the 60px toolbox rail (`scratch-blocks/core/css.js:1300`) even though it measures
    /// 61.9px at 10.4px Helvetica.
    WrapWord(f32),
    /// A single line with a trailing U+2026 when needed.
    Ellipsis(f32),
    /// Same as [`Overflow::Ellipsis`], but the last retained character is not trimmed.
    ///
    /// Chromium's `text-overflow: ellipsis` never trims: a space that fits stays in front of the
    /// `…` and still advances the ellipsis by one word gap (`library-item.css:91-104` name labels).
    EllipsisKeepingSpace(f32),
}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub width: f32,
    pub height: f32,
    /// Distance from this line's top to its alphabetic baseline.
    pub baseline: f32,
}

impl Line {
    fn new(text: String, width: f32) -> Self {
        Self {
            text,
            width,
            height: 0.0,
            baseline: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TextLayout {
    pub lines: Vec<Line>,
    pub size: Vec2,
    /// The first line's height. Later lines can differ when fallback fonts are used.
    pub line_height: f32,
    /// Distance from the top of the first line box to its alphabetic baseline.
    pub baseline: f32,
    pub elided: bool,
    pub style: TextStyle,
}

impl TextLayout {
    /// Paint with `position` at the top left of the layout's line box.
    pub fn paint(&self, painter: &Painter, position: Pos2, color: Color32) {
        let mut top = position.y;
        for line in &self.lines {
            let baseline = pos2(position.x, top + line.baseline);
            paint_baseline(painter, baseline, &line.text, self.style, color);
            top += line.height;
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RunMetrics {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
}

pub(crate) fn run_metrics(ctx: &Context, text: &str, style: TextStyle) -> RunMetrics {
    #[cfg(target_arch = "wasm32")]
    if let Some(metrics) = web::measure(text, style) {
        return metrics;
    }

    let galley = egui_run(ctx, text, style, Color32::PLACEHOLDER);
    let height = galley.size().y;
    let ascent = galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first())
        .map_or(height * 0.8, |glyph| glyph.pos.y);
    RunMetrics {
        width: galley.size().x,
        ascent,
        descent: height - ascent,
    }
}

fn egui_run(
    ctx: &Context,
    text: &str,
    style: TextStyle,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), style.egui_id(), color);
    job.keep_trailing_whitespace = true;
    job.round_output_to_gui = false;
    // Native fallback only (the web build shapes through Canvas2D, which already honours
    // `letterSpacing`). egui's layout job carries CSS `letter-spacing` as extra advance.
    if let Some(section) = job.sections.first_mut() {
        section.format.extra_letter_spacing = style.letter_spacing;
        section.format.italics = style.italic;
    }
    ctx.fonts_mut(|fonts| fonts.layout_job(job))
}

fn width(ctx: &Context, text: &str, style: TextStyle) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        run_metrics(ctx, text, style).width
    }
}

pub(crate) fn line_metrics(ctx: &Context, value: &str, style: TextStyle) -> (f32, f32) {
    let requested_height = style.line_height.and_then(valid_length);
    #[cfg(target_arch = "wasm32")]
    if let Some(metrics) = web::line_metrics(value, style, requested_height) {
        return metrics;
    }
    let metrics = run_metrics(ctx, if value.is_empty() { "Mg" } else { value }, style);
    let natural_height = metrics.ascent + metrics.descent;
    let line_height = requested_height.unwrap_or(natural_height);
    let baseline = metrics.ascent + (line_height - natural_height) / 2.0;
    (line_height, baseline)
}

pub fn measure(ctx: &Context, value: &str, style: TextStyle) -> Vec2 {
    layout(ctx, value, style, Overflow::Visible).size
}

/// Measure the single-line horizontal advance without looking up vertical line-box metrics.
pub fn measure_width(ctx: &Context, value: &str, style: TextStyle) -> f32 {
    if value.is_empty() {
        return 0.0;
    }
    width(ctx, value, style.normalized())
}

/// Ink bounding box and vertical metrics for GPU text atlas packing on web.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy, Debug)]
pub struct TextInk {
    pub width: f32,
    pub line_height: f32,
    pub baseline: f32,
    pub ink_left: f64,
    pub ink_right: f64,
    pub ink_ascent: f64,
    pub ink_descent: f64,
}

#[cfg(target_arch = "wasm32")]
pub fn measure_ink(value: &str, style: TextStyle) -> Option<TextInk> {
    web::measure_ink(value, style.normalized())
}

/// Width of `value` as one line of DOM text, in CSS px.
///
/// `measureText` drops the `kern` pairs that straddle a space; Blink's line box keeps them, so a
/// centred label measured with the canvas lands `kern / 2` too far left (Helvetica kerns `A ` by
/// -0.88px at 16px). `None` off the web, where egui supplies the layout.
pub fn dom_width(value: &str, style: TextStyle) -> Option<f32> {
    #[cfg(target_arch = "wasm32")]
    {
        web::dom_width(value, style.normalized())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (value, style);
        None
    }
}

/// Blink's x offset for each space-separated word of `value`, in CSS px from the run's left
/// edge, or `None` for a single word.
///
/// Chromium's canvas text drops the `kern` pairs that straddle a space where its DOM text keeps
/// them, so a run painted as one `fillText` puts the second word too far right. Painting each
/// word at these offsets reproduces the reference. Always `None` off the web.
pub fn word_offsets(value: &str, style: TextStyle) -> Option<Vec<f32>> {
    #[cfg(target_arch = "wasm32")]
    {
        web::word_offsets(value, style.normalized())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (value, style);
        None
    }
}

/// Specification for one entry to draw into a batched white-on-transparent atlas strip canvas.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy)]
pub struct AtlasDraw<'a> {
    pub text: &'a str,
    pub style: TextStyle,
    pub origin_x: f64,
    pub origin_y: f64,
    pub scale: f64,
    /// Clip rectangle `[x, y, width, height]` in strip canvas pixels so tall/wide glyphs
    /// (e.g. CJK, emoji, accented scripts) cannot paint outside their allocated atlas cell.
    pub clip_rect: [f64; 4],
}

/// Rasterize a batch of white text runs onto a shared offscreen 2D canvas and return
/// premultiplied RGBA8 pixels for universal `wgpu::Queue::write_texture` upload
/// (works on both WebGPU and WebGL2 without downlevel external-copy flags).
#[cfg(target_arch = "wasm32")]
pub fn rasterize_atlas_batch(width: u32, height: u32, draws: &[AtlasDraw<'_>]) -> Option<Vec<u8>> {
    web::rasterize_atlas_batch(width, height, draws)
}

/// Rasterize a batch of white text runs onto the shared offscreen 2D canvas and return
/// the `HtmlCanvasElement` directly for zero-readback `wgpu::Queue::copy_external_image_to_texture`.
#[cfg(target_arch = "wasm32")]
pub fn rasterize_atlas_canvas(
    width: u32,
    height: u32,
    draws: &[AtlasDraw<'_>],
) -> Option<web_sys::HtmlCanvasElement> {
    web::rasterize_atlas_canvas(width, height, draws)
}

/// Cache the full line layout for labels that move through a scrolling viewport.
pub fn cached_gui_layout(
    ctx: &Context,
    value: &str,
    style: TextStyle,
    overflow: Overflow,
) -> std::sync::Arc<TextLayout> {
    #[cfg(target_arch = "wasm32")]
    {
        type Layouts = TextTiles<egui::Id, std::sync::Arc<TextLayout>>;

        let width = match overflow {
            Overflow::Visible => (0, 0),
            Overflow::Wrap(px) => (1, px.to_bits()),
            Overflow::WrapWord(px) => (4, px.to_bits()),
            Overflow::Ellipsis(px) => (2, px.to_bits()),
            Overflow::EllipsisKeepingSpace(px) => (3, px.to_bits()),
        };
        let id = egui::Id::unique((
            value,
            style.font,
            style.weight,
            style.size.to_bits(),
            style.line_height.map(f32::to_bits),
            width,
            style.letter_spacing.to_bits(),
            style.resolved_direction(),
            ctx.pixels_per_point().to_bits(),
        ));
        if let Some(layout) = ctx.memory_mut(|mem| mem.caches.cache::<Layouts>().get(&id).cloned())
        {
            return layout;
        }
        let layout = std::sync::Arc::new(layout(ctx, value, style, overflow));
        ctx.memory_mut(|mem| mem.caches.cache::<Layouts>().set(id, layout.clone()));
        layout
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::sync::Arc::new(layout(ctx, value, style, overflow))
}

pub fn layout(ctx: &Context, value: &str, style: TextStyle, overflow: Overflow) -> TextLayout {
    let style = style.normalized();
    let mut lines = Vec::new();
    let mut elided = false;

    match overflow {
        Overflow::Visible => {
            for paragraph in value.split('\n') {
                let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
                lines.push(Line::new(
                    paragraph.to_owned(),
                    width(ctx, paragraph, style),
                ));
            }
        }
        Overflow::Wrap(limit) => {
            for paragraph in value.split('\n') {
                let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
                wrap_lines(ctx, style, paragraph, limit.max(0.0), true, &mut lines);
            }
        }
        Overflow::WrapWord(limit) => {
            for paragraph in value.split('\n') {
                let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
                wrap_lines(ctx, style, paragraph, limit.max(0.0), false, &mut lines);
            }
        }
        Overflow::Ellipsis(limit) | Overflow::EllipsisKeepingSpace(limit) => {
            let keep_space = matches!(overflow, Overflow::EllipsisKeepingSpace(_));
            let first = value.split('\n').next().unwrap_or_default();
            let first = first.strip_suffix('\r').unwrap_or(first);
            let natural_width = width(ctx, first, style);
            let limit = limit.max(0.0);
            elided = natural_width > limit || value.contains('\n');
            let line = if elided {
                let ellipsis = "…";
                if width(ctx, ellipsis, style) > limit {
                    Line::new(String::new(), 0.0)
                } else {
                    let fits = |prefix: &str| {
                        if keep_space {
                            width(ctx, &format!("{prefix}{ellipsis}"), style) <= limit
                        } else {
                            width(ctx, &format!("{}{ellipsis}", prefix.trim_end()), style) <= limit
                        }
                    };
                    let count = prefix_that_fits(first, fits);
                    let text = if keep_space {
                        format!("{}{ellipsis}", &first[..count])
                    } else {
                        format!("{}{ellipsis}", first[..count].trim_end())
                    };
                    let advance = width(ctx, &text, style);
                    Line::new(text, advance)
                }
            } else {
                Line::new(first.to_owned(), natural_width)
            };
            lines.push(line);
        }
    }

    let mut size = Vec2::ZERO;
    for line in &mut lines {
        (line.height, line.baseline) = line_metrics(ctx, &line.text, style);
        size.x = size.x.max(line.width);
        size.y += line.height;
    }
    let line_height = lines[0].height;
    let baseline = lines[0].baseline;
    TextLayout {
        lines,
        size,
        line_height,
        baseline,
        elided,
        style,
    }
}

fn wrap_lines(
    ctx: &Context,
    style: TextStyle,
    mut text: &str,
    limit: f32,
    break_words: bool,
    lines: &mut Vec<Line>,
) {
    let width_of = |text: &str| width(ctx, text, style);
    // Only measure the full string once, before falling back to incremental breaks.
    let full_width = width_of(text);
    if full_width <= limit || text.is_empty() {
        lines.push(Line::new(text.to_owned(), full_width));
        return;
    }

    while !text.is_empty() {
        let end = wrapped_prefix(text, limit, break_words, width_of);
        let line = text[..end].trim_end_matches([' ', '\t']);
        lines.push(Line::new(line.to_owned(), width_of(line)));
        text = text[end..].trim_start_matches([' ', '\t']);
    }
}

/// The prefix of `text` that fits `limit`.
///
/// `break_words` mirrors CSS `overflow-wrap`: with `break-word` (`true`) a single word wider than
/// the row advances by at least one grapheme so it always makes progress; with `normal` (`false`)
/// the overlong word is emitted whole and overflows its row instead.
pub(crate) fn wrapped_prefix(
    text: &str,
    limit: f32,
    break_words: bool,
    width_of: impl Fn(&str) -> f32,
) -> usize {
    let mut end = 0;
    for (offset, opportunity) in linebreaks(text) {
        let candidate = text[..offset].trim_end_matches([' ', '\t']);
        if width_of(candidate) > limit {
            if end == 0 {
                if !break_words {
                    // `overflow-wrap: normal`: the unbreakable word stays on this line.
                    return offset.max(candidate.len());
                }
                // An overlong word still advances by one complete grapheme.
                let fitting = prefix_that_fits(candidate, |prefix| width_of(prefix) <= limit);
                return fitting.max(candidate.graphemes(true).next().map_or(offset, str::len));
            }
            break;
        }
        end = offset;
        if opportunity == BreakOpportunity::Mandatory {
            break;
        }
    }
    end
}

/// The longest fitting grapheme prefix. Font advances are generally monotonic.
fn prefix_that_fits(value: &str, fits: impl Fn(&str) -> bool) -> usize {
    let mut ends: Vec<_> = value
        .grapheme_indices(true)
        .map(|(offset, _)| offset)
        .collect();
    ends.push(value.len());
    let count = ends.partition_point(|&end| fits(&value[..end]));
    ends[count.saturating_sub(1)]
}

/// Paint a single shaped run with an explicit alphabetic baseline.
pub fn paint_baseline(
    painter: &Painter,
    baseline: Pos2,
    value: &str,
    style: TextStyle,
    color: Color32,
) {
    if value.is_empty() || color == Color32::TRANSPARENT {
        return;
    }
    let style = style.normalized();
    #[cfg(target_arch = "wasm32")]
    if web::paint(painter, baseline, value, style, color) {
        return;
    }

    let galley = egui_run(painter.ctx(), value, style, color);
    if let Some(first) = galley.rows.first().and_then(|row| row.glyphs.first()) {
        painter.galley(baseline - vec2(0.0, first.pos.y), galley, color);
    }
}

/// Lay out and paint text with the position at the top left of the first line box.
pub fn paint(painter: &Painter, position: Pos2, value: &str, style: TextStyle, color: Color32) {
    layout(painter.ctx(), value, style, Overflow::Visible).paint(painter, position, color);
}

/// Paint a text run positioned relative to its CSS line box.
pub fn paint_aligned(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    value: impl AsRef<str>,
    style: TextStyle,
    color: Color32,
) {
    let layout = layout(painter.ctx(), value.as_ref(), style, Overflow::Visible);
    let position = aligned_position(anchor, align, layout.size);
    layout.paint(painter, position, color);
}

pub(crate) fn aligned_position(anchor: Pos2, align: Align2, size: Vec2) -> Pos2 {
    let mut position = align.anchor_size(anchor, size).min;
    if align.y() == egui::Align::Center {
        // Match Blink Flexbox `align-items: center` CSS-pixel rounding (`16.5 -> 17.0`).
        position.y = position.y.round();
    }
    position
}

/// Vertical nudge, in CSS px, for text centered inside a fixed-height CSS flex row.
///
/// Chromium only enables sub-pixel text positioning at DPR >= 1.5. Below that a
/// centered run whose line box has a half-pixel remainder snaps onto the same device
/// row as the whole-pixel baseline, but above it the remainder becomes a whole extra
/// device pixel. Reference TurboWarp shows this for the Menu Bar labels
/// (`reference/scratch-gui/src/components/menu-bar/menu-bar.css:41,63-65`,
/// `css/units.css:8,25`): the same DOM line box paints its ink one CSS px lower at
/// DPR=2 than at DPR=1.
///
/// Apply this to a centered run's anchor `y` to reproduce that HiDPI row. It is 0.0
/// below the threshold, so 1x layout is untouched.
pub fn hidpi_centered_offset(pixels_per_point: f32) -> f32 {
    if pixels_per_point >= 1.5 { 1.0 } else { 0.0 }
}

/// Map a string to a deterministic representative DOM line-metrics probe key so ASCII, CJK,
/// Arabic, Hebrew, and Emoji runs reuse cached line-box metrics instead of reflowing per string.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn line_metrics_probe(value: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;

    if value.is_ascii() {
        return Cow::Borrowed("Mg");
    }

    let mut has_cjk = false;
    let mut has_arabic = false;
    let mut has_hebrew = false;
    let mut has_emoji = false;

    for c in value.chars() {
        if c.is_ascii() {
            continue;
        }
        match c as u32 {
            // Directional isolate/mark controls do not select fallback fonts.
            0x200E | 0x200F | 0x2066..=0x2069 => {}
            0x3000..=0x30FF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF => has_cjk = true,
            0x0600..=0x06FF
            | 0x0750..=0x077F
            | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF => has_arabic = true,
            0x0590..=0x05FF | 0xFB1D..=0xFB4F => has_hebrew = true,
            0x1F300..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F | 0x200D => has_emoji = true,
            _ => return Cow::Borrowed(value),
        }
    }

    match (has_cjk, has_arabic, has_hebrew, has_emoji) {
        (false, false, false, false) => Cow::Borrowed("Mg"),
        (true, false, false, false) => Cow::Borrowed("Mgあ"),
        (false, true, false, false) => Cow::Borrowed("Mgع"),
        (false, false, true, false) => Cow::Borrowed("Mgא"),
        (false, false, false, true) => Cow::Borrowed("Mg😀"),
        _ => {
            let mut probe = String::from("Mg");
            if has_cjk {
                probe.push('あ');
            }
            if has_arabic {
                probe.push('ع');
            }
            if has_hebrew {
                probe.push('א');
            }
            if has_emoji {
                probe.push('😀');
            }
            Cow::Owned(probe)
        }
    }
}

/// An egui label with the same measurement and rasterization as [`paint`].
pub struct Label<'a> {
    value: &'a str,
    style: TextStyle,
    color: Option<Color32>,
    overflow: Overflow,
}

impl<'a> Label<'a> {
    pub fn new(value: &'a str) -> Self {
        Self {
            value,
            style: TextStyle::gui(crate::metrics::MENU_BAR_STANDARD_FONT_SIZE),
            color: None,
            overflow: Overflow::Visible,
        }
    }

    pub fn style(mut self, style: TextStyle) -> Self {
        self.style = style;
        self
    }

    pub fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn wrap(mut self) -> Self {
        self.overflow = Overflow::Wrap(0.0);
        self
    }

    /// CSS default wrapping (`overflow-wrap: normal`): break at line boundaries only, letting a
    /// single overlong word overflow the row instead of mid-word.
    pub fn wrap_word(mut self) -> Self {
        self.overflow = Overflow::WrapWord(0.0);
        self
    }

    pub fn ellipsis(mut self) -> Self {
        self.overflow = Overflow::Ellipsis(0.0);
        self
    }
}

impl Widget for Label<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let limit = ui.available_width();
        let overflow = match self.overflow {
            Overflow::Wrap(_) => Overflow::Wrap(limit),
            Overflow::WrapWord(_) => Overflow::WrapWord(limit),
            Overflow::Ellipsis(_) => Overflow::Ellipsis(limit),
            Overflow::EllipsisKeepingSpace(_) => Overflow::EllipsisKeepingSpace(limit),
            other => other,
        };
        let layout = layout(ui.ctx(), self.value, self.style, overflow);
        let (rect, response) = ui.allocate_exact_size(layout.size, Sense::hover());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), self.value)
        });
        if ui.is_rect_visible(rect) {
            layout.paint(
                ui.painter(),
                rect.min,
                self.color.unwrap_or_else(|| ui.visuals().text_color()),
            );
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kana_caret_correction_preserves_complex_runs() {
        assert!(is_simple_hiragana_run("ひょうじ"));
        for text in [
            "ひ",
            "ひょ うじ",
            "ひょうし\u{3099}",
            "ひょうじ1",
            "表示",
            "AV",
        ] {
            assert!(!is_simple_hiragana_run(text), "{text}");
        }
    }

    #[test]
    fn center_aligned_text_rounds_y_for_dpr2_baseline_parity() {
        // 48px Menu Bar center (24.0) with 15px odd line height: 24.0 - 7.5 = 16.5 -> 17.0.
        let centered = aligned_position(pos2(10.0, 24.0), Align2::LEFT_CENTER, vec2(40.0, 15.0));
        assert_eq!(centered.y, 17.0);
        assert_eq!(centered.x, 10.0);

        // Even line heights stay exact.
        let even = aligned_position(pos2(10.0, 24.0), Align2::CENTER_CENTER, vec2(40.0, 16.0));
        assert_eq!(even.y, 16.0);

        // Top/bottom alignment is not rounded.
        let top = aligned_position(pos2(10.0, 24.5), Align2::LEFT_TOP, vec2(40.0, 15.0));
        assert_eq!(top.y, 24.5);
    }

    /// Menu Bar label geometry: `align-items: center` over the 48px `$menu-bar-height`
    /// (scratch-gui components/menu-bar/menu-bar.css:41,63-65, css/units.css:8) with the
    /// 12px bold GUI label (css/units.css:25). The DOM probe reports a 14.5px line box
    /// with an 11.5px baseline offset for that run.
    const MENU_BAR_CENTER_Y: f32 = 24.0;
    const MENU_LABEL_LINE_HEIGHT: f32 = 14.5;

    fn menu_label_top(pixels_per_point: f32) -> f32 {
        aligned_position(
            pos2(0.0, MENU_BAR_CENTER_Y),
            Align2::LEFT_CENTER,
            vec2(40.0, MENU_LABEL_LINE_HEIGHT),
        )
        .y + hidpi_centered_offset(pixels_per_point)
    }

    #[test]
    fn menu_bar_label_position_matches_turbowarp_at_dpr1() {
        // Reference TurboWarp DPR=1 puts "File"/"Addons" ink on rows 19..27.
        assert_eq!(hidpi_centered_offset(1.0), 0.0);
        assert_eq!(menu_label_top(1.0), 17.0);
    }

    #[test]
    fn menu_bar_label_position_matches_turbowarp_at_dpr2() {
        // Reference TurboWarp `default-light-red-dpr2` puts the same labels on device
        // rows 41..57 (CSS 20.5..28.5), exactly one CSS px lower than at DPR=1.
        assert_eq!(hidpi_centered_offset(2.0), 1.0);
        assert_eq!(menu_label_top(2.0), 18.0);
        // The line box itself never moves; only the paint offset changes.
        let aligned = aligned_position(
            pos2(0.0, MENU_BAR_CENTER_Y),
            Align2::LEFT_CENTER,
            vec2(40.0, MENU_LABEL_LINE_HEIGHT),
        );
        assert_eq!(aligned.y, 17.0);
    }

    #[test]
    fn menu_bar_label_offset_moves_exactly_two_device_px_at_dpr2() {
        // The fix lowers centered text by 1 CSS px above DPR 1.5, i.e. 2 device px at 2x,
        // which is what moves Reference-parity ink from 39..55 to 41..57.
        let dpr1_css = menu_label_top(1.0);
        let dpr2_css = menu_label_top(2.0);
        assert_eq!(dpr2_css - dpr1_css, 1.0);
        assert_eq!((dpr2_css - dpr1_css) * 2.0, 2.0);
    }

    #[test]
    fn hidpi_centered_offset_activates_only_at_hidpi_scale_factors() {
        for ppp in [1.0_f32, 1.25] {
            assert_eq!(hidpi_centered_offset(ppp), 0.0, "ppp={ppp} must stay 1x");
        }
        for ppp in [1.5_f32, 2.0, 3.0] {
            assert_eq!(
                hidpi_centered_offset(ppp),
                1.0,
                "ppp={ppp} must get the HiDPI row"
            );
        }
    }

    #[test]
    fn line_metrics_probe_buckets_known_scripts_deterministically() {
        assert_eq!(line_metrics_probe("File"), "Mg");
        assert_eq!(line_metrics_probe("\u{2066}60 FPS\u{2069}"), "Mg");
        assert_eq!(line_metrics_probe("ファイル 123"), "Mgあ");
        assert_eq!(line_metrics_probe("ملف 60"), "Mgع");
        assert_eq!(line_metrics_probe("קובץ 60"), "Mgא");
        assert_eq!(line_metrics_probe("Cat 😀"), "Mg😀");
        assert_eq!(line_metrics_probe("👨‍👩‍👧‍👦"), "Mg😀");

        // Mixed known scripts produce canonical fixed-order probes.
        assert_eq!(line_metrics_probe("مرحبا 😀"), "Mgع😀");
        assert_eq!(line_metrics_probe("😀 日本語 קובץ"), "Mgあא😀");

        // Unclassified non-ASCII scripts fall back to the input string.
        assert_eq!(line_metrics_probe("Привет"), "Привет");
        assert_eq!(line_metrics_probe("Ελληνικά"), "Ελληνικά");
    }

    /// A run's shaping direction, and why a block number field cannot inherit the GUI locale's.
    ///
    /// Scratch Blocks wraps an editable `math_number` field in an LTR embedding
    /// (`scratch-blocks/core/field.js:641-648`) so a negative value keeps its sign in front. A
    /// canvas with CSS `direction: "rtl"` — what a right-to-left page gives every run by default —
    /// treats the `-` of `-23` as neutral and moves it behind the digits, which is the reported
    /// `23-` bug.
    #[test]
    fn text_direction_pins_block_number_fields_left_to_right() {
        let pinned = TextStyle::new(Font::Blocks, 16.0).direction(TextDirection::Ltr);
        assert_eq!(pinned.resolved_direction(), TextDirection::Ltr);
        // The value text itself is never rewritten; only the shaping direction changes.
        for value in ["-23", "-5", "-100.5"] {
            assert_eq!(value.chars().next(), Some('-'));
            assert!(!pinned.resolved_direction().is_rtl());
        }

        // A style that leaves the direction unset inherits the GUI locale, which is how the
        // ambient canvas context behaves without the per-run pin.
        let ambient = TextStyle::new(Font::Blocks, 16.0);
        assert_eq!(ambient.direction, None);
        assert_eq!(
            ambient.resolved_direction(),
            if is_rtl() {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            }
        );

        // Both directions round-trip, so a genuinely right-to-left GUI run can still pin RTL.
        assert!(TextDirection::Rtl.is_rtl());
        assert!(!TextDirection::Ltr.is_rtl());
        assert_eq!(
            TextStyle::new(Font::Gui, 12.0)
                .direction(TextDirection::Rtl)
                .resolved_direction(),
            TextDirection::Rtl
        );
    }
}
