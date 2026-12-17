//! 図形用のコスチュームをコードで作る。
//!
//! 線、Arc、Shape、影のSVGは元のエンジンと同じ形と名前にする。

use std::collections::{BTreeMap, BTreeSet};

use ez_core::draw::ShapeKind;

use crate::ir::format_num;

/// 作るコスチュームの範囲。
#[derive(Clone, Debug, Default)]
pub struct ShapeNeeds {
    pub line: bool,
    /// 実行時に段が決まらないときは全部作る。
    pub line_all: bool,
    pub line_levels: BTreeSet<i32>,
    pub arc: bool,
    pub arc_a_all: bool,
    pub arc_b_all: bool,
    pub arc_a_levels: BTreeSet<u32>,
    pub arc_b_levels: BTreeSet<u32>,
    pub shadow: bool,
    pub shape: bool,
    /// 形の名前 (`Rect` など)。空なら全部作る。
    pub shape_kinds: Vec<String>,
    /// 形ごとの段。`shape_all_levels` に入る形は全部作る。
    pub shape_levels: BTreeMap<String, BTreeSet<u32>>,
    pub shape_all_levels: BTreeSet<String>,
    /// 衝撃波の連番。同じキーの絵は共有する。
    pub shockwaves: Vec<ShockwaveNeed>,
    pub size_trick: bool,
}

/// 衝撃波の連番を決める値。色と位置は絵に入れない。
#[derive(Clone, Debug, PartialEq)]
pub struct ShockwaveNeed {
    pub kind: String,
    /// 最後の大きさを 100 とした格子の幅。
    pub grid: f64,
    pub frames: u32,
    /// `stroke_width / size`。0 なら縁で内側がずれない。
    pub stroke_ratio: f64,
}

impl ShockwaveNeed {
    pub fn new(kind: &str, grid: f64, frames: u32, stroke_ratio: f64) -> Self {
        let round = |v: f64| (v * 1.0e9).round() / 1.0e9;
        Self {
            kind: kind.to_owned(),
            grid: round(grid),
            frames,
            stroke_ratio: round(stroke_ratio),
        }
    }

    fn base_name(&self) -> String {
        format!(
            "Shock//{}_g{}_f{}_s{}",
            self.kind,
            format_num(self.grid),
            self.frames,
            format_num(self.stroke_ratio)
        )
    }

    pub fn outer_prefix(&self) -> String {
        format!("{}_o", self.base_name())
    }

    pub fn body_prefix(&self) -> String {
        if self.stroke_ratio == 0.0 {
            self.outer_prefix()
        } else {
            format!("{}_b", self.base_name())
        }
    }

    fn costume_name(prefix: &str, frame: u32) -> String {
        format!("{prefix}{frame}")
    }
}

/// 生成した1つのコスチューム。
#[derive(Clone, Debug)]
pub struct GeneratedCostume {
    pub name: String,
    pub bytes: Vec<u8>,
    pub center: [f64; 2],
}

fn svg_num(value: f64) -> String {
    if value == value.trunc() {
        format!("{}", value as i64)
    } else {
        let text = format!("{value:.6}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        text.to_owned()
    }
}

fn point(x: f64, y: f64) -> String {
    format!("{},{}", svg_num(x), svg_num(y))
}

fn line_costume(n: i32) -> GeneratedCostume {
    let (rect_w, rect_h, view_w, view_h) = if n <= 5 {
        let w = 100.0 * 2f64.powi(n);
        (w, 100.0, w + 20.0, 120.0)
    } else {
        let h = 100.0 / 2f64.powi(n - 5);
        (3200.0, h, 3220.0, h + 20.0)
    };
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" height=\"{}\" width=\"{}\">\n  <path fill=\"red\" d=\"M 10 10 L {} 10 L {} {} L 10 {} Z\"></path>\n</svg>",
        svg_num(view_w),
        svg_num(view_h),
        svg_num(view_h),
        svg_num(view_w),
        svg_num(10.0 + rect_w),
        svg_num(10.0 + rect_w),
        svg_num(10.0 + rect_h),
        svg_num(10.0 + rect_h),
    );
    GeneratedCostume {
        name: format!("Shapes//Line{n}"),
        bytes: svg.into_bytes(),
        center: [view_w / 2.0, view_h / 2.0],
    }
}

fn shape_kind(name: &str) -> Option<ShapeKind> {
    match name {
        "Rect" => Some(ShapeKind::Rect),
        "Hex" => Some(ShapeKind::Hex),
        "StarA" => Some(ShapeKind::StarA),
        "StarB" => Some(ShapeKind::StarB),
        "Arrow" => Some(ShapeKind::Arrow),
        _ => None,
    }
}

fn shape_costume(kind_name: &str, kind: ShapeKind, n: u32) -> GeneratedCostume {
    let ratio = 0.999f64.powf(2f64.powi(n as i32));
    let outer: Vec<(f64, f64)> = kind
        .points()
        .iter()
        .map(|p| {
            (
                100.0 + 50.0 * f64::from(p[0]),
                100.0 + 50.0 * f64::from(p[1]),
            )
        })
        .collect();
    let inner: Vec<(f64, f64)> = kind
        .points()
        .iter()
        .map(|p| {
            (
                100.0 + 50.0 * f64::from(p[0]) * ratio,
                100.0 + 50.0 * f64::from(p[1]) * ratio,
            )
        })
        .collect();
    let min_x = outer.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let max_x = outer.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let min_y = outer.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_y = outer.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let view_w = (max_x - min_x) * 3.0 + 40.0;
    let view_h = (max_y - min_y) * 3.0 + 40.0;
    let mut path = String::new();
    for (i, p) in outer.iter().enumerate() {
        path.push_str(&format!(
            "{} {} ",
            if i == 0 { "M" } else { "L" },
            point(p.0, p.1)
        ));
    }
    path.push_str("Z ");
    for (i, p) in inner.iter().rev().enumerate() {
        path.push_str(&format!(
            "{} {} ",
            if i == 0 { "M" } else { "L" },
            point(p.0, p.1)
        ));
    }
    path.push('Z');
    let svg = format!(
        "<svg id=\"{n}\" height=\"{}\" width=\"{}\" viewBox=\"0 0 {} {}\" xmlns=\"http://www.w3.org/2000/svg\">\n<g transform=\"translate({} {}) scale(3) translate(-100 -100)\">\n  <path d=\"{}\" fill=\"#ff0000\"></path>\n</g>\n</svg>",
        svg_num(view_h),
        svg_num(view_w),
        svg_num(view_w),
        svg_num(view_h),
        svg_num(view_w / 2.0),
        svg_num(view_h / 2.0),
        path,
    );
    GeneratedCostume {
        name: format!("Shapes//{kind_name}{n}"),
        bytes: svg.into_bytes(),
        center: [view_w / 2.0, view_h / 2.0],
    }
}

fn arc_point(radius: f64, angle_deg: f64) -> (f64, f64) {
    let rad = angle_deg * std::f64::consts::PI / 180.0;
    (100.0 + radius * rad.sin(), 100.0 - radius * rad.cos())
}

fn arc_a_costume(n: u32) -> GeneratedCostume {
    let theta = 360.0 / 2f64.powi(n as i32);
    let path = if n == 0 {
        "M 100,50 A 50,50 0 1,1 100,150 A 50,50 0 1,1 100,50 Z".to_owned()
    } else {
        let end = arc_point(50.0, theta);
        let large = if theta > 180.0 { 1 } else { 0 };
        format!(
            "M 100,100 L 100.000000,50.000000 A 50,50 0 {large},1 {} Z",
            point(end.0, end.1)
        )
    };
    let svg = format!(
        "<svg id=\"{n}\" height=\"340\" width=\"340\" viewBox=\"0 0 340 340\" xmlns=\"http://www.w3.org/2000/svg\">\n<g transform=\"translate(170 170) scale(3) translate(-100 -100)\">\n  <path d=\"{}\" fill=\"#ff0000\"></path>\n</g>\n</svg>",
        path
    );
    GeneratedCostume {
        name: format!("Shapes//ArcA{n}"),
        bytes: svg.into_bytes(),
        center: [170.0, 170.0],
    }
}

/// 魚眼は画像の縁だけを動かさない。外側の半径を保つため、円を縁に接するように描く。
fn arc_b_costume(n: u32) -> GeneratedCostume {
    let theta = 360.0 / 2f64.powi(n as i32);
    let path = if n == 0 {
        "M 100,50 A 50,50 0 1,1 100,150 A 50,50 0 1,1 100,50 Z M 100,75 A 25,25 0 1,0 100,125 A 25,25 0 1,0 100,75 Z".to_owned()
    } else {
        let outer_end = arc_point(50.0, theta);
        let inner_end = arc_point(25.0, theta);
        let large = if theta > 180.0 { 1 } else { 0 };
        format!(
            "M 100,50 A 50,50 0 {large},1 {} L {} A 25,25 0 {large},0 100,75 Z",
            point(outer_end.0, outer_end.1),
            point(inner_end.0, inner_end.1)
        )
    };
    let svg = format!(
        "<svg id=\"{n}\" height=\"300\" width=\"300\" viewBox=\"0 0 300 300\" xmlns=\"http://www.w3.org/2000/svg\">\n<g transform=\"translate(150 150) scale(3) translate(-100 -100)\">\n  <path fill-rule=\"evenodd\" d=\"{}\" fill=\"#ff0000\"></path>\n</g>\n</svg>",
        path
    );
    GeneratedCostume {
        name: format!("Shapes//ArcB{n}"),
        bytes: svg.into_bytes(),
        center: [150.0, 150.0],
    }
}

fn shadow_costume() -> GeneratedCostume {
    let svg = "<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\" viewBox=\"0,0,100,100\"><defs><radialGradient cx=\"50\" cy=\"50\" r=\"50\" gradientUnits=\"userSpaceOnUse\" id=\"color-1\"><stop offset=\"0\" stop-color=\"#000000\" stop-opacity=\"0.05882\"></stop><stop offset=\"1\" stop-color=\"#000000\" stop-opacity=\"0\"></stop></radialGradient></defs><circle cx=\"50\" cy=\"50\" r=\"50\" fill=\"url(#color-1)\"></circle></svg>";
    GeneratedCostume {
        name: "Tools//Shadow".to_owned(),
        bytes: svg.as_bytes().to_vec(),
        center: [50.0, 50.0],
    }
}

fn size_costumes() -> Vec<GeneratedCostume> {
    let empty = "<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" width=\"0\" height=\"0\" viewBox=\"0,0,0,0\"><g fill=\"none\" stroke=\"none\" stroke-miterlimit=\"10\" font-family=\"sans-serif\" font-size=\"12\"></g></svg>";
    let middle = "<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" width=\"480\" height=\"360\" viewBox=\"0,0,480,360\"><g fill=\"none\" stroke=\"none\" stroke-width=\"0\" stroke-miterlimit=\"10\"><path d=\"M0,360v-360h480v360z\"></path></g></svg>";
    let large = "<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" width=\"3115.61562\" height=\"3115.61562\" viewBox=\"0,0,3115.61562,3115.61562\"><g transform=\"translate(1317.80781,1377.80781)\"><g fill=\"none\" stroke=\"#000000\" stroke-width=\"0\" stroke-miterlimit=\"10\"><path d=\"M-1317.80781,1737.80781v-3115.61562h3115.61562v3115.61562z\"></path></g></g></svg>";
    vec![
        GeneratedCostume {
            name: "size//0".to_owned(),
            bytes: empty.as_bytes().to_vec(),
            center: [0.0, 0.0],
        },
        GeneratedCostume {
            name: "size//1".to_owned(),
            bytes: middle.as_bytes().to_vec(),
            center: [240.0, 180.0],
        },
        GeneratedCostume {
            name: "size//2".to_owned(),
            bytes: large.as_bytes().to_vec(),
            center: [1557.80781, 1557.80781],
        },
    ]
}

fn rotate_cw(x: f64, y: f64, angle_deg: f64) -> (f64, f64) {
    let rad = angle_deg * std::f64::consts::PI / 180.0;
    (x * rad.cos() - y * rad.sin(), x * rad.sin() + y * rad.cos())
}

fn polygon_ring_path(
    kind: ShapeKind,
    center: f64,
    outer_scale: f64,
    inner_scale: f64,
    inner_angle: f64,
) -> String {
    if outer_scale <= 0.0 {
        return String::new();
    }
    let mut path = String::new();
    let push_polygon = |scale: f64, angle: f64, path: &mut String| {
        for (i, p) in kind.points().iter().enumerate() {
            let (mut x, mut y) = (f64::from(p[0]) * scale, f64::from(p[1]) * scale);
            if angle != 0.0 {
                let rotated = rotate_cw(x, y, angle);
                x = rotated.0;
                y = rotated.1;
            }
            path.push_str(&format!(
                "{} {} ",
                if i == 0 { "M" } else { "L" },
                point(center + x, center + y)
            ));
        }
        path.push_str("Z ");
    };
    push_polygon(outer_scale, 0.0, &mut path);
    if inner_scale > 0.0 {
        push_polygon(inner_scale, inner_angle, &mut path);
    }
    path
}

fn sector_point(center: f64, radius: f64, angle_deg: f64) -> (f64, f64) {
    let rad = angle_deg * std::f64::consts::PI / 180.0;
    (center + radius * rad.sin(), center - radius * rad.cos())
}

fn circle_piece(center: f64, radius: f64, reverse: bool) -> String {
    let top = sector_point(center, radius, 0.0);
    let bottom = sector_point(center, radius, 180.0);
    let sweep = if reverse { 0 } else { 1 };
    format!(
        "M {} A {},{} 0 1,{} {} A {},{} 0 1,{} {} Z ",
        point(top.0, top.1),
        svg_num(radius),
        svg_num(radius),
        sweep,
        point(bottom.0, bottom.1),
        svg_num(radius),
        svg_num(radius),
        sweep,
        point(top.0, top.1),
    )
}

fn sector_ring_path(center: f64, outer: f64, inner: f64, spread: f64) -> String {
    if outer <= 0.0 {
        return String::new();
    }
    if spread >= 360.0 {
        let mut path = circle_piece(center, outer, false);
        if inner > 0.0 {
            path.push_str(&circle_piece(center, inner, true));
        }
        return path;
    }
    let outer_start = sector_point(center, outer, 0.0);
    let outer_end = sector_point(center, outer, spread);
    let large = if spread > 180.0 { 1 } else { 0 };
    if inner <= 0.0 {
        return format!(
            "M {} L {} A {},{} 0 {},1 {} Z ",
            point(center, center),
            point(outer_start.0, outer_start.1),
            svg_num(outer),
            svg_num(outer),
            large,
            point(outer_end.0, outer_end.1),
        );
    }
    let inner_end = sector_point(center, inner, spread);
    let inner_start = sector_point(center, inner, 0.0);
    format!(
        "M {} A {},{} 0 {},1 {} L {} A {},{} 0 {},0 {} Z ",
        point(outer_start.0, outer_start.1),
        svg_num(outer),
        svg_num(outer),
        large,
        point(outer_end.0, outer_end.1),
        point(inner_end.0, inner_end.1),
        svg_num(inner),
        svg_num(inner),
        large,
        point(inner_start.0, inner_start.1),
    )
}

fn shockwave_frame_costume(
    prefix: &str,
    frame: u32,
    kind: &str,
    grid_px: f64,
    outer_scale: f64,
    inner_scale: f64,
    inner_angle: f64,
) -> GeneratedCostume {
    const SIZE: f64 = 340.0;
    let center = SIZE / 2.0;
    let spread = match kind {
        "Half" => 180.0,
        "Quarter" => 90.0,
        "Eighth" => 45.0,
        _ => 360.0,
    };
    let path = match kind {
        "Circle" | "Half" | "Quarter" | "Eighth" => {
            sector_ring_path(center, outer_scale, inner_scale, spread)
        }
        "RB" => polygon_ring_path(
            ShapeKind::Rect,
            center,
            outer_scale,
            inner_scale,
            inner_angle,
        ),
        "Rect" => polygon_ring_path(ShapeKind::Rect, center, outer_scale, inner_scale, 0.0),
        "Hex" => polygon_ring_path(ShapeKind::Hex, center, outer_scale, inner_scale, 0.0),
        "StarA" => polygon_ring_path(ShapeKind::StarA, center, outer_scale, inner_scale, 0.0),
        "StarB" => polygon_ring_path(ShapeKind::StarB, center, outer_scale, inner_scale, 0.0),
        _ => String::new(),
    };
    let (defs, fill) = if grid_px > 0.0 {
        let half = grid_px / 2.0;
        (
            format!(
                "<defs><pattern id=\"g\" width=\"{}\" height=\"{}\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45 170 170)\"><rect width=\"{}\" height=\"{}\" fill=\"#ff0000\"/></pattern></defs>",
                svg_num(grid_px),
                svg_num(grid_px),
                svg_num(half),
                svg_num(grid_px),
            ),
            "url(#g)",
        )
    } else {
        (String::new(), "#ff0000")
    };
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"340\" height=\"340\" viewBox=\"0 0 340 340\">{}<rect width=\"340\" height=\"340\" fill=\"none\"/><path fill-rule=\"evenodd\" fill=\"{}\" d=\"{}\"/></svg>",
        defs,
        fill,
        path.trim_end(),
    );
    GeneratedCostume {
        name: ShockwaveNeed::costume_name(prefix, frame),
        bytes: svg.into_bytes(),
        center: [center, center],
    }
}

fn shockwave_costumes(need: &ShockwaveNeed) -> Vec<GeneratedCostume> {
    let mut out = Vec::new();
    let frames = need.frames.max(1);
    // 最後の直径を 300px に置く。スタンプの大きさは size / 3 で決める。
    let grid_px = if need.grid > 0.0 {
        need.grid * 3.0
    } else {
        0.0
    };
    let quant = |v: f64| (v * 4.0).round() / 4.0;
    for frame in 0..frames {
        let t = (f64::from(frame) + 0.5) / f64::from(frames);
        let out5 = 1.0 - (1.0 - t).powf(5.0);
        let inner_frac = if need.kind == "RB" {
            out5 * (1.0 - (1.0 - t.sqrt()).powi(2))
        } else {
            (1.0 - (1.0 - t).powf(3.6)) * out5
        };
        let inner_angle = -30.0 * (1.0 - t.sqrt());
        let outer = quant(150.0 * out5);
        let inner = quant(150.0 * inner_frac);
        let angle = quant(inner_angle);
        out.push(shockwave_frame_costume(
            &need.outer_prefix(),
            frame,
            &need.kind,
            grid_px,
            outer,
            inner,
            angle,
        ));
        if need.stroke_ratio != 0.0 {
            let stroke = 300.0 * need.stroke_ratio;
            out.push(shockwave_frame_costume(
                &need.body_prefix(),
                frame,
                &need.kind,
                grid_px,
                quant(outer - stroke),
                quant(inner + stroke),
                angle,
            ));
        }
    }
    out
}

fn levels_or_all(levels: &BTreeSet<u32>, all: bool, max: u32) -> Vec<u32> {
    if all {
        return (0..=max).collect();
    }
    levels.iter().copied().filter(|n| *n <= max).collect()
}

pub fn generated_costumes(needs: &ShapeNeeds) -> Vec<GeneratedCostume> {
    let mut out = Vec::new();
    if needs.line {
        if needs.line_all {
            for n in -9..=9 {
                out.push(line_costume(n));
            }
        } else {
            for n in needs
                .line_levels
                .iter()
                .copied()
                .filter(|n| (-9..=9).contains(n))
            {
                out.push(line_costume(n));
            }
        }
    }
    if needs.arc {
        for n in levels_or_all(&needs.arc_a_levels, needs.arc_a_all, 16) {
            out.push(arc_a_costume(n));
        }
        for n in levels_or_all(&needs.arc_b_levels, needs.arc_b_all, 16) {
            out.push(arc_b_costume(n));
        }
    }
    if needs.shadow {
        out.push(shadow_costume());
    }
    if needs.shape {
        let kinds: Vec<String> = if needs.shape_kinds.is_empty() {
            ["Rect", "Hex", "StarA", "StarB", "Arrow"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        } else {
            needs.shape_kinds.clone()
        };
        let unknown_kind = needs.shape_kinds.is_empty();
        for kind_name in &kinds {
            if let Some(kind) = shape_kind(kind_name) {
                let all = unknown_kind || needs.shape_all_levels.contains(kind_name);
                let levels = if all {
                    (0..=13).collect()
                } else {
                    needs
                        .shape_levels
                        .get(kind_name)
                        .map(|levels| levels_or_all(levels, false, 13))
                        .unwrap_or_default()
                };
                for n in levels {
                    out.push(shape_costume(kind_name, kind, n));
                }
            }
        }
    }
    for need in &needs.shockwaves {
        out.extend(shockwave_costumes(need));
    }
    if needs.size_trick {
        out.extend(size_costumes());
    }
    out
}

pub fn blank_svg() -> Vec<u8> {
    b"<svg width=\"0\" height=\"0\" viewBox=\"0 0 0 0\" xmlns=\"http://www.w3.org/2000/svg\"></svg>"
        .to_vec()
}
