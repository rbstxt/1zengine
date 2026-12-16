//! 図形用のコスチュームをコードで作る。
//!
//! 線、Arc、Shape、影のSVGは元のエンジンと同じ形と名前にする。

use ez_core::draw::ShapeKind;

/// 作るコスチュームの範囲。
#[derive(Clone, Debug, Default)]
pub struct ShapeNeeds {
    pub line: bool,
    pub arc: bool,
    pub shadow: bool,
    pub shape: bool,
    /// 形の名前 (`Rect` など)。空なら全部作る。
    pub shape_kinds: Vec<String>,
    pub size_trick: bool,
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

fn line_costume(n: u32) -> GeneratedCostume {
    let (rect_w, rect_h, view_w, view_h) = if n <= 5 {
        let w = 100.0 * 2f64.powi(n as i32);
        (w, 100.0, w + 20.0, 120.0)
    } else {
        let h = 100.0 / 2f64.powi((n - 5) as i32);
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
    path.push_str("Z");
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
        "<svg id=\"{n}\" height=\"340\" width=\"340\" viewBox=\"0 0 340 340\" xmlns=\"http://www.w3.org/2000/svg\">\n<g transform=\"translate(170 170) scale(3) translate(-100 -100)\">\n  <path fill-rule=\"evenodd\" d=\"{}\" fill=\"#ff0000\"></path>\n</g>\n</svg>",
        path
    );
    GeneratedCostume {
        name: format!("Shapes//ArcB{n}"),
        bytes: svg.into_bytes(),
        center: [170.0, 170.0],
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

pub fn generated_costumes(needs: &ShapeNeeds) -> Vec<GeneratedCostume> {
    let mut out = Vec::new();
    if needs.line {
        for n in 0..=9 {
            out.push(line_costume(n));
        }
    }
    if needs.arc {
        for n in 0..=16 {
            out.push(arc_a_costume(n));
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
        for kind_name in &kinds {
            if let Some(kind) = shape_kind(kind_name) {
                for n in 0..=13 {
                    out.push(shape_costume(kind_name, kind, n));
                }
            }
        }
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
