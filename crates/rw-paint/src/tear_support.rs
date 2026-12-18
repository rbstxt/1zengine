//! `#[doc(hidden)]` access to the non-UI paint logic for the property tests in `tear/rust`
//! (https://github.com/anomalyco/tear).
//!
//! This is not a public API. It exists so an out-of-crate test can drive `geometry`, `bitmap`,
//! `vector` and `onion` without the editor UI, and it deliberately speaks only in numbers,
//! strings and byte buffers so the test crate needs no `kurbo` / `image` / `egui` dependency.

use egui::Color32;
use image::RgbaImage;
use kurbo::{Affine, BezPath, ParamCurve, Point, Rect, Shape, Vec2};
use resvg::usvg;

use crate::{
    ARTBOARD,
    bitmap::Bitmap,
    geometry, onion,
    vector::{self, Element, Item, Vector},
};

/// A rectangle as `(x0, y0, x1, y1)`, the order every function here uses.
pub type Bounds = (f64, f64, f64, f64);

fn bounds(rect: Rect) -> Bounds {
    (rect.x0, rect.y0, rect.x1, rect.y1)
}

fn rect(b: Bounds) -> Rect {
    Rect::new(b.0, b.1, b.2, b.3)
}

// ---------------------------------------------------------------------------------------------
// affine
// ---------------------------------------------------------------------------------------------

/// Inverse of `matrix`, or `None` when it is singular.
pub fn inverse(matrix: [f64; 6]) -> Option<[f64; 6]> {
    let affine = Affine::new(matrix);
    (affine.determinant().abs() > 1e-9).then(|| affine.inverse().as_coeffs())
}

/// Apply `matrix` to a point.
pub fn transform_point(matrix: [f64; 6], x: f64, y: f64) -> (f64, f64) {
    let p = Affine::new(matrix) * Point::new(x, y);
    (p.x, p.y)
}

// ---------------------------------------------------------------------------------------------
// geometry
// ---------------------------------------------------------------------------------------------

/// `d` of the axis-aligned rectangle between two points (`geometry::rectangle`).
pub fn rect_path(a: (f64, f64), b: (f64, f64)) -> String {
    geometry::rectangle(Point::new(a.0, a.1), Point::new(b.0, b.1)).to_svg()
}

/// Parsed path, or `None` when `d` is not valid SVG path data.
pub fn parse_path(d: &str) -> Option<BezPath> {
    BezPath::from_svg(d).ok()
}
/// Stroke-free bounding box of `d`.
pub fn path_bounds(d: &str) -> Option<Bounds> {
    parse_path(d).map(|path| bounds(path.bounding_box()))
}

/// Number of subpaths that contain at least one drawing element, i.e. what
/// `geometry::split_subpaths` returns (`kurbo::BezPath::is_empty` means "no segments").
pub fn drawing_subpath_count(d: &str) -> Option<usize> {
    let path = parse_path(d)?;
    let mut count = 0usize;
    let mut drawing = false;
    for element in path.elements() {
        match element {
            kurbo::PathEl::MoveTo(_) => {
                count += usize::from(drawing);
                drawing = false;
            }
            kurbo::PathEl::ClosePath => {}
            _ => drawing = true,
        }
    }
    Some(count + usize::from(drawing))
}

/// Every curve sample `(x, y)` of `d` at `t` in 0, ¼, ½, ¾, 1.
pub fn path_curve_points(d: &str) -> Option<Vec<(f64, f64)>> {
    let path = parse_path(d)?;
    let mut out = Vec::new();
    for segment in path.segments() {
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let p = segment.eval(t);
            out.push((p.x, p.y));
        }
    }
    Some(out)
}

/// `geometry::contains_with_rule` for the filled area of `d`.
pub fn path_contains(d: &str, point: (f64, f64), even_odd: bool) -> bool {
    let Some(path) = parse_path(d) else {
        return false;
    };
    geometry::contains_with_rule(&path, Point::new(point.0, point.1), even_odd)
}

/// The closed-path reference the fast path replaced: `closed(d).winding(point)`.
pub fn path_contains_closed(d: &str, point: (f64, f64), even_odd: bool) -> bool {
    let Some(path) = parse_path(d) else {
        return false;
    };
    let w = geometry::closed(&path).winding(Point::new(point.0, point.1));
    if even_odd { w.abs() % 2 == 1 } else { w != 0 }
}

/// `geometry::brush` for a polyline, as SVG path data.
pub fn brush(points: &[(f64, f64)], width: f64) -> String {
    let points: Vec<Point> = points.iter().map(|&(x, y)| Point::new(x, y)).collect();
    geometry::brush(&points, width).to_svg()
}

/// Apply `matrix` to every element of path `d`, the way `Element::bake_transform` moves a shape.
pub fn transform_path(d: &str, matrix: [f64; 6]) -> Option<String> {
    let path = parse_path(d)?;
    let affine = Affine::new(matrix);
    let mut out = BezPath::new();
    for element in path.elements() {
        out.push(affine * *element);
    }
    Some(out.to_svg())
}

/// `geometry::split_subpaths`: how many pieces, and the pieces joined back together.
pub fn split_subpaths(d: &str) -> Option<(usize, String)> {
    let path = parse_path(d)?;
    let pieces = geometry::split_subpaths(&path);
    let mut joined = BezPath::new();
    for piece in &pieces {
        for element in piece.elements() {
            joined.push(*element);
        }
    }
    Some((pieces.len(), joined.to_svg()))
}

/// `geometry::reverse_path`.
pub fn reverse_path(d: &str) -> Option<String> {
    Some(geometry::reverse_path(&parse_path(d)?).to_svg())
}

/// `geometry::move_points`: move `indices` by `(dx, dy)`.
pub fn move_points(d: &str, indices: &[usize], dx: f64, dy: f64) -> Option<String> {
    let path = parse_path(d)?;
    Some(geometry::move_points(&path, indices, Vec2::new(dx, dy)).to_svg())
}

/// `geometry::unique_anchors` as `(element_index, x, y)`.
pub fn unique_anchors(d: &str) -> Option<Vec<(usize, f64, f64)>> {
    let path = parse_path(d)?;
    Some(
        geometry::unique_anchors(&path)
            .into_iter()
            .map(|(index, point)| (index, point.x, point.y))
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------------
// onion
// ---------------------------------------------------------------------------------------------

/// `onion::onion_raster_scale`.
pub fn onion_scale(width: f64, height: f64, zoom: f64, dpr: f64) -> f64 {
    onion::onion_raster_scale(width, height, zoom, dpr)
}

/// `onion::onion_raster_size` for `bounds`.
pub fn onion_size(bounds: Bounds, scale: f64) -> (u32, u32) {
    onion::onion_raster_size(rect(bounds), scale)
}

// ---------------------------------------------------------------------------------------------
// bitmap
// ---------------------------------------------------------------------------------------------

/// Wrapper around `bitmap::Bitmap`.
pub struct TestBitmap(pub(crate) Bitmap);

impl TestBitmap {
    pub fn new(width: u32, height: u32) -> Self {
        Self(Bitmap::new(Rect::new(
            0.0,
            0.0,
            f64::from(width),
            f64::from(height),
        )))
    }

    /// Build from `width * height * 4` raw RGBA8 bytes; `None` on a length mismatch.
    pub fn from_raw(width: u32, height: u32, bytes: &[u8]) -> Option<Self> {
        Some(Self(Bitmap::from_image(RgbaImage::from_raw(
            width,
            height,
            bytes.to_vec(),
        )?)))
    }

    pub fn width(&self) -> u32 {
        self.0.pixels().width()
    }

    pub fn height(&self) -> u32 {
        self.0.pixels().height()
    }

    /// Raw RGBA8 bytes, row-major.
    pub fn raw(&self) -> &[u8] {
        self.0.pixels().as_raw()
    }

    pub fn bounds(&self) -> Option<Bounds> {
        self.0.bounds().map(bounds)
    }

    /// Exact RGBA at a board pixel, or `None` outside the board.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let image = self.0.pixels();
        (x < image.width() && y < image.height()).then(|| image.get_pixel(x, y).0)
    }

    /// `Bitmap::fill` with a solid colour; returns the repainted bounds.
    pub fn fill(&mut self, x: f64, y: f64, color: [u8; 4], global: bool) -> Option<Bounds> {
        self.0
            .fill(
                Point::new(x, y),
                vector::Paint::solid(color32(color)),
                global,
            )
            .map(bounds)
    }

    /// `Bitmap::copy`: cropped pixel size and bytes.
    pub fn copy(&self, area: Bounds) -> (u32, u32, Vec<u8>) {
        let image = self.0.copy(rect(area));
        (image.width(), image.height(), image.into_raw())
    }

    pub fn clear(&mut self, area: Bounds) {
        self.0.clear(rect(area));
    }

    pub fn restore_rect(&mut self, base: &Self, area: Bounds) {
        self.0.restore_rect(&base.0, rect(area));
    }

    pub fn flip(&mut self, horizontal: bool) {
        self.0.flip_canvas(horizontal);
    }

    /// `Bitmap::place` with a pure integer translation.
    pub fn place_translated(&mut self, source: &Self, dx: i64, dy: i64) {
        self.0
            .place(source.0.pixels(), Affine::translate((dx as f64, dy as f64)));
    }

    /// `Bitmap::export`: `(data_url, pivot_x, pivot_y, bounds)`.
    pub fn export(&self) -> Result<(String, f64, f64, Bounds), String> {
        let (url, center, area) = self.0.export()?;
        Ok((url, center.x, center.y, bounds(area)))
    }

    /// `Bitmap::import` from in-memory PNG bytes onto a `width`x`height` board.
    pub fn import_image(
        bytes: &[u8],
        center: (f64, f64),
        resolution: f64,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let board = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        Bitmap::import(bytes, Point::new(center.0, center.1), resolution, board).map(Self)
    }
}

fn color32(color: [u8; 4]) -> Option<Color32> {
    Some(Color32::from_rgba_unmultiplied(
        color[0], color[1], color[2], color[3],
    ))
}

/// Decode the base64 payload of a `data:` URL (no external crates in the test crate).
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits = 0u32;
    let mut count = 0u32;
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for byte in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        if byte == b'=' {
            break;
        }
        let value = ALPHABET.iter().position(|&alpha| alpha == byte)? as u32;
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// vector
// ---------------------------------------------------------------------------------------------

/// Wrapper around `vector::Vector`.
pub struct TestVector(pub(crate) Vector);

impl Default for TestVector {
    fn default() -> Self {
        Self::new()
    }
}

impl TestVector {
    pub fn new() -> Self {
        Self(Vector::new(ARTBOARD))
    }

    pub fn import(svg: &str, center: (f64, f64)) -> Result<Self, String> {
        Vector::import(svg, Point::new(center.0, center.1), ARTBOARD).map(Self)
    }

    pub fn len(&self) -> usize {
        self.0.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.items.is_empty()
    }

    pub fn is_group(&self, index: usize) -> bool {
        self.0.is_group(index)
    }

    /// Add a filled `<rect>` as a top-level item; returns its index.
    pub fn push_rect(&mut self, b: Bounds, fill: &str) -> usize {
        let mut node = Element::new("rect");
        node.set("x", vector::format_num(b.0));
        node.set("y", vector::format_num(b.1));
        node.set("width", vector::format_num(b.2 - b.0));
        node.set("height", vector::format_num(b.3 - b.1));
        node.set("fill", fill);
        self.0.items.push(Item::new(node));
        self.0.items.len() - 1
    }

    /// `Vector::export`: `(svg, pivot)`.
    pub fn export(&self) -> Result<(String, (f64, f64)), String> {
        let tree = self.0.tree()?;
        let (svg, center) = self.0.export(Some(&tree));
        Ok((svg, (center.x, center.y)))
    }

    /// Stroke-inclusive artwork bounds of the whole document.
    pub fn bounds(&self) -> Result<Option<Bounds>, String> {
        let tree = self.0.tree()?;
        Ok(vector::artwork_bounds(&tree).map(bounds))
    }

    /// Stroke-inclusive bounds of one top-level item.
    pub fn item_bounds(&self, index: usize) -> Result<Option<Bounds>, String> {
        let tree = self.0.tree()?;
        Ok(self.0.item_bounds(&tree, index).map(bounds))
    }

    /// Apply `matrix` to one item, like a resize/rotate gesture.
    pub fn apply_transform(&mut self, index: usize, matrix: [f64; 6]) {
        if let Some(item) = self.0.items.get_mut(index) {
            item.apply_transform(Affine::new(matrix));
        }
    }

    pub fn group(&mut self, indices: &[usize]) -> Vec<usize> {
        self.0.group(indices)
    }

    pub fn ungroup(&mut self, indices: &[usize]) -> Vec<usize> {
        self.0.ungroup(indices)
    }
}

/// Number of top-level nodes in an SVG document, or `None` when it does not parse.
pub fn parse_svg(svg: &str) -> Option<usize> {
    let options = usvg::Options::default();
    usvg::Tree::from_str(svg, &options)
        .ok()
        .map(|tree| tree.root().children().len())
}
