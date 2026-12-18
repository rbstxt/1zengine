//! Paint text over an opaque background through the browser's LCD text rasterizer.
//!
//! `text::paint` reads back premultiplied glyph coverage from a transparent 2D canvas, which
//! always yields grayscale antialiasing. Chromium only enables LCD (subpixel) coverage when the
//! glyphs are drawn onto an *opaque* canvas, which is what the reference GUI does for every
//! label drawn on a solid panel (`.sprite-info` over `$ui-white`, `label.css` labels, input
//! values over `$input-background`). Painting those runs through here reproduces the reference's
//! colored glyph fringes instead of flat gray ones.
//!
//! Mirrors `crates/rw-blocks/src/browser_text.rs` (`paint_opaque_label`), which already matches
//! Chromium for the toolbox category rail, but stays inside `rw-theme`'s existing `web-sys`
//! features so no new dependency is needed.

use egui::{Color32, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2};
use wasm_bindgen::JsCast as _;
use web_sys::{CanvasRenderingContext2d, ContextAttributes2d, HtmlCanvasElement, ImageData};

use super::TextLayout;

fn tile_rect(rect: Rect, pixels_per_point: f32) -> Rect {
    let min = rect.min.to_vec2() * pixels_per_point;
    let max = rect.max.to_vec2() * pixels_per_point;
    Rect::from_min_max(
        pos2(min.x.floor(), min.y.floor()),
        pos2(max.x.ceil(), max.y.ceil()),
    )
}

type TileCache = super::TextTiles<egui::Id, TextureHandle>;

/// Paint `layout` (positioned by its CSS line box at `rect`) onto an opaque `background` tile
/// using the browser's LCD text rasterizer.
///
/// `rect` must be the CSS line box (`layout.size`), and `background` must be fully opaque: a
/// translucent fill would force Chromium back to grayscale coverage and change the fringe colors.
/// Returns `None` when no tile can be built and the caller must fall back to the grayscale painter.
pub fn paint_opaque_raw(
    painter: &egui::Painter,
    rect: Rect,
    layout: &TextLayout,
    foreground: Color32,
    background: Color32,
) -> Option<()> {
    let (texture, dst) = tile(painter, rect, layout, foreground, background)?;
    painter.image(
        texture.id(),
        dst,
        Rect::from_min_max(Pos2::ZERO, Vec2::splat(1.0).to_pos2()),
        Color32::WHITE,
    );
    Some(())
}

/// Build the opaque LCD tile and install it into an already-reserved shape slot.
///
/// Widgets that draw a text caret after the run reserve a slot before the editor paints,
/// so the tile lands under the caret instead of covering it.
pub fn paint_opaque_into(
    painter: &egui::Painter,
    idx: egui::layers::ShapeIdx,
    rect: Rect,
    layout: &TextLayout,
    foreground: Color32,
    background: Color32,
) -> Option<()> {
    let (texture, dst) = tile(painter, rect, layout, foreground, background)?;
    painter.set(
        idx,
        egui::Shape::image(
            texture.id(),
            dst,
            Rect::from_min_max(Pos2::ZERO, Vec2::splat(1.0).to_pos2()),
            Color32::WHITE,
        ),
    );
    Some(())
}

fn tile(
    painter: &egui::Painter,
    rect: Rect,
    layout: &TextLayout,
    foreground: Color32,
    background: Color32,
) -> Option<(TextureHandle, Rect)> {
    if background.a() != u8::MAX || rect.is_negative() || !rect.is_finite() {
        return None;
    }
    let ppp = painter.pixels_per_point();
    let tile = tile_rect(rect, ppp);
    let size = [tile.width() as usize, tile.height() as usize];
    if size.contains(&0) || size.into_iter().max()? > painter.ctx().input(|i| i.max_texture_side) {
        return None;
    }
    // `layout` is laid out from its line-box top-left, so the offset only carries the
    // sub-pixel phase of `rect` inside the integer-aligned tile.
    let offset = rect.min.to_vec2() * ppp - tile.min.to_vec2();
    let font = layout.style.canvas_font();
    let rtl = layout.style.resolved_direction().is_rtl();
    let mut id = egui::Id::unique((
        &font,
        rtl,
        foreground,
        background,
        size,
        ppp.to_bits(),
        layout.style.letter_spacing.to_bits(),
    ));
    id = id.with((offset.x.to_bits(), offset.y.to_bits()));
    // The text and font key also determine the DOM word offsets.
    for line in &layout.lines {
        id = id.with((
            &line.text,
            line.baseline.to_bits(),
            line.height.to_bits(),
            super::web::kana_language(&line.text, layout.style),
        ));
    }
    let ctx = painter.ctx();
    let cached = ctx.memory_mut(|mem| mem.caches.cache::<TileCache>().get(&id).cloned());
    let texture = match cached {
        Some(texture) => texture,
        None => {
            let [w, h] = size.map(|edge| edge as u32);
            let image = rasterize(
                w, h, ppp, offset, &font, rtl, layout, foreground, background,
            )?;
            let texture = ctx.load_texture("opaque text", image, TextureOptions::NEAREST);
            ctx.memory_mut(|mem| mem.caches.cache::<TileCache>().set(id, texture.clone()));
            texture
        }
    };
    let to_points = |point: Pos2| (point.to_vec2() / ppp).to_pos2();
    Some((
        texture,
        Rect::from_min_max(to_points(tile.min), to_points(tile.max)),
    ))
}

#[allow(clippy::too_many_arguments)]
fn rasterize(
    width: u32,
    height: u32,
    ppp: f32,
    offset: Vec2,
    font: &str,
    rtl: bool,
    layout: &TextLayout,
    foreground: Color32,
    background: Color32,
) -> Option<egui::ColorImage> {
    let document = web_sys::window()?.document()?;
    let canvas = document
        .create_element("canvas")
        .ok()?
        .dyn_into::<HtmlCanvasElement>()
        .ok()?;
    canvas.set_width(width);
    canvas.set_height(height);
    let attributes = ContextAttributes2d::new();
    // `alpha: false` is what selects Chromium's LCD rasterizer; an explicit
    // `willReadFrequently` keeps the same rasterizer across repeated readbacks.
    attributes.set_alpha(false);
    attributes.set_will_read_frequently(true);
    let ctx = canvas
        .get_context_with_context_options("2d", &attributes)
        .ok()??
        .dyn_into::<CanvasRenderingContext2d>()
        .ok()?;
    let css_color = |color: Color32| {
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    };
    ctx.set_fill_style_str(&css_color(background));
    ctx.fill_rect(0.0, 0.0, f64::from(width), f64::from(height));
    let ppp = f64::from(ppp);
    ctx.set_transform(ppp, 0.0, 0.0, ppp, f64::from(offset.x), f64::from(offset.y))
        .ok()?;
    ctx.set_font(font);
    set_direction(&ctx, rtl);
    ctx.set_text_align("left");
    ctx.set_text_baseline("alphabetic");
    // CSS `letter-spacing` (`components/modal/modal.css:105`) must reach the LCD rasterizer too,
    // otherwise an opaque tile measures full width but paints tightly-spaced glyphs.
    set_letter_spacing(&ctx, layout.style.letter_spacing);
    ctx.set_fill_style_str(&css_color(foreground));
    let mut line_top = 0.0;
    for line in &layout.lines {
        super::web::fill_run(
            &ctx,
            &line.text,
            layout.style,
            line_top + f64::from(line.baseline),
        )?;
        line_top += f64::from(line.height);
    }
    let data: ImageData = ctx
        .get_image_data(0.0, 0.0, f64::from(width), f64::from(height))
        .ok()?;
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        &data.data().0,
    ))
}

fn set_direction(ctx: &CanvasRenderingContext2d, rtl: bool) {
    use wasm_bindgen::prelude::wasm_bindgen;
    #[wasm_bindgen]
    extern "C" {
        type CanvasDirectionExt;
        #[wasm_bindgen(method, setter = direction)]
        fn set_direction(this: &CanvasDirectionExt, value: &str);
    }
    ctx.unchecked_ref::<CanvasDirectionExt>()
        .set_direction(if rtl { "rtl" } else { "ltr" });
}

/// CSS `letter-spacing` for canvas text (`CanvasRenderingContext2D.letterSpacing`).
///
/// A style without spacing leaves the property at `normal` (this canvas is created per tile):
/// `0px` is not the same as `normal`, because an explicit value makes Chromium shape the run
/// word by word and drop the `kern` pairs that straddle a space (see
/// `text/web.rs::Canvas::set_font`). The reference's DOM text is shaped as one run.
fn set_letter_spacing(ctx: &CanvasRenderingContext2d, spacing: f32) {
    if spacing == 0.0 {
        return;
    }
    use wasm_bindgen::prelude::wasm_bindgen;
    #[wasm_bindgen]
    extern "C" {
        type CanvasLetterSpacingExt;
        #[wasm_bindgen(method, setter = letterSpacing)]
        fn set_letter_spacing(this: &CanvasLetterSpacingExt, value: &str);
    }
    ctx.unchecked_ref::<CanvasLetterSpacingExt>()
        .set_letter_spacing(&format!("{spacing}px"));
}
