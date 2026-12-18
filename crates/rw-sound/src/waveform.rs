//! `components/waveform/waveform.jsx` のパス生成と描画。
//!
//! JS 側は 600x160 の SVG viewBox に Q（二次ベジェ）で波形の輪郭を描く。
//! ここでは同じ点列・同じ制御点から折れ線にサンプリングして egui で塗りつぶす。
//! 色は waveform.css の `hsl(300, 54%, 72%)`（塗り）と `$sound-tertiary`（線）。

use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use egui::{Color32, Pos2, Rect, Vec2, load::Bytes};

/// waveform.css の塗り色 `hsl(300, 54%, 72%)`。
pub const WAVEFORM_FILL: Color32 = Color32::from_rgb(0xDE, 0x91, 0xDE); // scratch-gui components/waveform/waveform.css:11
/// `$sound-tertiary` = `hsla(300, 48%, 50%, 1)`。
pub const WAVEFORM_STROKE: Color32 = Color32::from_rgb(0xBD, 0x42, 0xBD); // scratch-gui components/waveform/waveform.css:12, lib/themes/gui/light.js:37

/// SVG の viewBox サイズ（sound-editor.jsx の `<Waveform width={600} height={160} />`）。
pub const VIEWBOX_WIDTH: f32 = 600.0; // scratch-gui components/sound-editor/sound-editor.jsx:257
pub const VIEWBOX_HEIGHT: f32 = 160.0; // scratch-gui components/sound-editor/sound-editor.jsx:256

static NEXT_WAVEFORM_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
struct CachedSvg {
    phys_size: (u32, u32),
    rect_bits: (u32, u32),
    ppp_bits: u32,
    uri: Arc<str>,
    bytes: Bytes,
}

/// サンプリング済みの波形の輪郭（viewBox 座標、y は下向き）と SVG バイト列。
#[derive(Clone, Debug)]
pub struct Waveform {
    pub points: Vec<Pos2>,
    path_d: String,
    viewbox_w: f32,
    viewbox_h: f32,
    cached: RefCell<Option<CachedSvg>>,
}

impl Default for Waveform {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            path_d: String::new(),
            viewbox_w: VIEWBOX_WIDTH,
            viewbox_h: VIEWBOX_HEIGHT,
            cached: RefCell::new(None),
        }
    }
}

impl Waveform {
    /// `data`（1024 サンプルごとの RMS）から JS と同じ点列・SVG パスを作る。
    pub fn from_levels(levels: &[f32], width: f32, height: f32) -> Self {
        let filtered = filter_levels(levels, width);
        let mut outline = outline_points(&filtered, width, height);
        if outline.is_empty() {
            return Self {
                viewbox_w: width.max(1.0),
                viewbox_h: height.max(1.0),
                ..Self::default()
            };
        }
        let path_d = build_path_d(&outline);
        outline.push(Pos2::new(0.0, 0.0)); // パスの `M0 0` と閉路
        let points = sample_quadratics(&outline, height);
        Self {
            points,
            path_d,
            viewbox_w: width.max(1.0),
            viewbox_h: height.max(1.0),
            cached: RefCell::new(None),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn forget_in(&self, ctx: &egui::Context) {
        if let Some(cached) = self.cached.borrow_mut().take() {
            ctx.forget_image(&cached.uri);
        }
    }

    /// 波形を `rect` に描く。`rect` は SVG のビューポート（waveform-container の内側）。
    ///
    /// 物理解像度（`rect.size() * pixels_per_point`）を切り上げた SVG を `resvg` に
    /// 1:1 でラスタライズさせ、描画は `rect` にクリップすることで HiDPI 環境でも
    /// にじみ・枠線はみ出しの両方を防ぐ。
    pub fn paint(&self, ui: &mut egui::Ui, rect: Rect) -> Option<String> {
        self.paint_cached(ui, rect).map(|uri| uri.to_string())
    }

    pub(crate) fn paint_cached(&self, ui: &mut egui::Ui, rect: Rect) -> Option<Arc<str>> {
        if self.points.len() < 3
            || self.path_d.is_empty()
            || rect.width() <= 0.0
            || rect.height() <= 0.0
        {
            return None;
        }
        let ppp = ui.pixels_per_point().max(1.0);
        let phys_w = (rect.width() * ppp).ceil().max(1.0) as u32;
        let phys_h = (rect.height() * ppp).ceil().max(1.0) as u32;
        let rect_bits = (rect.width().to_bits(), rect.height().to_bits());
        let ppp_bits = ppp.to_bits();
        let (uri, bytes) = {
            let mut cached = self.cached.borrow_mut();
            let needs_rebuild = cached.as_ref().is_none_or(|c| {
                c.phys_size != (phys_w, phys_h)
                    || c.rect_bits != rect_bits
                    || c.ppp_bits != ppp_bits
            });
            if needs_rebuild {
                if let Some(old) = cached.take() {
                    ui.ctx().forget_image(&old.uri);
                }
                let svg = build_svg(
                    &self.path_d,
                    phys_w,
                    phys_h,
                    rect.width() * ppp / self.viewbox_w,
                    rect.height() * ppp / self.viewbox_h,
                    self.viewbox_h,
                );
                let id = NEXT_WAVEFORM_ID.fetch_add(1, Ordering::Relaxed);
                let uri: Arc<str> = format!("bytes://rw-sound/waveform-{id}.svg").into();
                let bytes = Bytes::from(svg.into_bytes());
                *cached = Some(CachedSvg {
                    phys_size: (phys_w, phys_h),
                    rect_bits,
                    ppp_bits,
                    uri: uri.clone(),
                    bytes: bytes.clone(),
                });
                (uri, bytes)
            } else {
                let c = cached.as_ref().unwrap();
                (c.uri.clone(), c.bytes.clone())
            }
        };
        let target = Rect::from_min_size(
            rect.min,
            Vec2::new(phys_w as f32 / ppp, phys_h as f32 / ppp),
        );
        // Reuse the URI without allocating an owned key for egui on every paint.
        // A waveform may be painted in a new context or after the loader was cleared.
        if ui.ctx().try_load_bytes(&uri).is_err() {
            ui.ctx().include_bytes(uri.to_string(), bytes);
        }
        let source = egui::ImageSource::Uri(Cow::Borrowed(&uri));
        let mut clipped = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        clipped.set_clip_rect(ui.clip_rect().intersect(rect));
        egui::Image::new(source)
            .fit_to_exact_size(target.size())
            .paint_at(&clipped, target);
        Some(uri)
    }
}

/// `components/waveform/waveform.jsx` と同一の `d` 属性を組み立てる。
fn build_path_d(outline: &[Pos2]) -> String {
    let mut d = String::with_capacity(outline.len() * 28 + 16);
    d.push_str("M0 0");
    let n = outline.len();
    for i in 0..n {
        let p = outline[i];
        let next = outline[if i + 1 < n { i + 1 } else { 0 }];
        let _ = write!(
            d,
            "Q{} {} {} {} ",
            p.x,
            p.y,
            (p.x + next.x) / 2.0,
            (p.y + next.y) / 2.0,
        );
    }
    d.push('Z');
    d
}

/// `components/waveform/waveform.jsx` と同一の SVG を物理ピクセルキャンバス上で組み立てる。
fn build_svg(
    path_d: &str,
    phys_w: u32,
    phys_h: u32,
    scale_x: f32,
    scale_y: f32,
    viewbox_h: f32,
) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{phys_w}" height="{phys_h}" viewBox="0 0 {phys_w} {phys_h}"><g transform="scale({scale_x}, {neg_scale_y}) translate(0, {ty})"><path fill="#de91de" stroke="#bd42bd" stroke-width="1" stroke-linejoin="round" d="{path_d}"/></g></svg>"##,
        neg_scale_y = -scale_y,
        ty = -viewbox_h / 2.0,
    )
}

/// `takeEveryN = Math.ceil(data.length / width)` で間引く。
fn filter_levels(levels: &[f32], width: f32) -> Vec<f32> {
    if levels.is_empty() || width <= 0.0 {
        return Vec::new();
    }
    let take_every_n = (levels.len() as f64 / width as f64).ceil() as usize;
    let mut filtered: Vec<f32> = if take_every_n <= 1 {
        levels.to_vec()
    } else {
        levels.iter().step_by(take_every_n).copied().collect()
    };
    if filtered.len() == 1 {
        filtered.push(filtered[0]);
    }
    filtered
}

/// JS の points 配列（上辺 → 折り返し → 下辺）。y は +下 / -上、中心は 0。
fn outline_points(filtered: &[f32], width: f32, height: f32) -> Vec<Pos2> {
    if filtered.is_empty() {
        return Vec::new();
    }
    let max_index = filtered.len() - 1;
    let mut points = Vec::with_capacity(filtered.len() * 2);
    for (i, &v) in filtered.iter().enumerate() {
        let x = if max_index == 0 {
            0.0
        } else {
            width * (i as f32 / max_index as f32)
        };
        points.push(Pos2::new(x, height * v / 2.0));
    }
    for (i, &v) in filtered.iter().rev().enumerate() {
        let x = if max_index == 0 {
            width
        } else {
            width * (1.0 - (i as f32 / max_index as f32))
        };
        let y = -height * v / 2.0;
        points.push(Pos2::new(x, if y == 0.0 { 0.0 } else { y }));
    }
    points
}

/// JS の `Q x y midX midY` 列を折れ線に展開する。
/// `outline` の最後の点 (0,0) が `Z` 前の暗黙の始点。
fn sample_quadratics(outline: &[Pos2], height: f32) -> Vec<Pos2> {
    if outline.len() < 2 {
        return Vec::new();
    }
    const STEPS: usize = 8;
    let n = outline.len() - 1; // 最後の 1 点は始点 (0,0)
    let mut out = Vec::with_capacity(n * STEPS + 2);
    out.push(Pos2::new(outline[n].x, transform_y(outline[n].y, height)));
    for i in 0..n {
        let control = outline[i];
        let next = outline[(i + 1) % n];
        let end = Pos2::new((control.x + next.x) / 2.0, (control.y + next.y) / 2.0);
        let start = out[out.len() - 1];
        let control = Pos2::new(control.x, transform_y(control.y, height));
        let end = Pos2::new(end.x, transform_y(end.y, height));
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let mt = 1.0 - t;
            let x = mt * mt * start.x + 2.0 * mt * t * control.x + t * t * end.x;
            let y = mt * mt * start.y + 2.0 * mt * t * control.y + t * t * end.y;
            out.push(Pos2::new(x, y));
        }
    }
    out
}

/// `g transform="scale(1,-1) translate(0,-height/2)"` 相当。
fn transform_y(y: f32, height: f32) -> f32 {
    height / 2.0 - y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_waveform_frames_reuse_the_same_svg() {
        let ctx = egui::Context::default();
        let waveform = Waveform::from_levels(&[0.2, 0.5, 0.2], VIEWBOX_WIDTH, VIEWBOX_HEIGHT);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 80.0));
        let mut initial = None;
        for frame in 0..100 {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let current = waveform
                    .paint_cached(ui, rect.translate(Vec2::splat(frame as f32)))
                    .unwrap();
                if let Some(initial) = &initial {
                    assert!(Arc::ptr_eq(initial, &current));
                } else {
                    initial = Some(current);
                }
            })
            .drop_without_applying_deltas();
        }
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let resized = waveform.paint_cached(ui, rect.expand(1.0)).unwrap();
            assert!(!Arc::ptr_eq(initial.as_ref().unwrap(), &resized));
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn filters_levels_like_waveform_jsx() {
        let levels: Vec<f32> = (0..1500).map(|i| (i % 10) as f32 / 10.0).collect();
        // ceil(1500 / 600) = 3
        let filtered = filter_levels(&levels, 600.0);
        assert_eq!(filtered.len(), 500);
        assert_eq!(filtered[0], levels[0]);
        assert_eq!(filtered[1], levels[3]);
    }

    #[test]
    fn duplicates_single_level() {
        let filtered = filter_levels(&[0.5], 600.0);
        assert_eq!(filtered, vec![0.5, 0.5]);
    }

    #[test]
    fn outline_matches_js_points() {
        let points = outline_points(&[0.0, 1.0], 600.0, 160.0);
        assert_eq!(
            points,
            vec![
                Pos2::new(0.0, 0.0),
                Pos2::new(600.0, 80.0),
                Pos2::new(600.0, -80.0),
                Pos2::new(0.0, 0.0),
            ]
        );
    }

    #[test]
    fn waveform_is_vertically_centered_and_flipped() {
        let waveform = Waveform::from_levels(&[1.0, 1.0], 600.0, 160.0);
        let min_y = waveform
            .points
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        let max_y = waveform
            .points
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max);
        // 振幅 1.0 -> 高さ 160 の全体。中心は 80。
        assert!((min_y - 0.0).abs() < 0.01, "min {min_y}");
        assert!((max_y - 160.0).abs() < 0.01, "max {max_y}");
        assert!(
            waveform
                .points
                .iter()
                .all(|p| p.x >= -0.01 && p.x <= 600.01)
        );
    }

    #[test]
    fn empty_levels_produce_empty_waveform() {
        assert!(Waveform::from_levels(&[], 600.0, 160.0).is_empty());
    }

    #[test]
    fn svg_matches_waveform_jsx_markup() {
        let waveform = Waveform::from_levels(&[0.0, 1.0], 600.0, 160.0);
        assert_eq!(
            waveform.path_d,
            "M0 0Q0 0 300 40 Q600 80 600 0 Q600 -80 300 -40 Q0 0 0 0 Z"
        );
        let svg = build_svg(&waveform.path_d, 600, 160, 1.0, 1.0, waveform.viewbox_h);
        assert!(svg.contains(r#"viewBox="0 0 600 160""#));
        assert!(svg.contains(r#"transform="scale(1, -1) translate(0, -80)""#));
        assert!(svg.contains(
            r##"fill="#de91de" stroke="#bd42bd" stroke-width="1" stroke-linejoin="round""##
        ));
    }

    #[test]
    fn custom_viewbox_and_hidpi_scaling_match_spec() {
        let waveform = Waveform::from_levels(&[0.0, 1.0], 440.0, 150.0);
        assert_eq!(waveform.viewbox_w, 440.0);
        assert_eq!(waveform.viewbox_h, 150.0);
        let svg = build_svg(&waveform.path_d, 880, 300, 2.0, 2.0, waveform.viewbox_h);
        assert!(svg.contains(r#"width="880" height="300" viewBox="0 0 880 300""#));
        assert!(svg.contains(r#"transform="scale(2, -2) translate(0, -75)""#));
    }
}
