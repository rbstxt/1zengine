use egui::{Rect, Vec2, pos2};

#[cfg(target_arch = "wasm32")]
use egui::{Color32, Painter, Pos2, TextureHandle, TextureOptions, cache::FramePublisher, vec2};
#[cfg(target_arch = "wasm32")]
use js_sys::{
    Array, Function, Reflect, Uint8ClampedArray,
    wasm_bindgen::{JsCast, JsValue},
};
#[cfg(target_arch = "wasm32")]
use rw_theme::text::{TextLayout, TextStyle};

fn label_tile(rect: Rect, pixels_per_point: f32) -> Rect {
    let min = rect.min.to_vec2() * pixels_per_point;
    let max = rect.max.to_vec2() * pixels_per_point;
    Rect::from_min_max(
        pos2(min.x.floor(), min.y.floor()),
        pos2(max.x.ceil(), max.y.ceil()),
    )
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn property(target: &JsValue, name: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(name)).ok()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn call(
    target: &JsValue,
    name: &str,
    args: impl IntoIterator<Item = JsValue>,
) -> Option<JsValue> {
    let method: Function = property(target, name)?.dyn_into().ok()?;
    method.apply(target, &Array::from_iter(args)).ok()
}

#[cfg(target_arch = "wasm32")]
fn set(target: &JsValue, name: &str, value: impl Into<JsValue>) -> Option<()> {
    Reflect::set(target, &name.into(), &value.into())
        .ok()?
        .then_some(())
}

/// Expose the flyout draw inputs to the browser parity suite when it installs
/// its probe before startup. Ordinary editor sessions skip the per-frame JS calls.
#[cfg(target_arch = "wasm32")]
pub(crate) fn capture_palette(editor: &mut crate::Editor, clip: Rect) -> Option<()> {
    use crate::layout::Visual;
    use serde_json::json;

    thread_local! {
        static PROBE: Option<JsValue> = property(&js_sys::global(), "__rwPaletteProbe")
            .filter(JsValue::is_object);
    }

    let probe = PROBE.with(Clone::clone)?;
    let request = property(&probe, "request")?.as_string()?;
    let request: serde_json::Value = serde_json::from_str(&request).ok()?;
    let category = request["category"].as_str()?;
    let index = editor
        .flyout
        .categories
        .iter()
        .position(|cat| cat.id == category)?;
    let start = editor.flyout.categories[index].y;
    let end = editor
        .flyout
        .categories
        .get(index + 1)
        .map_or(f32::INFINITY, |cat| cat.y);
    if let Some(scroll) = request["scroll"].as_f64() {
        // Input clamps the ordinary scroll on every frame. Keep the requested
        // audit camera in place until the screenshot has been taken.
        editor.flyout_scroll = (scroll as f32).max(0.0);
        editor.flyout_scroll_target = None;
    }
    if !property(&probe, "result")?.is_null() {
        return Some(());
    }
    let view = editor.flyout_view(clip);
    let rect = |rect: Rect| [rect.left(), rect.top(), rect.width(), rect.height()];
    let color = |color: Color32| {
        let [r, g, b, _] = color.to_srgba_unmultiplied();
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let blocks: Vec<_> = editor.flyout.layout.scripts.iter().filter_map(|script| {
        let root = editor.flyout.workspace.blocks.get(&script.root)?;
        if root.at.y < start || root.at.y >= end {
            return None;
        }
        let parts: Vec<_> = script.blocks.iter().map(|placed| {
            let block = &editor.flyout.workspace.blocks[&placed.id];
            let measure = &placed.measure;
            let labels: Vec<_> = measure.decorations.iter().filter_map(|visual| {
                match visual {
                    Visual::Text { text, .. } if !text.is_empty() => Some(text),
                    _ => None,
                }
            }).collect();
            let arrows = measure.decorations.iter().filter(|visual| {
                matches!(visual, Visual::Image { source, .. } if source.starts_with("dropdown-arrow"))
            }).count();
            let fields: Vec<_> = measure.fields.iter().map(|field| {
                (&field.arg.name, &field.arg.kind)
            }).collect();
            json!({
                "opcode": block.opcode,
                "shape": format!("{:?}", measure.outline.shape),
                "shadow": block.shadow,
                "labels": labels,
                "arrows": arrows,
                "fields": fields,
                "fill": color(measure.colors[0]),
                "stroke": color(measure.colors[2]),
            })
        }).collect();
        Some(json!({
            "opcode": root.opcode,
            "rect": rect(view.rect(script.bounds)),
            "parts": parts,
        }))
    }).collect();
    let result = json!({
        "clip": rect(clip),
        "scroll": editor.flyout_scroll,
        "blocks": blocks,
    });
    set(&probe, "result", result.to_string())
}

#[cfg(target_arch = "wasm32")]
type LabelTiles = FramePublisher<egui::Id, TextureHandle>;

/// Paint the CSS category label on its opaque row color so the browser can use
/// the same LCD text rasterizer as the HTML toolbox (scratch-blocks/core/css.js:859-865,1330-1342).
///
/// `align` is the CSS `text-align` of the run: the toolbox rows centre it, while the
/// `goog-menuitem` rows of a context menu left-align it (`scratch-blocks/core/css.js:1097-1104`
/// is HTML text, so Chromium gives it LCD coverage just like the toolbox labels).
#[cfg(target_arch = "wasm32")]
pub(crate) fn paint_opaque_label(
    painter: &Painter,
    rect: Rect,
    layout: &TextLayout,
    style: TextStyle,
    foreground: Color32,
    background: Color32,
    align: egui::Align,
) -> Option<()> {
    if background.a() != u8::MAX || rect.is_negative() || !rect.is_finite() {
        return None;
    }
    let ppp = painter.pixels_per_point();
    let tile = label_tile(rect, ppp);
    let size = [tile.width() as usize, tile.height() as usize];
    if size.contains(&0) || size.into_iter().max()? > painter.ctx().input(|i| i.max_texture_side) {
        return None;
    }
    let (anchor_x, text_align) = match align {
        egui::Align::Min => (rect.left(), "left"),
        egui::Align::Max => (rect.right(), "right"),
        egui::Align::Center => (rect.center().x, "center"),
    };
    let offset = vec2(anchor_x * ppp, rect.top() * ppp) - tile.min.to_vec2();
    let font = style.canvas_font();
    let rtl = rw_theme::text::is_rtl();
    let mut id = egui::Id::new((
        &font,
        rtl,
        foreground,
        background,
        size,
        ppp.to_bits(),
        text_align,
    ));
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
            let options = js_sys::Object::new();
            set(&options, "alpha", false)?;
            set(&options, "willReadFrequently", true)?;
            let context = call(&canvas, "getContext", ["2d".into(), options.into()])?;
            let css_color = |color: Color32| {
                let [r, g, b, a] = color.to_srgba_unmultiplied();
                format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
            };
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
            set(&context, "textAlign", text_align)?;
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
            ctx.load_texture("block category label", image, TextureOptions::NEAREST)
        }
    };
    ctx.memory_mut(|mem| mem.caches.cache::<LabelTiles>().set(id, texture.clone()));
    let to_points = |point: Pos2| (point.to_vec2() / ppp).to_pos2();
    painter.image(
        texture.id(),
        Rect::from_min_max(to_points(tile.min), to_points(tile.max)),
        Rect::from_min_max(Pos2::ZERO, Vec2::splat(1.0).to_pos2()),
        Color32::WHITE,
    );
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_label_tile_keeps_fractional_placement_inside_the_texture() {
        // Toolbox CSS sets the row to 60px wide and gives the text a 28px
        // top inset (scratch-blocks/core/css.js:1300,1331,1345-1349).
        use crate::toolbox::{CATEGORY_LABEL_FONT_SIZE, CATEGORY_LABEL_TOP_OFFSET, CATEGORY_WIDTH};

        let rect = Rect::from_min_size(
            pos2(0.0, CATEGORY_LABEL_TOP_OFFSET),
            Vec2::new(CATEGORY_WIDTH, CATEGORY_LABEL_FONT_SIZE),
        );
        let scale = 2.0;
        let tile = label_tile(rect, scale);
        assert_eq!(tile.min, pos2(0.0, 56.0));
        assert_eq!(tile.max, pos2(120.0, 77.0));
        let scroll = Vec2::new(0.0, -0.5);
        let scrolled = label_tile(rect.translate(scroll), scale);
        assert_eq!(scrolled, tile.translate(scroll * scale));
    }
}
