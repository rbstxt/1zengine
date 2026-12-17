// DrawCommand 1 個を 1 インスタンスとして、外接する四角形を描く。
// コスチュームの効果の式は scratch-render の sprite.frag / ShaderManager.js に合わせる。
// 色は sRGB に変換せず、乗算済みアルファのまま出す。

const KIND_COSTUME: u32 = 0u;
const KIND_LINE: u32 = 1u;
const KIND_ARC: u32 = 2u;
const KIND_SHAPE: u32 = 3u;
const KIND_SOFT: u32 = 4u;
const KIND_TINT: u32 = 5u;

const STAGE_HALF_W: f32 = 240.0;
const STAGE_HALF_H: f32 = 180.0;
const PI: f32 = 3.141592653589793;
const EPSILON: f32 = 1e-3;

struct Frame {
    page_base: u32,
    padding: u32,
    pixel: vec2<f32>,
}

struct AtlasItem {
    place: vec4<u32>,
    origin: vec4<f32>,
    crop: vec4<f32>,
    center_size: vec4<f32>,
}

struct VsIn {
    @location(0) corner: vec2<f32>,
    @location(1) a: vec4<f32>,
    @location(2) b: vec4<f32>,
    @location(3) c: vec4<f32>,
    @location(4) info: vec4<u32>,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) stage: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) a: vec4<f32>,
    @location(3) @interpolate(flat) b: vec4<f32>,
    @location(4) @interpolate(flat) c: vec4<f32>,
    @location(5) @interpolate(flat) info: vec4<u32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var atlas_tex: texture_2d_array<f32>;
@group(0) @binding(2) var atlas_samp: sampler;
@group(0) @binding(3) var<storage, read> items: array<AtlasItem>;

fn px() -> f32 {
    return max(frame.pixel.x, frame.pixel.y);
}

fn rotate_cw(v: vec2<f32>, degrees: f32) -> vec2<f32> {
    let rad = radians(degrees);
    let cs = cos(rad);
    let sn = sin(rad);
    return vec2<f32>(v.x * cs + v.y * sn, v.y * cs - v.x * sn);
}

fn costume_corner(corner: vec2<f32>, a: vec4<f32>, item: AtlasItem) -> vec2<f32> {
    let scale = a.z / 100.0;
    let center = item.center_size.xy;
    let size = item.center_size.zw;
    let local = vec2<f32>(corner.x * size.x - center.x, center.y - corner.y * size.y) * scale;
    return a.xy + rotate_cw(local, a.w - 90.0);
}

fn shape_count(kind: u32) -> u32 {
    if (kind == 0u) { return 4u; }
    if (kind == 1u) { return 6u; }
    if (kind == 2u) { return 16u; }
    if (kind == 3u) { return 12u; }
    if (kind == 4u) { return 4u; }
    return 0u;
}

// draw.rs の ShapeKind::points と同じ順。y は下が正。
fn shape_pt(kind: u32, i: u32) -> vec2<f32> {
    if (kind == 0u) {
        if (i == 0u) { return vec2<f32>(-1.0, -1.0); }
        if (i == 1u) { return vec2<f32>(1.0, -1.0); }
        if (i == 2u) { return vec2<f32>(1.0, 1.0); }
        return vec2<f32>(-1.0, 1.0);
    }
    if (kind == 1u) {
        if (i == 0u) { return vec2<f32>(0.0, -1.0); }
        if (i == 1u) { return vec2<f32>(0.8660254, -0.5); }
        if (i == 2u) { return vec2<f32>(0.8660254, 0.5); }
        if (i == 3u) { return vec2<f32>(0.0, 1.0); }
        if (i == 4u) { return vec2<f32>(-0.8660254, 0.5); }
        return vec2<f32>(-0.8660254, -0.5);
    }
    if (kind == 2u) {
        if (i == 0u) { return vec2<f32>(0.0, -1.0); }
        if (i == 1u) { return vec2<f32>(0.25512228, -0.6159197); }
        if (i == 2u) { return vec2<f32>(0.7071068, -0.7071068); }
        if (i == 3u) { return vec2<f32>(0.6159197, -0.25512228); }
        if (i == 4u) { return vec2<f32>(1.0, 0.0); }
        if (i == 5u) { return vec2<f32>(0.6159197, 0.25512228); }
        if (i == 6u) { return vec2<f32>(0.7071068, 0.7071068); }
        if (i == 7u) { return vec2<f32>(0.25512228, 0.6159197); }
        if (i == 8u) { return vec2<f32>(0.0, 1.0); }
        if (i == 9u) { return vec2<f32>(-0.25512228, 0.6159197); }
        if (i == 10u) { return vec2<f32>(-0.7071068, 0.7071068); }
        if (i == 11u) { return vec2<f32>(-0.6159197, 0.25512228); }
        if (i == 12u) { return vec2<f32>(-1.0, 0.0); }
        if (i == 13u) { return vec2<f32>(-0.6159197, -0.25512228); }
        if (i == 14u) { return vec2<f32>(-0.7071068, -0.7071068); }
        return vec2<f32>(-0.25512228, -0.6159197);
    }
    if (kind == 3u) {
        if (i == 0u) { return vec2<f32>(0.0, -1.0); }
        if (i == 1u) { return vec2<f32>(0.25, -0.4330127); }
        if (i == 2u) { return vec2<f32>(0.8660254, -0.5); }
        if (i == 3u) { return vec2<f32>(0.5, 0.0); }
        if (i == 4u) { return vec2<f32>(0.8660254, 0.5); }
        if (i == 5u) { return vec2<f32>(0.25, 0.4330127); }
        if (i == 6u) { return vec2<f32>(0.0, 1.0); }
        if (i == 7u) { return vec2<f32>(-0.25, 0.4330127); }
        if (i == 8u) { return vec2<f32>(-0.8660254, 0.5); }
        if (i == 9u) { return vec2<f32>(-0.5, 0.0); }
        if (i == 10u) { return vec2<f32>(-0.8660254, -0.5); }
        return vec2<f32>(-0.25, -0.4330127);
    }
    if (i == 0u) { return vec2<f32>(0.0, 0.0); }
    if (i == 1u) { return vec2<f32>(1.6681786, -0.33182136); }
    if (i == 2u) { return vec2<f32>(2.0, 0.0); }
    return vec2<f32>(1.6681786, 0.33182136);
}

fn shape_world(p: vec2<f32>, pos: vec2<f32>, direction: f32, mul: f32) -> vec2<f32> {
    let local = vec2<f32>(p.x * mul, -p.y * mul);
    return pos + rotate_cw(local, direction - 90.0);
}

fn shape_corner(corner: vec2<f32>, a: vec4<f32>, b: vec4<f32>, margin: f32) -> vec2<f32> {
    let kind = u32(round(b.y));
    let n = shape_count(kind);
    if (n == 0u) {
        return a.xy;
    }
    let outer = max(max(a.z, 0.0), max(a.w, 0.0));
    var mn = vec2<f32>(1e9, 1e9);
    var mx = vec2<f32>(-1e9, -1e9);
    for (var i = 0u; i < 16u; i = i + 1u) {
        if (i >= n) {
            break;
        }
        let w = shape_world(shape_pt(kind, i), a.xy, b.x, outer);
        mn = min(mn, w);
        mx = max(mx, w);
    }
    return mix(mn - vec2<f32>(margin), mx + vec2<f32>(margin), corner);
}

fn line_corner(corner: vec2<f32>, a: vec4<f32>, reach: f32, pad: f32) -> vec2<f32> {
    let p1 = a.xy;
    let p2 = a.zw;
    let d = p2 - p1;
    let len = length(d);
    let dir = select(vec2<f32>(1.0, 0.0), d / max(len, 1e-6), len > 1e-6);
    let nrm = vec2<f32>(-dir.y, dir.x);
    let along = mix(-pad, len + pad, corner.x);
    let across = mix(-reach, reach, corner.y);
    return p1 + dir * along + nrm * across;
}

@vertex
fn vs_main(input_data: VsIn) -> VsOut {
    var result_data: VsOut;
    result_data.a = input_data.a;
    result_data.b = input_data.b;
    result_data.c = input_data.c;
    result_data.info = input_data.info;
    result_data.uv = input_data.corner;
    let kind = input_data.info.x;
    let margin = px();
    var stage = vec2<f32>(0.0);
    if (kind == KIND_COSTUME || kind == KIND_TINT) {
        var slot = input_data.info.y;
        if ((slot & 0x80000000u) != 0u) {
            slot = frame.page_base + (slot & 0x7fffffffu);
            result_data.info.y = slot;
        }
        let item = items[slot];
        let warp = kind == KIND_COSTUME && (any(input_data.b.yzw != vec3<f32>(0.0)) || input_data.c.x != 0.0);
        if (!warp) {
            result_data.uv = mix(item.crop.xy, item.crop.zw, input_data.corner);
            if (kind == KIND_TINT || (input_data.b.x == 0.0 && input_data.c.y == 0.0)) {
                result_data.info = vec4<u32>(6u, item.place.x, 0u, 0u);
                let wh = vec2<f32>(item.place.yz);
                result_data.b = vec4<f32>((item.origin.xy + 0.5) / item.origin.zw,
                    (item.origin.xy + wh - 0.5) / item.origin.zw);
                result_data.c = select(vec4<f32>(1.0 - clamp(input_data.c.z * 0.01, 0.0, 1.0)),
                    premul(input_data.c.rgb, input_data.c.a), kind == KIND_TINT);
                if (kind == KIND_TINT) { result_data.info.z = 1u; }
            }
        }
        stage = costume_corner(result_data.uv, input_data.a, item);
        if (result_data.info.x == 6u) {
            result_data.uv = (item.origin.xy + result_data.uv * vec2<f32>(item.place.yz)) / item.origin.zw;
        }
    } else if (kind == KIND_LINE) {
        let width = max(abs(input_data.b.x), margin);
        stage = line_corner(input_data.corner, input_data.a, width * 0.5 + margin * 0.55, margin * 0.55);
    } else if (kind == KIND_SOFT) {
        let radius = select(abs(input_data.b.x) * 0.5, abs(input_data.b.y), abs(input_data.b.y) > 0.0);
        let reach = max(radius, margin) + margin * 0.05;
        stage = line_corner(input_data.corner, input_data.a, reach, reach);
    } else if (kind == KIND_ARC) {
        let outer = max(max(input_data.a.z, 0.0), max(input_data.a.w, 0.0)) + margin;
        let angles = radians(vec2<f32>(wrap360(input_data.b.x), wrap360(input_data.b.y)));
        result_data.info = vec4<u32>(kind, 0u, bitcast<vec2<u32>>(vec2<f32>(cos(angles.x), -sin(angles.x))));
        result_data.uv = vec2<f32>(cos(angles.y), -sin(angles.y));
        let mn = input_data.a.xy - vec2<f32>(outer);
        let mx = input_data.a.xy + vec2<f32>(outer);
        stage = mix(mn, mx, input_data.corner);
    } else if (kind == KIND_SHAPE) {
        result_data.info.y = 0u;
        stage = shape_corner(input_data.corner, input_data.a, input_data.b, margin);
    }
    result_data.stage = stage;
    result_data.clip = vec4<f32>(stage.x / STAGE_HALF_W, stage.y / STAGE_HALF_H, 0.0, 1.0);
    return result_data;
}

fn sd_box(along: f32, across: f32, len: f32, half_w: f32) -> f32 {
    let ax = abs(along - len * 0.5) - len * 0.5;
    let ay = abs(across) - half_w;
    let outside = length(max(vec2<f32>(ax, ay), vec2<f32>(0.0)));
    let inside = min(max(ax, ay), 0.0);
    return outside + inside;
}

fn sd_line(p: vec2<f32>, a: vec4<f32>, half_w: f32) -> f32 {
    let p1 = a.xy;
    let d = a.zw - p1;
    let len = length(d);
    let dir = select(vec2<f32>(1.0, 0.0), d / max(len, 1e-6), len > 1e-6);
    let rel = p - p1;
    let along = dot(rel, dir);
    let across = dot(rel, vec2<f32>(-dir.y, dir.x));
    return sd_box(along, across, len, half_w);
}

fn dist_segment(p: vec2<f32>, a: vec4<f32>) -> f32 {
    let p1 = a.xy;
    let d = a.zw - p1;
    let len2 = dot(d, d);
    let t = select(0.0, clamp(dot(p - p1, d) / max(len2, 1e-8), 0.0, 1.0), len2 > 1e-8);
    return length(p - (p1 + d * t));
}

// 半径 r の線形な円を間隔 r で線に沿って重ねた積分。中心が 1、外側が 0。
fn soft_profile(dist: f32, radius: f32) -> f32 {
    if (dist >= radius) {
        return 0.0;
    }
    let r = max(radius, 1e-4);
    let d = clamp(dist, 0.0, r);
    let x0 = sqrt(max(r * r - d * d, 0.0));
    var radial = x0;
    if (d > 1e-3) {
        radial = x0 - (d * d / r) * log((r + x0) / d);
    }
    return clamp(radial / r, 0.0, 1.0);
}

fn wrap360(d: f32) -> f32 {
    let w = d - 360.0 * floor(d / 360.0);
    return select(w + 360.0, w, w >= 0.0);
}

fn span_of(start: f32, end: f32) -> f32 {
    if (abs(end - start) >= 360.0) {
        return 360.0;
    }
    return wrap360(end - start);
}

@vertex
fn vs_band(v: VsIn) -> VsOut {
    let inner = max(min(v.a.z, v.a.w), 0.0);
    let outer = max(v.a.z, v.a.w);
    let band = u32(v.corner.y) / 2u;
    let edge = band + u32(v.corner.y) % 2u;
    let outside = edge == 3u;
    var info = v.info;
    info.y = 0u;
    let pixel = px();
    var stage: vec2<f32>;
    if (v.info.x == KIND_ARC) {
        // 細い線は1画素まで広げてから境界をぼかす。
        let hole = max(inner - pixel, 0.0);
        let step = PI / 8.0;
        let angle = step * f32(u32(v.corner.x) % 16u);
        var radius = select(hole, (outer + pixel) / cos(step * 0.5), outside);
        let core = (inner + pixel) / cos(step * 0.5);
        if (v.b.z <= 0.0 && core < outer - pixel) {
            if (edge == 1u) { radius = core; }
            if (edge == 2u) { radius = outer - pixel; }
            info.y = u32(band == 1u);
        }
        stage = v.a.xy + vec2<f32>(sin(angle), cos(angle)) * radius;
    } else {
        let kind = u32(round(v.b.y));
        let i = select(0u, u32(v.corner.x), u32(v.corner.x) < shape_count(kind));
        let p = shape_pt(kind, i);
        // 矢印の原点は頂点なので、内側の点を中心にして余白を取る。
        let center = select(vec2<f32>(0.0), vec2<f32>(1.5, 0.0), kind == 4u);
        let pad = select(2.0, 3.0, kind == 4u) * pixel;
        let hole = select(inner, 0.0, v.b.w != 0.0);
        let scale = select(hole, outer, outside);
        var extent = select(max(hole - pad, 0.0), outer + pad, outside);
        if (kind < 4u && v.b.z <= 0.0 && v.b.w == 0.0 && hole + pad < outer - pad) {
            if (edge == 1u) { extent = hole + pad; }
            if (edge == 2u) { extent = outer - pad; }
            info.y = u32(band == 1u);
        }
        stage = shape_world(center * scale + (p - center) * extent, v.a.xy, v.b.x, 1.0);
    }
    let clip = vec4<f32>(stage.x / STAGE_HALF_W, stage.y / STAGE_HALF_H, 0.0, 1.0);
    return VsOut(clip, stage, v.corner, v.a, v.b, v.c, info);
}

fn sd_arc(p: vec2<f32>, inner: f32, outer: f32, start: f32, end: f32, inside: bool) -> f32 {
    var inn = max(inner, 0.0);
    var outr = max(outer, 0.0);
    if (inn > outr) {
        let tmp = inn;
        inn = outr;
        outr = tmp;
    }
    let r = length(p);
    var radial = r - outr;
    if (inn > 1e-4) {
        radial = max(inn - r, r - outr);
    }
    let span = span_of(start, end);
    if (inside || span >= 359.999) {
        return radial;
    }
    var ang = degrees(atan2(p.x, p.y));
    if (ang < 0.0) {
        ang = ang + 360.0;
    }
    let start_n = wrap360(start);
    let delta = wrap360(ang - start_n);
    let half_span = span * 0.5;
    let wedge = radians(abs(delta - half_span) - half_span) * r;
    return max(radial, wedge);
}

// 対称軸で折り返すと、最短距離を測る辺は上の頂点から右下への1本になる。
fn sd_symmetric(p: vec2<f32>, kind: u32) -> f32 {
    var q = abs(p);
    var normal = vec2<f32>(0.8660254, -0.5);
    if (kind == 2u) {
        q = vec2<f32>(min(q.x, q.y), max(q.x, q.y));
        normal = vec2<f32>(0.92387953, -0.38268343);
    }
    q = abs(q - 2.0 * max(dot(q, normal), 0.0) * normal);
    let edge = shape_pt(kind, 1u) - vec2<f32>(0.0, -1.0);
    let w = vec2<f32>(q.x, 1.0 - q.y);
    let d = length(w - edge * clamp(dot(w, edge) / dot(edge, edge), 0.0, 1.0));
    return select(d, -d, edge.x * w.y > edge.y * w.x);
}

fn sd_polygon(p: vec2<f32>, kind: u32) -> f32 {
    if (kind == 0u) { return sd_box(p.x + 1.0, p.y, 2.0, 1.0); }
    if (kind >= 1u && kind <= 3u) { return sd_symmetric(p, kind); }
    // 矢印は上下対称なので、上半分の2辺だけを調べる。
    let q = vec2<f32>(p.x, -abs(p.y));
    let a = shape_pt(4u, 1u);
    let b = shape_pt(4u, 2u);
    let d = min(dist_segment(q, vec4<f32>(0.0, 0.0, a)), dist_segment(q, vec4<f32>(a, b)));
    let e = b - a;
    let w = q - a;
    let inside = a.x * q.y > a.y * q.x && e.x * w.y > e.y * w.x;
    return select(d, -d, inside);
}

// 図形を回す前の座標。中心が原点、x は右、y は下。
fn local_of(stage: vec2<f32>, center: vec2<f32>, direction: f32) -> vec2<f32> {
    let p = rotate_cw(stage - center, 90.0 - direction);
    return vec2<f32>(p.x, -p.y);
}

// 斜め 45 度の縞の濃さ。周期が 0 なら全部塗る。
fn stripes(p: vec2<f32>, period: f32, pixel: f32) -> f32 {
    if (period <= 0.0) {
        return 1.0;
    }
    let d = (p.x + p.y) * 0.70710678 / period;
    return aa((abs(fract(d + 0.25) - 0.5) - 0.25) * period, pixel);
}

fn sd_shape(stage: vec2<f32>, a: vec4<f32>, b: vec4<f32>) -> f32 {
    var inn = max(a.z, 0.0);
    var outr = max(a.w, 0.0);
    if (inn > outr) {
        let tmp = inn;
        inn = outr;
        outr = tmp;
    }
    if (outr <= 1e-4) {
        return 1e9;
    }
    let p = local_of(stage, a.xy, b.x);
    let kind = u32(round(b.y));
    let outer = sd_polygon(p / outr, kind) * outr;
    if (inn <= 1e-4) {
        return outer;
    }
    let q = rotate_cw(p, b.w);
    let inner = sd_polygon(q / inn, kind) * inn;
    return max(outer, -inner);
}

fn aa(sd: f32, pixel: f32) -> f32 {
    return clamp(0.5 - sd / max(pixel, 1e-4), 0.0, 1.0);
}

fn premul(rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    let a = clamp(alpha, 0.0, 1.0);
    return vec4<f32>(rgb * a, a);
}

fn sample_atlas(uv: vec2<f32>, item: AtlasItem) -> vec4<f32> {
    let wh = vec2<f32>(item.place.yz);
    // 隣の絵が混ざらないよう、端の画素の中心より外は読まない。
    let texel = clamp(uv * wh, vec2<f32>(0.5), wh - vec2<f32>(0.5));
    let suv = (item.origin.xy + texel) / item.origin.zw;
    return textureSampleLevel(atlas_tex, atlas_samp, suv, i32(item.place.x), 0.0);
}

fn is_set(v: f32) -> bool {
    return v != 0.0 && v == v;
}

fn convert_rgb_to_hsv(rgb: vec3<f32>) -> vec3<f32> {
    let hue_offsets = vec4<f32>(0.0, -1.0 / 3.0, 2.0 / 3.0, -1.0);
    let temp1 = select(
        vec4<f32>(rgb.gb, hue_offsets.xy),
        vec4<f32>(rgb.bg, hue_offsets.wz),
        rgb.b > rgb.g,
    );
    let temp2 = select(
        vec4<f32>(temp1.xyw, rgb.r),
        vec4<f32>(rgb.r, temp1.yzx),
        rgb.r > temp1.x,
    );
    let m = min(temp2.y, temp2.w);
    let chroma = temp2.x - m;
    return vec3<f32>(
        abs(temp2.z + (temp2.w - temp2.y) / (6.0 * chroma + EPSILON)),
        chroma / (temp2.x + EPSILON),
        temp2.x,
    );
}

fn convert_hue_to_rgb(hue: f32) -> vec3<f32> {
    let r = abs(hue * 6.0 - 3.0) - 1.0;
    let g = 2.0 - abs(hue * 6.0 - 2.0);
    let b = 2.0 - abs(hue * 6.0 - 4.0);
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn convert_hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    let rgb = convert_hue_to_rgb(hsv.x);
    let c = hsv.z * hsv.y;
    return rgb * c + vec3<f32>(hsv.z - c);
}

fn distort_uv(uv_in: vec2<f32>, b: vec4<f32>, c: vec4<f32>, skin: vec2<f32>) -> vec2<f32> {
    var uv = uv_in;
    if (is_set(c.x)) {
        let mosaic = clamp(floor((abs(c.x) + 10.0) / 10.0 + 0.5), 1.0, 512.0);
        uv = fract(mosaic * uv);
    }
    if (is_set(b.w)) {
        let pixelate = abs(b.w) / 10.0;
        if (pixelate > 1e-4 && skin.x > 0.0 && skin.y > 0.0) {
            let texel = skin / pixelate;
            uv = (floor(uv * texel) + vec2<f32>(0.5)) / texel;
        }
    }
    if (is_set(b.z)) {
        let whirl = -b.z * PI / 180.0;
        let offset = uv - vec2<f32>(0.5);
        let mag = length(offset);
        let factor = max(1.0 - (mag / 0.5), 0.0);
        let angle = whirl * factor * factor;
        let sn = sin(angle);
        let cs = cos(angle);
        uv = mat2x2<f32>(cs, -sn, sn, cs) * offset + vec2<f32>(0.5);
    }
    if (is_set(b.y)) {
        let fisheye = max((b.y + 100.0) / 100.0, 0.0);
        let v = (uv - vec2<f32>(0.5)) / vec2<f32>(0.5);
        let len = length(v);
        if (len > 0.0) {
            let r = pow(min(len, 1.0), fisheye) * max(1.0, len);
            let unit = v / len;
            uv = vec2<f32>(0.5) + r * unit * vec2<f32>(0.5);
        }
    }
    return uv;
}

fn apply_color(color_in: vec4<f32>, raw_color: f32, raw_brightness: f32) -> vec4<f32> {
    var color = color_in;
    let do_color = is_set(raw_color);
    let do_bright = is_set(raw_brightness);
    if (!do_color && !do_bright) {
        return color;
    }
    var rgb = clamp(color.rgb / (color.a + EPSILON), vec3<f32>(0.0), vec3<f32>(1.0));
    if (do_color) {
        var hsv = convert_rgb_to_hsv(rgb);
        let min_lightness = 0.11 / 2.0;
        let min_saturation = 0.09;
        if (hsv.z < min_lightness) {
            hsv = vec3<f32>(0.0, 1.0, min_lightness);
        } else if (hsv.y < min_saturation) {
            hsv = vec3<f32>(0.0, min_saturation, hsv.z);
        }
        var hue = hsv.x + fract(raw_color / 200.0);
        hue = hue - floor(hue);
        if (hue < 0.0) {
            hue = hue + 1.0;
        }
        hsv.x = hue;
        rgb = convert_hsv_to_rgb(hsv);
    }
    if (do_bright) {
        let brightness = clamp(raw_brightness, -100.0, 100.0) / 100.0;
        rgb = clamp(rgb + vec3<f32>(brightness), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(rgb * (color.a + EPSILON), color.a);
}

@fragment
fn fs_main(input_data: VsOut) -> @location(0) vec4<f32> {
    let kind = input_data.info.x;
    if ((kind == KIND_SHAPE || kind == KIND_ARC) && input_data.info.y == 1u) {
        return premul(input_data.c.rgb, input_data.c.a);
    }
    if (kind == 6u) {
        let uv = clamp(input_data.uv, input_data.b.xy, input_data.b.zw);
        let tex = textureSampleLevel(atlas_tex, atlas_samp, uv, i32(input_data.info.y), 0.0);
        return select(tex, vec4<f32>(tex.a), input_data.info.z == 1u) * input_data.c;
    }
    let pixel = px();
    if (kind == KIND_COSTUME || kind == KIND_TINT) {
        let item = items[input_data.info.y];
        var uv = input_data.uv;
        if (kind == KIND_COSTUME && (is_set(input_data.b.y) || is_set(input_data.b.z) || is_set(input_data.b.w) || is_set(input_data.c.x))) {
            let skin = bitcast<vec2<f32>>(input_data.info.zw);
            uv = distort_uv(uv, input_data.b, input_data.c, skin);
        }
        var color: vec4<f32>;
        if ((item.place.w & 0x80000000u) != 0u) {
            color = sample_atlas(item.crop.xy + uv * item.crop.zw, item);
        } else if (item.place.w != 0u) {
            let p = item.crop.xy + clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * item.crop.zw;
            let cell = clamp(floor(p), vec2<f32>(0.0), item.origin.xy - vec2<f32>(1.0));
            let index = input_data.info.y + 1u + u32(cell.y) * item.place.w + u32(cell.x);
            let local_uv = ((p - cell) * 336.0 + vec2<f32>(1.0)) / 338.0;
            color = sample_atlas(local_uv, items[index]);
        } else {
            color = sample_atlas(uv, item);
        }
        if (kind == KIND_TINT) {
            let a = color.a * input_data.c.a;
            return premul(input_data.c.rgb, a);
        }
        if (is_set(input_data.b.x) || is_set(input_data.c.y)) {
            color = apply_color(color, input_data.b.x, input_data.c.y);
        }
        if (is_set(input_data.c.z)) {
            color = color * (1.0 - clamp(input_data.c.z, 0.0, 100.0) / 100.0);
        }
        return color;
    }
    if (kind == KIND_SHAPE) {
        let cover = aa(sd_shape(input_data.stage, input_data.a, input_data.b), pixel)
            * stripes(local_of(input_data.stage, input_data.a.xy, input_data.b.x), input_data.b.z, pixel);
        return premul(input_data.c.rgb, input_data.c.a * cover);
    }
    return line_or_arc(input_data);
}

@fragment
fn fs_tint(v: VsOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(atlas_tex, atlas_samp, v.uv, i32(v.info.y), 0.0).a * v.c;
}

@fragment
fn fs_line_arc(input_data: VsOut) -> @location(0) vec4<f32> {
    return line_or_arc(input_data);
}

fn line_or_arc(input_data: VsOut) -> vec4<f32> {
    let kind = input_data.info.x;
    let pixel = px();
    if (kind == KIND_LINE) {
        let width = abs(input_data.b.x);
        let half_span = max(width, pixel) * 0.5;
        let cover = aa(sd_line(input_data.stage, input_data.a, half_span), pixel) * min(width / pixel, 1.0);
        return premul(input_data.c.rgb, input_data.c.a * cover);
    }
    if (kind == KIND_SOFT) {
        let radius = select(abs(input_data.b.x) * 0.5, abs(input_data.b.y), abs(input_data.b.y) > 0.0);
        let draw_r = max(radius, pixel);
        let cover = 0.06 * soft_profile(dist_segment(input_data.stage, input_data.a), draw_r) * min(radius / pixel, 1.0);
        return premul(input_data.c.rgb, input_data.c.a * cover);
    }
    if (kind == KIND_ARC) {
        var inn = max(input_data.a.z, 0.0);
        var outr = max(input_data.a.w, 0.0);
        if (inn > outr) {
            let tmp = inn;
            inn = outr;
            outr = tmp;
        }
        let p = input_data.stage - input_data.a.xy;
        let span = span_of(input_data.b.x, input_data.b.y);
        var inside = false;
        if (span < 359.999 && max(abs(input_data.b.x), abs(input_data.b.y)) < 3600.0) {
            let sides = vec2<f32>(dot(p, bitcast<vec2<f32>>(input_data.info.zw)), -dot(p, input_data.uv));
            let side = select(max(sides.x, sides.y), min(sides.x, sides.y), span <= 180.0);
            // 半直線までの距離が十分に大きいところでは角度による濃さが変わらない。
            let margin = pixel + outr * 0.0001;
            if (side < -margin) { return vec4<f32>(0.0); }
            inside = side > margin;
        }
        let thick = outr - inn;
        let mid = (outr + inn) * 0.5;
        let thick_draw = max(thick, pixel);
        let inn_d = max(mid - thick_draw * 0.5, 0.0);
        let out_d = mid + thick_draw * 0.5;
        let sd = sd_arc(p, inn_d, out_d, input_data.b.x, input_data.b.y, inside);
        let cover = aa(sd, pixel) * min(thick / max(pixel, 1e-4), 1.0)
            * stripes(local_of(input_data.stage, input_data.a.xy, input_data.b.w), input_data.b.z, pixel);
        return premul(input_data.c.rgb, input_data.c.a * cover);
    }
    return vec4<f32>(0.0);
}

struct ImageOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) limits: vec4<f32>,
    @location(2) @interpolate(flat) layer: u32,
    @location(3) @interpolate(flat) alpha: f32,
    @location(4) @interpolate(flat) brightness: f32,
}

fn clip_corner(uv: vec2<f32>, a: vec4<f32>, item: AtlasItem) -> vec4<f32> {
    let stage = costume_corner(uv, a, item);
    return vec4<f32>(stage.x / STAGE_HALF_W, stage.y / STAGE_HALF_H, 0.0, 1.0);
}

@vertex
fn vs_image(v: VsIn) -> ImageOut {
    let item = items[v.info.y];
    let uv = mix(v.b.xy, v.b.zw, v.corner);
    let wh = vec2<f32>(item.place.yz);
    var o: ImageOut;
    o.clip = clip_corner(uv, v.a, item);
    o.uv = (item.origin.xy + uv * wh) / item.origin.zw;
    o.limits = vec4<f32>((item.origin.xy + 0.5) / item.origin.zw,
        (item.origin.xy + wh - 0.5) / item.origin.zw);
    o.layer = item.place.x;
    o.brightness = clamp(v.c.y, -100.0, 100.0) / 100.0;
    o.alpha = 1.0 - clamp(v.c.z * 0.01, 0.0, 1.0);
    return o;
}

@fragment
fn fs_image(v: ImageOut) -> @location(0) vec4<f32> {
    let uv = clamp(v.uv, v.limits.xy, v.limits.zw);
    return textureSampleLevel(atlas_tex, atlas_samp, uv, i32(v.layer), 0.0) * v.alpha;
}

struct SolidOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
}

@vertex
fn vs_solid(v: VsIn) -> SolidOut {
    let uv = mix(v.b.xy, v.b.zw, v.corner);
    return SolidOut(clip_corner(uv, v.a, items[v.info.y]), v.c);
}

@fragment
fn fs_solid(v: SolidOut) -> @location(0) vec4<f32> {
    return v.color;
}

struct FishOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) crop: vec4<f32>,
    @location(2) @interpolate(flat) origin: vec4<f32>,
    @location(3) @interpolate(flat) place: vec3<u32>,
    @location(4) @interpolate(flat) effect: vec4<f32>,
    @location(5) @interpolate(flat) core: vec4<f32>,
}

@vertex
fn vs_fish(v: VsIn) -> FishOut {
    let item = items[v.info.y];
    var o: FishOut;
    o.uv = v.corner;
    if (v.c.w > 0.0) {
        let edge = select(v.b.zw, v.c.xy, v.corner.x > 0.0);
        let point = select(normalize(edge) * v.c.w, edge, v.corner.y > 0.0);
        o.uv = point * 0.5 + 0.5;
    }
    o.clip = clip_corner(o.uv, v.a, item);
    o.crop = select(vec4<f32>(0.0, 0.0, 1.0, 1.0), item.crop, (item.place.w & 0x80000000u) != 0u);
    o.origin = item.origin;
    o.place = item.place.xyz;
    o.effect = vec4<f32>(max((v.b.y + 100.0) / 100.0, 0.0), 1.0 - clamp(v.c.z, 0.0, 100.0) / 100.0, v.b.x, bitcast<f32>(v.info.w));
    o.core = unpack4x8unorm(v.info.z) * o.effect.y;
    return o;
}

@fragment
fn fs_fish(v: FishOut) -> @location(0) vec4<f32> {
    let d = (v.uv - 0.5) * 2.0;
    let r2 = dot(d, d);
    if (r2 > v.effect.w) { return vec4<f32>(0.0); }
    if (r2 < v.effect.z) { return v.core; }
    var uv = v.uv;
    if (r2 > 0.0 && r2 < 1.0) {
        let r = sqrt(r2);
        uv = vec2<f32>(0.5) + pow(r, v.effect.x) * (d / r) * 0.5;
    }
    var item: AtlasItem;
    item.place = vec4<u32>(v.place, 0u);
    item.origin = v.origin;
    return sample_atlas(v.crop.xy + uv * v.crop.zw, item) * v.effect.y;
}

fn bright(v: ImageOut, uv: vec2<f32>) -> vec4<f32> {
    let tex = textureSampleLevel(atlas_tex, atlas_samp, uv, i32(v.layer), 0.0);
    // 乗算済みなので明るさの増分と上限にもアルファを掛ける。
    let limit = tex.a + EPSILON;
    let rgb = clamp(tex.rgb + v.brightness * limit, vec3<f32>(0.0), vec3<f32>(limit));
    return vec4<f32>(rgb, tex.a) * v.alpha;
}

@fragment
fn fs_bright(v: ImageOut) -> @location(0) vec4<f32> {
    return bright(v, clamp(v.uv, v.limits.xy, v.limits.zw));
}

@fragment
fn fs_direct_bright(v: ImageOut) -> @location(0) vec4<f32> {
    return bright(v, v.uv);
}

@fragment
fn fs_direct(v: ImageOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(atlas_tex, atlas_samp, v.uv, i32(v.layer), 0.0) * v.alpha;
}
