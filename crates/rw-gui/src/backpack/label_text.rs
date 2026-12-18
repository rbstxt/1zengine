//! Opaque-canvas text for the backpack header label.
//!
//! TurboWarp renders the header label as HTML text on the opaque `$ui-white` header
//! fill (scratch-gui components/backpack/backpack.css:11-15), so Chromium rasterizes
//! it with LCD subpixel antialiasing. `rw_theme::text` paints through a *transparent*
//! Canvas2D tile, which Chromium rasterizes with grayscale coverage only; that
//! mismatch is the remaining `backpack_bar` pixeldiff (colored fringes in the
//! reference vs equal RGB channels here).
//!
//! Painting the label onto an opaque tile filled with the header colour makes the
//! browser use the same LCD rasterizer it uses for the reference DOM, exactly like
//! `rw-blocks` `browser_text::paint_opaque_label` does for toolbox category labels
//! (scratch-blocks/core/css.js:859-865,1330-1342).

#[cfg(target_arch = "wasm32")]
use egui::cache::FramePublisher;
#[cfg(target_arch = "wasm32")]
use egui::{Color32, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
#[cfg(target_arch = "wasm32")]
use js_sys::{
    Array, Function, Reflect, Uint8ClampedArray,
    wasm_bindgen::{JsCast, JsValue},
};
#[cfg(target_arch = "wasm32")]
use rw_theme::text::{TextLayout, TextStyle};

/// One cached opaque label texture plus the device-pixel origin it must be blitted to.
#[cfg(target_arch = "wasm32")]
type LabelTiles = FramePublisher<egui::Id, TextureHandle>;

/// Paint the label's CSS line box onto an opaque tile before uploading it.
#[cfg(target_arch = "wasm32")]
pub(super) fn paint_opaque_at(
    painter: &Painter,
    position: Pos2,
    bounds: Rect,
    layout: &TextLayout,
    style: TextStyle,
    foreground: Color32,
    background: Color32,
) -> Option<()> {
    if background.a() != u8::MAX || layout.size.x <= 0.0 || layout.size.y <= 0.0 {
        return None;
    }
    let ppp = painter.pixels_per_point();
    // scratch-gui components/backpack/backpack.css:13-15 (padding: 0.25rem;
    // font-size: 0.85rem): the label is one line tall, so the tile is exactly the
    // layout box grown out to whole device pixels, clipped to the header interior so
    // the opaque blit can never cover the 1px `$ui-black-transparent` border
    // (backpack.css:11).
    let clamp = |value: f32, low: f32, high: f32| value.max(low).min(high);
    // Grow by one device pixel on each side (rw-theme/web.rs rasterize does the same)
    // so a glyph's side bearing or AA fringe is never clipped; the extra ring is filled
    // with the same header colour, so it is invisible.
    let pad = 1.0;
    let left = clamp(
        (position.x * ppp).floor() - pad,
        bounds.left() * ppp,
        bounds.right() * ppp,
    );
    let top = clamp(
        (position.y * ppp).floor() - pad,
        bounds.top() * ppp,
        bounds.bottom() * ppp,
    );
    let right = clamp(
        ((position.x + layout.size.x) * ppp).ceil() + pad,
        left,
        bounds.right() * ppp,
    );
    let bottom = clamp(
        ((position.y + layout.size.y) * ppp).ceil() + pad,
        top,
        bounds.bottom() * ppp,
    );
    let tile = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
    let size = [
        usize::try_from(tile.width() as i64).ok()?,
        usize::try_from(tile.height() as i64).ok()?,
    ];
    if size.contains(&0)
        || size.iter().max().copied()? > painter.ctx().input(|i| i.max_texture_side)
    {
        return None;
    }
    let offset = position.to_vec2() * ppp - tile.min.to_vec2();
    let font = style.canvas_font();
    let rtl = rw_theme::text::is_rtl();

    let mut id = egui::Id::new((&font, rtl, foreground, background, size, ppp.to_bits()));
    id = id.with((offset.x.to_bits(), offset.y.to_bits()));
    for line in &layout.lines {
        id = id.with((&line.text, line.baseline.to_bits(), line.height.to_bits()));
    }

    let ctx = painter.ctx();
    let cached = ctx.memory_mut(|mem| mem.caches.cache::<LabelTiles>().get(&id).cloned());
    let texture = match cached {
        Some(texture) => texture,
        None => {
            let document = property(&js_sys::global(), "document")?;
            let canvas = call(&document, "createElement", ["canvas".into()])?;
            let [w, h] = size.map(|edge| edge as u32);
            set(&canvas, "width", w)?;
            set(&canvas, "height", h)?;
            // `alpha: false` is what selects Chromium's LCD text rasterizer.
            let options = js_sys::Object::new();
            set(&options, "alpha", false)?;
            set(&options, "willReadFrequently", true)?;
            let context = call(&canvas, "getContext", ["2d".into(), options.into()])?;
            let css_color = |color: Color32| {
                let [r, g, b, a] = color.to_srgba_unmultiplied();
                format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
            };
            // The header fill is the opaque backdrop the reference label sits on.
            set(&context, "fillStyle", css_color(background))?;
            call(
                &context,
                "fillRect",
                [0.into(), 0.into(), w.into(), h.into()],
            )?;
            call(
                &context,
                "setTransform",
                [ppp, 0.0, 0.0, ppp, offset.x, offset.y].map(JsValue::from),
            )?;
            set(&context, "font", font)?;
            set(&context, "direction", if rtl { "rtl" } else { "ltr" })?;
            set(&context, "textAlign", "left")?;
            set(&context, "textBaseline", "alphabetic")?;
            set(&context, "fillStyle", css_color(foreground))?;
            let mut line_top = 0.0;
            for line in &layout.lines {
                call(
                    &context,
                    "fillText",
                    [
                        line.text.as_str().into(),
                        0.into(),
                        (line_top + line.baseline).into(),
                    ],
                )?;
                line_top += line.height;
            }
            let data = call(
                &context,
                "getImageData",
                [0.into(), 0.into(), w.into(), h.into()],
            )?;
            let pixels = property(&data, "data")?
                .dyn_into::<Uint8ClampedArray>()
                .ok()?;
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels.to_vec());
            ctx.load_texture("backpack header label", image, TextureOptions::NEAREST)
        }
    };

    let to_points = |point: Pos2| (point.to_vec2() / ppp).to_pos2();
    painter.image(
        texture.id(),
        Rect::from_min_max(to_points(tile.min), to_points(tile.max)),
        Rect::from_min_max(Pos2::ZERO, vec2(1.0, 1.0).to_pos2()),
        Color32::WHITE,
    );
    ctx.memory_mut(|mem| mem.caches.cache::<LabelTiles>().set(id, texture));
    Some(())
}

#[cfg(target_arch = "wasm32")]
fn property(target: &JsValue, name: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(name)).ok()
}

#[cfg(target_arch = "wasm32")]
fn call(target: &JsValue, name: &str, args: impl IntoIterator<Item = JsValue>) -> Option<JsValue> {
    let method: Function = property(target, name)?.dyn_into().ok()?;
    method.apply(target, &Array::from_iter(args)).ok()
}

#[cfg(target_arch = "wasm32")]
fn set(target: &JsValue, name: &str, value: impl Into<JsValue>) -> Option<()> {
    Reflect::set(target, &name.into(), &value.into())
        .ok()?
        .then_some(())
}
