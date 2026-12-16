use egui::{Color32, ColorImage, Painter, TextureHandle, TextureOptions, Ui};
use rw_addons::paint::{OnionLayer, tint_onion_rgba};
use rw_bridge::Runtime;
use rw_core::{Command, Costume, Event, Target};

use crate::{bitmap, vector, workspace};

/// `addons/onion-skinning/userscript.js:390-395`: "Some browsers experience extremely poor
/// performance when this value exceeds 3840." The cap applies to both axes individually.
const MAX_SIZE: f64 = 3000.0;

/// The rasterization scale used for a vector onion skin
/// (`addons/onion-skinning/userscript.js:389-396`):
///
/// ```js
/// const maxScale = Math.min(MAX_SIZE / width, MAX_SIZE / height);
/// const newScale = Math.max(1, Math.min(maxScale, 2 ** Math.ceil(Math.log2(displayedSize))));
/// ```
///
/// `displayedSize` is `paper.view.getZoom() * window.devicePixelRatio`. The `Math.min(maxScale, …)`
/// argument order matters when `maxScale < 1`: `Math.min` then wins, so the floor of 1 can be
/// exceeded downward for artwork larger than the cap, which is exactly what the browser does.
pub fn onion_raster_scale(width: f64, height: f64, zoom: f64, dpr: f64) -> f64 {
    if width <= 0.0 || height <= 0.0 {
        return 1.0;
    }
    let max_scale = (MAX_SIZE / width).min(MAX_SIZE / height);
    let displayed = (zoom * dpr).max(f64::MIN_POSITIVE);
    let pow = 2f64.powf(displayed.log2().ceil());
    (1.0f64.max(max_scale.min(pow))).max(f64::MIN_POSITIVE)
}

/// The scale one onion layer is actually rasterized at. `onion_raster_scale` measures the cap
/// against the artwork rather than the artboard (`userscript.js:248-254` uses
/// `root.strokeBounds`), and its `Math.max(1, …)` floor can leave a layer larger than
/// `MAX_SIZE` in either axis. Clamp again so the rasterized pixel size is always bounded, at
/// every zoom level, in both axes.
fn onion_layer_raster_scale(bounds: kurbo::Rect, zoom: f64, dpr: f64) -> f64 {
    let (width, height) = (bounds.width(), bounds.height());
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return 1.0;
    }
    let cap = (MAX_SIZE / width).min(MAX_SIZE / height);
    let scale = onion_raster_scale(width, height, zoom, dpr).min(cap);
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Integer raster size for `bounds` at `scale`, never exceeding `MAX_SIZE` on either axis.
pub(crate) fn onion_raster_size(bounds: kurbo::Rect, scale: f64) -> (u32, u32) {
    let size = |extent: f64| -> u32 {
        let pixels = (extent * scale).ceil();
        if !pixels.is_finite() {
            return 1;
        }
        pixels.clamp(1.0, MAX_SIZE) as u32
    };
    (size(bounds.width()), size(bounds.height()))
}

#[derive(Default)]
pub(crate) struct OnionSkins {
    layers: Vec<Layer>,
}

struct Layer {
    target: String,
    asset: Costume,
    options: OnionLayer,
    source: Option<String>,
    /// The baked texture and its board-space bounds, plus the scale it was rasterized for so a
    /// zoom change can invalidate the vector cache entry
    /// (`addons/onion-skinning/userscript.js:396-433`: `renderedAtScale` only ever grows).
    texture: Option<(TextureHandle, kurbo::Rect, f64)>,
}

impl Layer {
    /// Identity of the costume an onion layer is built from; a change re-requests the asset.
    fn same_asset(&self, target: &str, asset: &Costume) -> bool {
        self.target == target
            && self.asset.asset_id == asset.asset_id
            && self.asset.rotation_center_x == asset.rotation_center_x
            && self.asset.rotation_center_y == asset.rotation_center_y
            && self.asset.bitmap_resolution == asset.bitmap_resolution
    }
}

impl OnionSkins {
    /// Refreshes the layer options in place when the built layers already correspond 1:1 to
    /// `options`, returning true. Keeps the cached textures, clones nothing and never re-requests
    /// an asset, so the common "same costumes, maybe a new opacity/tint" frame is allocation-free.
    fn refresh_in_place(&mut self, target: &Target, options: &[OnionLayer]) -> bool {
        let mut index = 0;
        for spec in options {
            let Some(asset) = target.costumes.get(spec.costume) else {
                // `update` skips these, so they must not account for a built layer either.
                continue;
            };
            let Some(layer) = self.layers.get(index) else {
                return false;
            };
            if layer.options.costume != spec.costume || !layer.same_asset(&target.id, asset) {
                // The layer set changed: fall back to the rebuild path (which also re-sends the
                // `GetCostumeAsset` request for a genuinely new costume).
                return false;
            }
            index += 1;
        }
        if index != self.layers.len() {
            return false;
        }
        // The built layers correspond 1:1 to `options`: refresh their options in place. Only
        // `tint` is baked into the raster, so a tint change drops the texture; opacity and
        // z-order are applied at draw time and keep the cached texture.
        let mut index = 0;
        for spec in options {
            if target.costumes.get(spec.costume).is_none() {
                continue;
            }
            let layer = &mut self.layers[index];
            if layer.options.tint != spec.tint {
                layer.texture = None;
            }
            layer.options = *spec;
            index += 1;
        }
        true
    }

    pub fn update(
        &mut self,
        target: Option<&Target>,
        options: Vec<OnionLayer>,
        rt: &mut dyn Runtime,
    ) {
        let Some(target) = target else {
            self.layers.clear();
            return;
        };
        if self.refresh_in_place(target, &options) {
            return;
        }
        let mut previous = std::mem::take(&mut self.layers);
        self.layers.reserve(options.len());
        for options in options {
            let Some(asset) = target.costumes.get(options.costume) else {
                continue;
            };
            let old = previous.iter().position(|layer| {
                layer.options.costume == options.costume && layer.same_asset(&target.id, asset)
            });
            let mut layer = if let Some(index) = old {
                previous.swap_remove(index)
            } else {
                rt.send(Command::GetCostumeAsset {
                    target: target.id.clone(),
                    index: options.costume,
                });
                Layer {
                    target: target.id.clone(),
                    asset: asset.clone(),
                    options,
                    source: None,
                    texture: None,
                }
            };
            if layer.options.tint != options.tint {
                layer.texture = None;
            }
            layer.options = options;
            self.layers.push(layer);
        }
    }

    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::ProjectLoaded => self.layers.clear(),
            Event::CostumeAsset {
                target,
                index,
                asset_id,
                data_url,
            } => {
                for layer in &mut self.layers {
                    if layer.target == *target
                        && layer.options.costume == *index
                        && layer.asset.asset_id == *asset_id
                        // An identical re-delivery keeps the baked texture; only new bytes drop it.
                        && layer.source.as_deref() != Some(data_url.as_str())
                    {
                        layer.source = Some(data_url.clone());
                        layer.texture = None;
                    }
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ui: &Ui,
        painter: &Painter,
        behind: bool,
        board: kurbo::Rect,
        project_fonts: &crate::fonts::ProjectFonts,
        zoom: f64,
        dpr: f64,
        to_screen: impl Fn(kurbo::Rect) -> egui::Rect,
    ) {
        for layer in self
            .layers
            .iter_mut()
            .filter(|layer| layer.options.behind == behind)
        {
            // `addons/onion-skinning/userscript.js:396-433` re-rasterizes the vector only when the
            // new scale is larger than the one it was drawn at, so a stale small texture must be
            // dropped when the zoom crosses into the next power of two. Both sides use the same
            // artwork-bounds scale, so panning or a sub-power-of-two zoom wiggle changes nothing.
            let stale = match &layer.texture {
                Some((_, bounds, rendered_at)) if layer.is_vector() => {
                    needs_reraster(*rendered_at, *bounds, zoom, dpr)
                }
                _ => false,
            };
            if stale {
                layer.texture = None;
            }
            if layer.texture.is_none()
                && let Some((image, bounds, scale)) =
                    layer.render(board, project_fonts, zoom, dpr)
            {
                let texture = ui
                    .ctx()
                    .load_texture("Onion skin", image, TextureOptions::LINEAR);
                layer.texture = Some((texture, bounds, scale));
            }
            if let Some((texture, bounds, _)) = &layer.texture {
                painter.image(
                    texture.id(),
                    to_screen(*bounds),
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    Color32::from_white_alpha(
                        (layer.options.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                    ),
                );
            }
        }
    }
}

fn needs_reraster(rendered_at: f64, bounds: kurbo::Rect, zoom: f64, dpr: f64) -> bool {
    // `userscript.js:248-278, 396-437`: raster is redrawn only when the new scale exceeds the one
    // it was drawn at (`if (newScale > renderedAtScale)`), so zooming out keeps the sharper
    // texture. `maxScale` is measured against the artwork's own `strokeBounds`, which is exactly
    // the cropped raster bounds stored next to the texture.
    onion_layer_raster_scale(bounds, zoom, dpr) > rendered_at + 1e-9
}

impl Layer {
    fn is_vector(&self) -> bool {
        self.asset.data_format.eq_ignore_ascii_case("svg")
    }

    fn render(
        &self,
        board: kurbo::Rect,
        project_fonts: &crate::fonts::ProjectFonts,
        zoom: f64,
        dpr: f64,
    ) -> Option<(ColorImage, kurbo::Rect, f64)> {
        let bytes = bitmap::decode_data_url(self.source.as_deref()?).ok()?;
        let center = kurbo::Point::new(self.asset.rotation_center_x, self.asset.rotation_center_y);
        // `userscript.js:286-303`: an onion vector keeps the costume's own rotation centre; the
        // imported `Vector` translate is `board.center - center * 2`, matching
        // `paper.canvas.jsx:277-287`.
        let (mut rgba, size, bounds, scale) = if self.is_vector() {
            let (_, tree) = vector::Vector::import_with_fonts(
                std::str::from_utf8(&bytes).ok()?,
                center,
                board,
                project_fonts,
            )
            .ok()?;
            // `userscript.js:249-254` rasterizes `root.strokeBounds`, not the whole artboard, so
            // the cost follows the drawing instead of the workspace. Clamp to the workspace the
            // live artwork is clipped to and inflate by a pixel for the antialiasing fringe.
            let ws = workspace(board);
            let art = vector::artwork_bounds(&tree)?.intersect(ws);
            if art.width() <= 0.0 || art.height() <= 0.0 {
                return None;
            }
            // One board pixel of fringe at the base resolution so antialiased edges are not
            // clipped by the tight crop.
            let fringe = 1.0 / onion_layer_raster_scale(art, zoom, dpr);
            let bounds = art.inflate(fringe, fringe).intersect(ws);
            if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
                return None;
            }
            // Derive the stored scale from the stored bounds so `needs_reraster`, which receives
            // exactly these bounds, recomputes the same value and does not redraw every frame.
            let scale = onion_layer_raster_scale(bounds, zoom, dpr);
            let (px_w, px_h) = onion_raster_size(bounds, scale);
            // `userscript.js:274-291`: the canvas is `bounds × newScale` and the item's world
            // matrix is `scale(newScale).translate(-topLeft)`, i.e. one pixel per
            // `1 / newScale` board units. `zoom` is already folded into `scale` once; multiplying
            // by it again over-sampled the texture by the zoom factor and blew memory up.
            let raster = vector::render(
                &tree,
                px_w,
                px_h,
                scale as f32,
                (-bounds.x0 * scale) as f32,
                (-bounds.y0 * scale) as f32,
            )?;
            let size = [raster.width() as usize, raster.height() as usize];
            if self.options.tint.is_none() {
                return Some((
                    ColorImage::from_rgba_premultiplied(size, raster.data()),
                    bounds,
                    scale,
                ));
            }
            let rgba = raster
                .pixels()
                .iter()
                .flat_map(|pixel| {
                    let pixel = pixel.demultiply();
                    [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
                })
                .collect();
            (rgba, size, bounds, scale)
        } else {
            let bitmap = bitmap::Bitmap::import(&bytes, center, self.asset.bitmap_resolution, board)
                .ok()?;
            let pixels = bitmap.pixels();
            (
                pixels.as_raw().clone(),
                [pixels.width() as usize, pixels.height() as usize],
                board,
                1.0,
            )
        };
        if let Some(tint) = self.options.tint {
            tint_onion_rgba(&mut rgba, tint);
        }
        Some((
            ColorImage::from_rgba_unmultiplied(size, &rgba),
            bounds,
            scale,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SIZE, onion_layer_raster_scale, onion_raster_scale, onion_raster_size};
    use kurbo::Rect;

    /// `addons/onion-skinning/userscript.js:389-396`. The `2 ** ceil(log2(displayedSize))` step
    /// means a 1.0 zoom rasterizes at 1, a 1.5 zoom at 2, a 2.5 zoom at 4, and so on, clamped to
    /// `min(3000/w, 3000/h)` when the artwork is bigger than the cap.
    #[test]
    fn scale_follows_the_reference_floor_and_cap() {
        // 480×360 artboard in a 960×720 workspace: the cap is 3000/960 = 3.125.
        assert_eq!(onion_raster_scale(960.0, 720.0, 1.0, 1.0), 1.0);
        assert_eq!(onion_raster_scale(960.0, 720.0, 1.5, 1.0), 2.0);
        assert_eq!(onion_raster_scale(960.0, 720.0, 2.5, 1.0), 3.125);
        assert_eq!(onion_raster_scale(960.0, 720.0, 4.5, 1.0), 3.125);
        // devicePixelRatio multiplies into displayedSize.
        assert_eq!(onion_raster_scale(960.0, 720.0, 1.0, 2.0), 2.0);
        // MaxSize/width is checked in source order, so a 4000-wide workspace gives
        // min(0.75, 1.0) = 0.75; the floor of 1 is then applied around it, matching the source's
        // `Math.max(1, Math.min(maxScale, …))` only when maxScale ≥ 1, so the value clamps to 1.
        assert_eq!(onion_raster_scale(4000.0, 3000.0, 1.0, 1.0), 1.0);
        // Degenerate sizes never divide by zero.
        assert_eq!(onion_raster_scale(0.0, 0.0, 2.0, 1.0), 1.0);
    }

    /// The layer scale folds zoom in exactly once and stays inside the `MAX_SIZE` cap, so the
    /// raster can never grow to gigabytes however far the user zooms in.
    #[test]
    fn layer_scale_is_bounded_at_every_zoom() {
        let art = Rect::new(100.0, 100.0, 260.0, 220.0);
        assert_eq!(onion_layer_raster_scale(art, 1.0, 1.0), 1.0);
        assert_eq!(onion_layer_raster_scale(art, 1.5, 1.0), 2.0);
        // A tiny artwork cannot exceed the cap even at an enormous zoom.
        let tiny = Rect::new(0.0, 0.0, 10.0, 10.0);
        let scale = onion_layer_raster_scale(tiny, 512.0, 2.0);
        assert!(scale <= MAX_SIZE / 10.0, "scale {scale} exceeds the cap");
        let (w, h) = onion_raster_size(tiny, scale);
        assert!(f64::from(w) <= MAX_SIZE && f64::from(h) <= MAX_SIZE);
        // The floor of 1 in `onion_raster_scale` cannot push a large artwork past the cap.
        let huge = Rect::new(0.0, 0.0, 4000.0, 3000.0);
        let scale = onion_layer_raster_scale(huge, 1.0, 1.0);
        assert!(scale <= MAX_SIZE / 4000.0);
        let (w, h) = onion_raster_size(huge, scale);
        assert!(f64::from(w) <= MAX_SIZE && f64::from(h) <= MAX_SIZE);
        // Degenerate bounds fall back to a unit scale instead of dividing by zero.
        assert_eq!(onion_layer_raster_scale(Rect::ZERO, 4.0, 1.0), 1.0);
    }
}
