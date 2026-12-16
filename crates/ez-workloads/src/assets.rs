//! コスチュームの素材。SVGは文字列、PNGは自前のパターンから書き出す。
//!
//! どれも決定的で、同じ引数からは同じバイト列になる。

use crate::CostumeArt;

/// 小さいコスチューム用の色。
const PALETTE: [&str; 20] = [
    "#e74c3c", "#e67e22", "#f1c40f", "#2ecc71", "#1abc9c", "#3498db", "#9b59b6", "#e91e63",
    "#ff5722", "#795548", "#607d8b", "#ffc107", "#8bc34a", "#00bcd4", "#673ab7", "#f44336",
    "#4caf50", "#2196f3", "#ff9800", "#e040fb",
];

fn svg(width: usize, height: usize, body: &str) -> Vec<u8> {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\">{body}</svg>"
    )
    .into_bytes()
}

/// 一辺 `s` の正方形に収まる簡単な図形。`shape` で形を選ぶ。
fn shape_body(shape: usize, s: f64, c: &str) -> String {
    let cx = s / 2.0;
    let cy = s / 2.0;
    match shape {
        // 円
        0 => format!(
            "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{}\" fill=\"{c}\"/>",
            s * 0.44
        ),
        // 四角
        1 => format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{c}\"/>",
            s * 0.12,
            s * 0.12,
            s * 0.76,
            s * 0.76
        ),
        // 三角
        2 => format!(
            "<polygon points=\"{cx},{top} {right},{bot} {left},{bot}\" fill=\"{c}\"/>",
            top = s * 0.06,
            right = s * 0.94,
            bot = s * 0.9,
            left = s * 0.06,
        ),
        // ひし形
        3 => format!(
            "<polygon points=\"{cx},{top} {right},{cy} {cx},{bot} {left},{cy}\" fill=\"{c}\"/>",
            top = s * 0.04,
            right = s * 0.96,
            bot = s * 0.96,
            left = s * 0.04,
        ),
        // 4方向の星
        4 => {
            let i = s * 0.16;
            format!(
                "<polygon points=\"{cx},{top} {rx},{ry} {right},{cy} {rx},{ry2} \
                 {cx},{bot} {lx},{ry2} {left},{cy} {lx},{ry}\" fill=\"{c}\"/>",
                top = s * 0.04,
                rx = cx + i,
                ry = cy - i,
                right = s * 0.96,
                ry2 = cy + i,
                bot = s * 0.96,
                lx = cx - i,
                left = s * 0.04,
            )
        }
        // 六角形
        5 => {
            let r = s * 0.46;
            let mut pts = String::new();
            for k in 0..6 {
                let a = std::f64::consts::FRAC_PI_3 * k as f64 + std::f64::consts::FRAC_PI_6;
                if k > 0 {
                    pts.push(' ');
                }
                pts.push_str(&format!("{},{}", cx + r * a.cos(), cy + r * a.sin()));
            }
            format!("<polygon points=\"{pts}\" fill=\"{c}\"/>")
        }
        // 輪
        6 => format!(
            "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{}\" fill=\"none\" stroke=\"{c}\" \
             stroke-width=\"{}\"/>",
            s * 0.4,
            (s * 0.16).max(1.0)
        ),
        // 十字
        _ => format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{c}\"/>\
             <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{c}\"/>",
            s * 0.3,
            s * 0.06,
            s * 0.4,
            s * 0.88,
            s * 0.06,
            s * 0.3,
            s * 0.88,
            s * 0.4
        ),
    }
}

fn shape_svg(shape: usize, size: f64, color: &str) -> Vec<u8> {
    let s = size as usize;
    svg(s, s, &shape_body(shape, size, color))
}

/// ManySmall 用。大きさ4〜24の小さいコスチューム20種類。
pub fn small_costumes() -> Vec<CostumeArt> {
    (0..20)
        .map(|i| {
            // i*5 mod 21 は 0..20 をほぼ一周するので、大きさが4〜24に散る。
            let size = 4.0 + ((i * 5) % 21) as f64;
            CostumeArt {
                name: format!("m{i}"),
                bytes: shape_svg(i % 8, size, PALETTE[i % PALETTE.len()]),
                extension: "svg",
                center: [size / 2.0, size / 2.0],
                size: [size, size],
            }
        })
        .collect()
}

/// Shapes 用。HSVA Queue と Queue が使う中くらいのコスチューム8種類。
pub fn shape_costumes() -> Vec<CostumeArt> {
    (0..8)
        .map(|i| {
            let size = 48.0;
            CostumeArt {
                name: format!("s{i}"),
                bytes: shape_svg(i, size, PALETTE[(i * 3 + 4) % PALETTE.len()]),
                extension: "svg",
                center: [size / 2.0, size / 2.0],
                size: [size, size],
            }
        })
        .collect()
}

/// Compute 用。小さい図形のコスチューム10種類。
pub fn glyph_costumes() -> Vec<CostumeArt> {
    (0..10)
        .map(|i| {
            let size = 30.0 + (i % 3) as f64 * 4.0;
            CostumeArt {
                name: format!("k{i}"),
                bytes: shape_svg((i + 2) % 8, size, PALETTE[(i * 3 + 9) % PALETTE.len()]),
                extension: "svg",
                center: [size / 2.0, size / 2.0],
                size: [size, size],
            }
        })
        .collect()
}

/// 画面全体を覆う SVG。グラデーションと、余白の多い斜めの帯を交互に作る。
fn panel_svg(i: usize) -> Vec<u8> {
    let c1 = PALETTE[(i * 5 + 1) % PALETTE.len()];
    let c2 = PALETTE[(i * 5 + 8) % PALETTE.len()];
    let c3 = PALETTE[(i * 5 + 15) % PALETTE.len()];
    let o1 = 0.25 + (i % 4) as f64 * 0.08;
    let o2 = 0.2 + ((i + 1) % 4) as f64 * 0.08;
    let o3 = 0.15 + ((i + 2) % 4) as f64 * 0.08;
    let body = if i.is_multiple_of(2) {
        format!(
            "<defs><linearGradient id=\"g\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\">\
             <stop offset=\"0\" stop-color=\"{c1}\" stop-opacity=\"{o1}\"/>\
             <stop offset=\"0.55\" stop-color=\"{c2}\" stop-opacity=\"{o2}\"/>\
             <stop offset=\"1\" stop-color=\"{c3}\" stop-opacity=\"{o3}\"/>\
             </linearGradient></defs>\
             <rect width=\"540\" height=\"405\" fill=\"url(#g)\"/>"
        )
    } else {
        format!(
            "<defs><radialGradient id=\"g\" cx=\"0.5\" cy=\"0.45\" r=\"0.8\">\
             <stop offset=\"0\" stop-color=\"{c2}\" stop-opacity=\"{o2}\"/>\
             <stop offset=\"0.6\" stop-color=\"{c1}\" stop-opacity=\"{o1}\"/>\
             <stop offset=\"1\" stop-color=\"{c3}\" stop-opacity=\"{o3}\"/>\
             </radialGradient></defs>\
             <rect width=\"540\" height=\"405\" fill=\"url(#g)\"/>"
        )
    };
    svg(540, 405, &body)
}

/// FullScreenAlpha 用。`count` 枚の全画面コスチューム。SVGとPNGを混ぜる。
pub fn panel_costumes(count: usize) -> Vec<CostumeArt> {
    (0..count)
        .map(|i| {
            // 3種類を混ぜる。2番目はPNG。
            let (bytes, extension) = match i % 3 {
                0 | 1 => (panel_svg(i), "svg"),
                // 全画面なので縁の透過は入れない。
                _ => (pattern_png(i, 540, 405, 0), "png"),
            };
            CostumeArt {
                name: format!("f{i}"),
                bytes,
                extension,
                center: [270.0, 202.5],
                size: [540.0, 405.0],
            }
        })
        .collect()
}

/// ChangingCostumes 用。`count` 枚の 960x720 PNG。縁は透明。
pub fn photo_costumes(count: usize) -> Vec<CostumeArt> {
    (0..count)
        .map(|i| CostumeArt {
            name: format!("c{i}"),
            bytes: pattern_png(i, 960, 720, 120),
            extension: "png",
            center: [480.0, 360.0],
            size: [960.0, 720.0],
        })
        .collect()
}

/// HSV を RGB にする。`h` は度、`s` `v` は 0..1。
fn hsv(h: f64, s: f64, v: f64) -> [u8; 3] {
    let hp = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    ]
}

/// PNG1枚分のパレット。背景、主な色、差し色の3色。
fn palette(index: usize) -> [[u8; 4]; 3] {
    let h0 = (index * 47 % 360) as f64;
    [
        hsv(h0, 0.5, 0.95),
        hsv(h0 + 140.0, 0.7, 0.8),
        hsv(h0 + 265.0, 0.75, 0.65),
    ]
    .map(|[r, g, b]| [r, g, b, 255])
}

/// ブロックの模様の種類。返すのはパレットの番号（0..2）。
fn pattern_at(kind: usize, index: usize, bx: usize, by: usize, wb: usize, hb: usize) -> usize {
    match kind {
        // 斜めの3色縞
        0 => {
            let w = 6 + index % 5;
            (bx / w + by / w + index) % 3
        }
        // 市松
        1 => {
            let c = 5 + index % 7;
            if (bx / c + by / c) % 2 == 1 { 2 } else { 1 }
        }
        // 水玉
        2 => {
            let g = 9 + index % 6;
            let gx = (bx % g) as isize - g as isize / 2;
            let gy = (by % g) as isize - g as isize / 2;
            let r = (g / 3).max(1) as isize;
            if gx * gx + gy * gy < r * r { 2 } else { 1 }
        }
        // レンガ
        3 => {
            let bw = 7;
            let bh = 4 + index % 3;
            let row = by / bh;
            let col = bx / bw + row % 2 * 3;
            if (col + row) % 2 == 1 { 2 } else { 1 }
        }
        // 同心円
        4 => {
            let cx = wb as isize / 2 + (index % 7) as isize * 8 - 24;
            let cy = hb as isize / 2;
            let r2 = (bx as isize - cx).pow(2) + (by as isize - cy).pow(2);
            (r2 / 100).rem_euclid(3) as usize
        }
        // 格子
        _ => {
            let f = 4 + index % 4;
            (bx / f + 2 * (by / f)) % 3
        }
    }
}

/// パターン入りの PNG を作る。3px ごとのブロックで塗り、`margin` ぶんの縁は透明にする。
pub fn pattern_png(index: usize, width: usize, height: usize, margin: usize) -> Vec<u8> {
    const BLOCK: usize = 3;
    let wb = width / BLOCK;
    let hb = height / BLOCK;
    debug_assert_eq!(wb * BLOCK, width);
    debug_assert_eq!(hb * BLOCK, height);

    let pal = palette(index);
    let transparent = [0u8; 4];
    let mx = margin;
    let my = margin * height / width;
    let mut img = vec![0u8; width * height * 4];

    for by in 0..hb {
        for bx in 0..wb {
            let x0 = bx * BLOCK;
            let y0 = by * BLOCK;
            let inside =
                x0 >= mx && x0 + BLOCK <= width - mx && y0 >= my && y0 + BLOCK <= height - my;
            let color = if inside {
                pal[pattern_at(index % 6, index, bx, by, wb, hb)]
            } else {
                transparent
            };
            for dy in 0..BLOCK {
                let base = ((y0 + dy) * width + x0) * 4;
                for dx in 0..BLOCK {
                    let o = base + dx * 4;
                    img[o..o + 4].copy_from_slice(&color);
                }
            }
        }
    }

    encode_png(width, height, &img)
}

/// RGBA の生データを PNG にする。速さ優先で `Compression::Fast`。
fn encode_png(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().expect("PNGヘッダを書けません");
    writer
        .write_image_data(rgba)
        .expect("PNGの画像データを書けません");
    writer.finish().expect("PNGを仕上げられません");
    out
}
