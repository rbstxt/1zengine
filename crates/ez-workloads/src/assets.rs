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

/// 大きい絵の幅。
pub(crate) const LARGE_W: usize = 1440;
/// 大きい絵の高さ。
pub(crate) const LARGE_H: usize = 1080;

/// ChangingCostumes と ImageSequence 用。1440x1080 PNG を `count` 枚。
///
/// 偶数番目は写真風のなめらかなノイズ、奇数番目は単純な図形。半々にする。
/// 写真風はなめらかなため Fast 圧縮でも1枚1MB前後に収まる。
pub fn large_costumes(count: usize) -> Vec<CostumeArt> {
    (0..count)
        .map(|i| CostumeArt {
            name: format!("c{i}"),
            bytes: large_png(i),
            extension: "png",
            center: [720.0, 540.0],
            size: [1440.0, 1080.0],
        })
        .collect()
}

fn large_png(index: usize) -> Vec<u8> {
    if index.is_multiple_of(2) {
        photo_png(index)
    } else {
        shapes_png(index)
    }
}

/// 決定的な乱数。splitmix64。
struct Seed(u64);

impl Seed {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn range(&mut self, max: usize) -> usize {
        (self.next_u64() % max as u64) as usize
    }

    /// `-amp` から `amp` 未満の値。
    fn value(&mut self, amp: i32) -> i32 {
        (((self.next_u64() & 0xff) as i32) - 128) * amp / 128
    }
}

/// 一辺が `CELL` の格子点の値と、その横の個数。
fn noise<const CELL: usize>(rng: &mut Seed, amp: i32) -> (Vec<i32>, usize) {
    let gw = LARGE_W / CELL + 1;
    let gh = LARGE_H / CELL + 1;
    ((0..gw * gh).map(|_| rng.value(amp)).collect(), gw)
}

/// 格子点の双一次補間。
fn bilinear<const CELL: usize>(grid: &[i32], gw: usize, x: usize, y: usize) -> i32 {
    let cell = CELL as i32;
    let gx = x / CELL;
    let gy = y / CELL;
    let fx = (x % CELL) as i32;
    let fy = (y % CELL) as i32;
    let a = grid[gy * gw + gx];
    let b = grid[gy * gw + gx + 1];
    let c = grid[(gy + 1) * gw + gx];
    let d = grid[(gy + 1) * gw + gx + 1];
    let top = a * (cell - fx) + b * fx;
    let bottom = c * (cell - fx) + d * fx;
    (top * (cell - fy) + bottom * fy) / (cell * cell)
}

/// 写真風の絵。なめらかな明暗と色のむらに、弱い横と縦の傾斜を重ねる。
/// 値は4刻みに丸め、大きくなりすぎないようにする。
fn photo_png(index: usize) -> Vec<u8> {
    let mut rng = Seed(0x2545_f491_4f6c_dd1d ^ (index as u64).wrapping_mul(0x9e37_79b9));
    let (coarse, coarse_w) = noise::<120>(&mut rng, 50);
    let (fine, fine_w) = noise::<40>(&mut rng, 14);
    let (tint_r, tint_w) = noise::<180>(&mut rng, 10);
    let (tint_g, _) = noise::<180>(&mut rng, 10);
    let (tint_b, _) = noise::<180>(&mut rng, 10);
    let pal = palette(index);
    let cols: Vec<[i32; 3]> = (0..LARGE_W)
        .map(|x| {
            let x = x as i32;
            let span = (LARGE_W - 1) as i32;
            [0, 1, 2].map(|ch| {
                let a = pal[0][ch] as i32;
                let b = pal[1][ch] as i32;
                a + (b - a) * x / span
            })
        })
        .collect();
    let mut img = vec![0u8; LARGE_W * LARGE_H * 4];
    for (y, row_img) in img
        .as_chunks_mut::<{ LARGE_W * 4 }>()
        .0
        .iter_mut()
        .enumerate()
    {
        let row: [i32; 3] = [0, 1, 2].map(|ch| {
            (pal[2][ch] as i32 - pal[0][ch] as i32) * y as i32 / (2 * (LARGE_H - 1) as i32)
        });
        for (x, px) in row_img.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let lum =
                bilinear::<120>(&coarse, coarse_w, x, y) + bilinear::<40>(&fine, fine_w, x, y);
            let tint = [
                bilinear::<180>(&tint_r, tint_w, x, y),
                bilinear::<180>(&tint_g, tint_w, x, y),
                bilinear::<180>(&tint_b, tint_w, x, y),
            ];
            for ch in 0..3 {
                let v = (cols[x][ch] + row[ch] + lum + tint[ch]).clamp(0, 255);
                px[ch] = (v & !3) as u8;
            }
            px[3] = 255;
        }
    }
    encode_png(LARGE_W, LARGE_H, &img)
}

/// 単純な図形だけの絵。四角と円を数個重ねる。
fn shapes_png(index: usize) -> Vec<u8> {
    let mut rng = Seed(0x0123_4567_89ab_cdef ^ (index as u64).wrapping_mul(0xbf58_476d));
    let pal = palette(index);
    let mut img = vec![0u8; LARGE_W * LARGE_H * 4];
    for px in img.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&pal[0]);
    }
    for _ in 0..5 {
        let w = 120 + rng.range(420);
        let h = 90 + rng.range(300);
        let x = rng.range(LARGE_W - w);
        let y = rng.range(LARGE_H - h);
        fill_rect(&mut img, x, y, w, h, pal[1 + (rng.next_u64() & 1) as usize]);
    }
    for _ in 0..4 {
        let r = 70 + rng.range(360);
        let cx = rng.range(LARGE_W) as i32;
        let cy = rng.range(LARGE_H) as i32;
        fill_circle(
            &mut img,
            cx,
            cy,
            r as i32,
            pal[1 + (rng.next_u64() & 1) as usize],
        );
    }
    // 輪。外側を描いて内側を背景色で戻す。
    let cx = rng.range(LARGE_W) as i32;
    let cy = rng.range(LARGE_H) as i32;
    fill_circle(&mut img, cx, cy, 220, pal[2]);
    fill_circle(&mut img, cx, cy, 130, pal[0]);
    encode_png(LARGE_W, LARGE_H, &img)
}

fn fill_rect(img: &mut [u8], x: usize, y: usize, w: usize, h: usize, color: [u8; 4]) {
    for row in img
        .as_chunks_mut::<{ LARGE_W * 4 }>()
        .0
        .iter_mut()
        .skip(y)
        .take(h)
    {
        for px in row.as_chunks_mut::<4>().0.iter_mut().skip(x).take(w) {
            px.copy_from_slice(&color);
        }
    }
}

fn fill_circle(img: &mut [u8], cx: i32, cy: i32, r: i32, color: [u8; 4]) {
    for dy in -r..=r {
        let y = cy + dy;
        if !(0..LARGE_H as i32).contains(&y) {
            continue;
        }
        let dx = ((r * r - dy * dy) as f64).sqrt() as i32;
        if cx + dx < 0 || cx - dx >= LARGE_W as i32 {
            continue;
        }
        let row_start = (y as usize) * LARGE_W * 4;
        let row = &mut img[row_start..row_start + LARGE_W * 4];
        let x0 = (cx - dx).max(0) as usize;
        let x1 = (cx + dx).min(LARGE_W as i32 - 1).max(0) as usize;
        for px in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .skip(x0)
            .take(x1 + 1 - x0)
        {
            px.copy_from_slice(&color);
        }
    }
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
