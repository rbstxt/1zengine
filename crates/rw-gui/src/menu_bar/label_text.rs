//! Opaque-canvas text for the menu bar.
//!
//! TurboWarp renders every menu bar label as DOM text on an opaque surface: the
//! `$menu-bar-background` fill (`reference/scratch-gui/src/components/menu-bar/menu-bar.css:31-33`),
//! the title input's `background-clip: padding-box` fill
//! (`components/menu-bar/project-title-input.css:10-20`) or the white
//! `.feedback-button` (`components/menu-bar/menu-bar.css:108-112`). Chromium therefore
//! rasterizes those glyphs with LCD subpixel antialiasing.
//!
//! `rw_theme::text` paints through a *transparent* Canvas2D tile, which Chromium
//! rasterizes with grayscale coverage only. That is the remaining `menu_bar` pixeldiff:
//! the reference shows coloured fringes (RGB channels diverge along glyph edges) while
//! RustWarp paints equal channels.
//!
//! Painting the run onto an opaque tile filled with the local surface colour makes the
//! browser use the same LCD rasterizer it uses for the reference DOM, exactly like
//! `crate::backpack::label_text` does for the backpack header and `rw-blocks`
//! `browser_text::paint_opaque_label` does for toolbox category labels
//! (scratch-blocks/core/css.js:859-865,1330-1342).

#[cfg(target_arch = "wasm32")]
use egui::cache::FramePublisher;
#[cfg(target_arch = "wasm32")]
use egui::{Align2, Color32, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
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

/// The opaque surface a run is painted on: text colour, composited backdrop, and the CSS
/// box the opaque blit may cover.
#[derive(Clone, Copy)]
pub(super) struct Surface {
    pub foreground: egui::Color32,
    pub background: egui::Color32,
    // Read by the browser tile painter only; native builds keep it for `Copy` parity.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    gradient: Option<Backdrop>,
    pub clip: egui::Rect,
}

/// The rainbow accent's `$menu-bar-background-image` under a run.
///
/// The reference paints `.menu-bar { background-color: $menu-bar-background; background-image:
/// $menu-bar-background-image }` (scratch-gui components/menu-bar/menu-bar.css:31-33); the
/// rainbow theme sets an 11-stop 90deg gradient with alpha 0.75 (lib/themes/accent/rainbow.js:19).
/// The glyphs sit on that gradient, so the opaque tile has to reproduce it instead of falling
/// back to grayscale coverage.
#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct Backdrop {
    gradient: rw_theme::LinearGradient,
    /// The `.menu-bar` box the gradient spans.
    bar: egui::Rect,
    /// `$menu-bar-background`, under the gradient stops.
    base: egui::Color32,
    /// A translucent CSS fill over the bar, e.g. `$project-title-inactive`
    /// (components/menu-bar/project-title-input.css:14).
    veil: Option<egui::Color32>,
}

impl Surface {
    pub(super) fn new(
        foreground: egui::Color32,
        background: egui::Color32,
        clip: egui::Rect,
    ) -> Self {
        Self {
            foreground,
            background,
            gradient: None,
            clip,
        }
    }

    /// A run on the menu-bar fill itself.
    pub(super) fn on_bar(
        theme: &rw_theme::Theme,
        foreground: egui::Color32,
        clip: egui::Rect,
        bar: egui::Rect,
    ) -> Self {
        Self::new(foreground, theme.menu_bar_background, clip).with_bar_gradient(theme, bar)
    }

    /// Layer the theme's `background-image` over the flat fill when there is one.
    pub(super) fn with_bar_gradient(mut self, theme: &rw_theme::Theme, bar: egui::Rect) -> Self {
        self.gradient = theme.menu_bar_background_image.map(|gradient| Backdrop {
            gradient,
            bar,
            base: theme.menu_bar_background,
            veil: None,
        });
        self
    }

    /// Paint a translucent CSS fill over the bar gradient before the run.
    pub(super) fn with_veil(mut self, veil: egui::Color32) -> Self {
        if let Some(backdrop) = &mut self.gradient {
            backdrop.veil = Some(veil);
        }
        self
    }
}

/// Composite `top` over the opaque `bottom`, returning an opaque colour.
///
/// CSS paints `$ui-black-transparent` / `$project-title-inactive` over the menu bar fill
/// (`components/menu-bar/menu-bar.css:70-76`, `project-title-input.css:14`), so the
/// backdrop under the text is the alpha-composited surface, never the raw translucent one.
pub(super) fn over(bottom: egui::Color32, top: egui::Color32) -> egui::Color32 {
    // `Color32` stores premultiplied bytes, so the source channels must be read back
    // through `to_srgba_unmultiplied` before compositing (reading `r()/g()/b()` directly
    // would multiply a translucent surface by its own alpha twice).
    let [r, g, b, alpha] = top.to_srgba_unmultiplied();
    let [br, bg, bb, _] = bottom.to_srgba_unmultiplied();
    if alpha == u8::MAX {
        return egui::Color32::from_rgb(r, g, b);
    }
    let t = f32::from(alpha) / 255.0;
    let blend = |bottom: u8, top: u8| {
        (f32::from(bottom) * (1.0 - t) + f32::from(top) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    egui::Color32::from_rgb(blend(br, r), blend(bg, g), blend(bb, b))
}

/// Paint a run whose CSS line box starts at `position` (top-left) onto an opaque tile.
///
/// This is the same anchor `rw_theme::text::TextLayout::paint` uses, so glyph placement is
/// unchanged and only the antialiasing mode differs. `clip` is the CSS-space box the tile
/// may cover (the surface the run belongs to) so an opaque blit never repaints a
/// neighbouring control. Returns `None` when the browser path is unavailable or the
/// backdrop is not opaque, so the caller can fall back to `rw_theme`.
#[cfg(target_arch = "wasm32")]
pub(super) fn paint_opaque_at(
    painter: &Painter,
    position: Pos2,
    layout: &TextLayout,
    style: TextStyle,
    surface: Surface,
) -> Option<()> {
    let Surface {
        foreground,
        background,
        gradient,
        clip,
    } = surface;
    if background.a() != u8::MAX
        || !clip.is_positive()
        || layout.size.x <= 0.0
        || layout.size.y <= 0.0
    {
        return None;
    }
    let ctx = painter.ctx();
    let ppp = painter.pixels_per_point();
    // Grow by one device pixel on each side (rw-theme's rasterizer does the same) so a
    // glyph's side bearing or AA fringe is never clipped; the extra ring is filled with
    // the same surface colour, so it is invisible.
    let pad = 1.0;
    let clamp = |value: f32, low: f32, high: f32| value.max(low).min(high);
    let left = clamp(
        (position.x * ppp).floor() - pad,
        clip.left() * ppp,
        clip.right() * ppp,
    );
    let top = clamp(
        (position.y * ppp).floor() - pad,
        clip.top() * ppp,
        clip.bottom() * ppp,
    );
    let right = clamp(
        ((position.x + layout.size.x) * ppp).ceil() + pad,
        left,
        clip.right() * ppp,
    );
    let bottom = clamp(
        ((position.y + layout.size.y) * ppp).ceil() + pad,
        top,
        clip.bottom() * ppp,
    );
    let tile = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
    let size = [
        usize::try_from(tile.width() as i64).ok()?,
        usize::try_from(tile.height() as i64).ok()?,
    ];
    if size.contains(&0) || size.iter().max().copied()? > ctx.input(|i| i.max_texture_side) {
        return None;
    }
    let offset = position.to_vec2() * ppp - tile.min.to_vec2();
    let font = style.canvas_font();
    let rtl = rw_theme::text::is_rtl();

    let mut id = egui::Id::new((&font, rtl, foreground, background, size, ppp.to_bits()));
    id = id.with((offset.x.to_bits(), offset.y.to_bits()));
    if let Some(backdrop) = gradient {
        id = id.with((
            backdrop.gradient.css,
            backdrop.bar.left().to_bits(),
            backdrop.bar.right().to_bits(),
            backdrop.veil.map(|veil| veil.to_srgba_unmultiplied()),
        ));
    }
    for line in &layout.lines {
        id = id.with((&line.text, line.baseline.to_bits(), line.height.to_bits()));
    }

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
            // The surface fill is the opaque backdrop the reference label sits on. A gradient
            // surface starts from its `background-color` and gets the stops painted below.
            let base = gradient.map_or(background, |backdrop| backdrop.base);
            set(&context, "fillStyle", css_color(base))?;
            call(
                &context,
                "fillRect",
                [0.into(), 0.into(), w.into(), h.into()],
            )?;
            // User space is CSS px with the tile's device-pixel origin as the translation.
            call(
                &context,
                "setTransform",
                [ppp, 0.0, 0.0, ppp, -tile.min.x, -tile.min.y].map(JsValue::from),
            )?;
            if let Some(backdrop) = gradient {
                // CSS paints `background-image` over `background-color` (menu-bar.css:31-33);
                // `createLinearGradient` uses the same user space and stop positions, so the
                // tile reproduces the bar pixels under the glyphs.
                let gradient_object = call(
                    &context,
                    "createLinearGradient",
                    [
                        backdrop.bar.left().into(),
                        0.0.into(),
                        backdrop.bar.right().into(),
                        0.0.into(),
                    ],
                )?;
                for &(stop, color) in backdrop.gradient.stops {
                    call(
                        &gradient_object,
                        "addColorStop",
                        [stop.into(), css_color(color).into()],
                    )?;
                }
                let tile_rect = [
                    (tile.min.x / ppp).into(),
                    (tile.min.y / ppp).into(),
                    (tile.width() / ppp).into(),
                    (tile.height() / ppp).into(),
                ];
                set(&context, "fillStyle", gradient_object)?;
                call(&context, "fillRect", tile_rect.clone())?;
                if let Some(veil) = backdrop.veil {
                    set(&context, "fillStyle", css_color(veil))?;
                    call(&context, "fillRect", tile_rect)?;
                }
            }
            set(&context, "font", font)?;
            set(&context, "direction", if rtl { "rtl" } else { "ltr" })?;
            set(&context, "textAlign", "left")?;
            set(&context, "textBaseline", "alphabetic")?;
            set(&context, "fillStyle", css_color(foreground))?;
            // `rw_theme::text::paint_baseline` snaps a run to whole device pixels
            // vertically and to quarter device pixels horizontally
            // (rw-theme/src/text/web.rs `pixel_phase_x`/`pixel_phase_y`); snapping the
            // Canvas2D origin the same way keeps the ink rows identical to the grayscale
            // path that already matches the reference line box.
            let snap_x = |value: f32| (value * ppp * 4.0).round() / (4.0 * ppp);
            let snap_y = |value: f32| (value * ppp).round() / ppp;
            let mut line_top = 0.0;
            for line in &layout.lines {
                call(
                    &context,
                    "fillText",
                    [
                        line.text.as_str().into(),
                        snap_x(position.x).into(),
                        snap_y(position.y + line_top + line.baseline).into(),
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
            ctx.load_texture("menu bar label", image, TextureOptions::NEAREST)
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

/// Paint a single-line run anchored like `rw_theme::text::paint_aligned`.
#[cfg(target_arch = "wasm32")]
pub(super) fn paint_opaque_aligned(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    value: &str,
    style: TextStyle,
    surface: Surface,
) -> Option<()> {
    if value.is_empty() || surface.background.a() != u8::MAX {
        return None;
    }
    let ctx = painter.ctx();
    let layout = rw_theme::text::layout(ctx, value, style, rw_theme::text::Overflow::Visible);
    // Mirrors `rw_theme::text::aligned_position`: centre the CSS line box, then round the
    // flexbox-centred top to the CSS pixel (Blink `align-items: center`).
    let mut position = align.anchor_size(anchor, layout.size).min;
    if align.y() == egui::Align::Center {
        position.y = position.y.round();
    }
    paint_opaque_at(painter, position, &layout, style, surface)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn paint_opaque_at(
    _painter: &egui::Painter,
    _position: egui::Pos2,
    _layout: &rw_theme::text::TextLayout,
    _style: rw_theme::text::TextStyle,
    _surface: Surface,
) -> Option<()> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn paint_opaque_aligned(
    _painter: &egui::Painter,
    _anchor: egui::Pos2,
    _align: egui::Align2,
    _value: &str,
    _style: rw_theme::text::TextStyle,
    _surface: Surface,
) -> Option<()> {
    None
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
