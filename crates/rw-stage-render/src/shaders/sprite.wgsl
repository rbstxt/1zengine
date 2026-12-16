// Exact WGSL port of TurboWarp scratch-render sprite.vert & sprite.frag
// Reference:
// - scratch-render src/shaders/sprite.vert:1-82
// - scratch-render src/shaders/sprite.frag:1-249
// - scratch-render src/ShaderManager.js:103-200
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

// Effect bitmasks (scratch-render src/ShaderManager.js:103-157)
const EFFECT_COLOR: u32      = 1u << 0u; // ShaderManager.js:107
const EFFECT_FISHEYE: u32    = 1u << 1u; // ShaderManager.js:114
const EFFECT_WHIRL: u32      = 1u << 2u; // ShaderManager.js:121
const EFFECT_PIXELATE: u32   = 1u << 3u; // ShaderManager.js:128
const EFFECT_MOSAIC: u32     = 1u << 4u; // ShaderManager.js:135
const EFFECT_BRIGHTNESS: u32 = 1u << 5u; // ShaderManager.js:146
const EFFECT_GHOST: u32      = 1u << 6u; // ShaderManager.js:153

// Draw modes (scratch-render src/ShaderManager.js:170-200)
const DRAW_MODE_DEFAULT: u32        = 0u; // ShaderManager.js:174
const DRAW_MODE_STRAIGHT_ALPHA: u32 = 1u; // ShaderManager.js:179
const DRAW_MODE_SILHOUETTE: u32     = 2u; // ShaderManager.js:184
const DRAW_MODE_COLOR_MASK: u32     = 3u; // ShaderManager.js:189

// Add this to divisors to prevent division by 0, which results in NaNs propagating through calculations.
// scratch-render src/shaders/sprite.vert:16, sprite.frag:54
const EPSILON: f32 = 1e-3;

// scratch-render src/shaders/sprite.frag:114
const K_CENTER: vec2<f32> = vec2<f32>(0.5, 0.5);

// scratch-render src/shaders/sprite.vert:38
const SQRT_2: f32 = 1.4142135623730951;

struct SpriteUniforms {
    u_projection_matrix: mat4x4<f32>,
    u_model_matrix: mat4x4<f32>,
    u_silhouette_color: vec4<f32>,
    // xyz = u_colorMask, w = u_colorMaskTolerance (sprite.frag:15-16)
    u_color_mask_and_tol: vec4<f32>,
    // u_backgroundColor (sprite.frag:43)
    u_background_color: vec4<f32>,
    // xy = u_skinSize (sprite.frag:27), zw = u_stageSize (sprite.vert:4)
    u_skin_and_stage_size: vec4<f32>,
    // x = u_color, y = u_fisheye, z = u_whirl, w = u_pixelate
    u_effects_a: vec4<f32>,
    // x = u_mosaic, y = u_brightness, z = u_ghost, w = unused
    u_effects_b: vec4<f32>,
    // x = draw_mode, y = effect_bits, z = unused, w = unused
    u_flags: vec4<u32>,
    // Quad corner `(-0.5, -0.5)` in framebuffer pixels (xy) and the offset to the
    // `(0.5, -0.5)` corner (zw) -- `RenderWebGL.js:2006-2024`.
    u_quad_a: vec4<f32>,
    // Offset from that corner to `(-0.5, 0.5)` (xy) and the corner area (z).
    u_quad_b: vec4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: SpriteUniforms;
@group(1) @binding(0) var u_skin: texture_2d<f32>;
@group(1) @binding(1) var u_sampler: sampler;

// -----------------------------------------------------------------------------
// Branchless RGB <-> HSV conversions
// scratch-render src/shaders/sprite.frag:57-111
// -----------------------------------------------------------------------------

fn convert_rgb_to_hsv(rgb: vec3<f32>) -> vec3<f32> {
    // scratch-render src/shaders/sprite.frag:71
    let hue_offsets = vec4<f32>(0.0, -1.0 / 3.0, 2.0 / 3.0, -1.0);

    // scratch-render src/shaders/sprite.frag:76
    let temp1 = select(
        vec4<f32>(rgb.gb, hue_offsets.xy),
        vec4<f32>(rgb.bg, hue_offsets.wz),
        rgb.b > rgb.g,
    );

    // scratch-render src/shaders/sprite.frag:81
    let temp2 = select(
        vec4<f32>(temp1.xyw, rgb.r),
        vec4<f32>(rgb.r, temp1.yzx),
        rgb.r > temp1.x,
    );

    // scratch-render src/shaders/sprite.frag:84-95
    let m = min(temp2.y, temp2.w);
    let chroma = temp2.x - m;
    let value = temp2.x;

    return vec3<f32>(
        abs(temp2.z + (temp2.w - temp2.y) / (6.0 * chroma + EPSILON)),
        chroma / (temp2.x + EPSILON),
        value,
    );
}

fn convert_hue_to_rgb(hue: f32) -> vec3<f32> {
    // scratch-render src/shaders/sprite.frag:98-104
    let r = abs(hue * 6.0 - 3.0) - 1.0;
    let g = 2.0 - abs(hue * 6.0 - 2.0);
    let b = 2.0 - abs(hue * 6.0 - 4.0);
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn convert_hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    // scratch-render src/shaders/sprite.frag:106-111
    let rgb = convert_hue_to_rgb(hsv.x);
    let c = hsv.z * hsv.y;
    return rgb * c + vec3<f32>(hsv.z - c);
}

// -----------------------------------------------------------------------------
// Sprite vertex & fragment entry points
// Supports DRAW_MODE_default, DRAW_MODE_straightAlpha, DRAW_MODE_silhouette,
// DRAW_MODE_colorMask and all 7 Scratch graphic effects in exact order.
// -----------------------------------------------------------------------------

struct SpriteVertexInput {
    @location(0) a_position: vec2<f32>,
    @location(1) a_tex_coord: vec2<f32>,
};

struct SpriteVertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) v_tex_coord: vec2<f32>,
};

struct SpriteFragmentInput {
    @builtin(position) position: vec4<f32>,
    @location(0) v_tex_coord: vec2<f32>,
};

@vertex
fn vs_sprite(in: SpriteVertexInput) -> SpriteVertexOutput {
    var out: SpriteVertexOutput;
    // scratch-render src/shaders/sprite.vert:79-80
    out.clip_position = uniforms.u_projection_matrix * uniforms.u_model_matrix * vec4<f32>(in.a_position, 0.0, 1.0);
    out.v_tex_coord = in.a_tex_coord;
    return out;
}

@fragment
fn fs_sprite(in: SpriteFragmentInput) -> @location(0) vec4<f32> {
    let draw_mode = uniforms.u_flags.x;
    var effect_bits = uniforms.u_flags.y;

    // Silhouette mode is unaffected by color & brightness (ShaderManager.js:34-37)
    if (draw_mode == DRAW_MODE_SILHOUETTE) {
        effect_bits = effect_bits & ~(EFFECT_COLOR | EFFECT_BRIGHTNESS);
    }

    // scratch-render src/shaders/sprite.frag:119
    //
    // WebGL interpolates the vertex shader's `v_texCoord` across the quad. For the affine quad
    // `RenderWebGL._createGeometry` builds that is the linear function of the framebuffer
    // position pinned down by the corners, so solve it here from the corner uniforms instead of
    // sampling the hardware interpolant: the interpolant is up to an ulp off, and the
    // `fract(u_mosaic * texcoord0)` tie below sits exactly on every mosaic block seam, which
    // would move that seam by a pixel.
    let quad_rel = in.position.xy - uniforms.u_quad_a.xy;
    let quad_edge_x = uniforms.u_quad_a.zw;
    let quad_edge_y = uniforms.u_quad_b.xy;
    let quad_det = select(uniforms.u_quad_b.z, 1.0, uniforms.u_quad_b.z == 0.0);
    let quad_a = ((quad_rel.x * quad_edge_y.y) - (quad_edge_y.x * quad_rel.y)) / quad_det;
    let quad_b = ((quad_edge_x.x * quad_rel.y) - (quad_edge_x.y * quad_rel.x)) / quad_det;
    var texcoord0 = vec2<f32>(1.0 - quad_a, quad_b);

    // 1. Mosaic (scratch-render src/shaders/sprite.frag:121-123)
    if ((effect_bits & EFFECT_MOSAIC) != 0u) {
        let u_mosaic = uniforms.u_effects_b.x;
        texcoord0 = fract(u_mosaic * texcoord0);
    }

    // 2. Pixelate (scratch-render src/shaders/sprite.frag:125-131)
    if ((effect_bits & EFFECT_PIXELATE) != 0u) {
        let u_pixelate = uniforms.u_effects_a.w;
        let u_skin_size = uniforms.u_skin_and_stage_size.xy;
        let pixel_texel_size = u_skin_size / u_pixelate;
        texcoord0 = (floor(texcoord0 * pixel_texel_size) + K_CENTER) / pixel_texel_size;
    }

    // 3. Whirl (scratch-render src/shaders/sprite.frag:133-149)
    if ((effect_bits & EFFECT_WHIRL) != 0u) {
        let k_radius: f32 = 0.5;
        let u_whirl = uniforms.u_effects_a.z;
        let offset = texcoord0 - K_CENTER;
        let offset_magnitude = length(offset);
        let whirl_factor = max(1.0 - (offset_magnitude / k_radius), 0.0);
        let whirl_actual = u_whirl * whirl_factor * whirl_factor;
        let sin_whirl = sin(whirl_actual);
        let cos_whirl = cos(whirl_actual);
        // Column-major mat2 matching GLSL sprite.frag:142-145
        let rotation_matrix = mat2x2<f32>(
            cos_whirl, -sin_whirl,
            sin_whirl, cos_whirl,
        );
        texcoord0 = rotation_matrix * offset + K_CENTER;
    }

    // 4. Fisheye (scratch-render src/shaders/sprite.frag:151-160)
    if ((effect_bits & EFFECT_FISHEYE) != 0u) {
        let u_fisheye = uniforms.u_effects_a.y;
        let v = (texcoord0 - K_CENTER) / K_CENTER;
        let vec_length = length(v);
        let r = pow(min(vec_length, 1.0), u_fisheye) * max(1.0, vec_length);
        let unit = select(vec2<f32>(0.0, 0.0), v / vec_length, vec_length > 0.0);
        texcoord0 = K_CENTER + r * unit * K_CENTER;
    }

    // Sample premultiplied RGBA texture (scratch-render src/shaders/sprite.frag:162)
    var frag_color = textureSample(u_skin, u_sampler, texcoord0);

    // 5. Color & 6. Brightness (scratch-render src/shaders/sprite.frag:164-194)
    let enable_color = (effect_bits & EFFECT_COLOR) != 0u;
    let enable_brightness = (effect_bits & EFFECT_BRIGHTNESS) != 0u;
    if (enable_color || enable_brightness) {
        // Un-premultiply with epsilon guard (sprite.frag:167)
        var rgb = clamp(frag_color.rgb / (frag_color.a + EPSILON), vec3<f32>(0.0), vec3<f32>(1.0));

        if (enable_color) {
            let u_color = uniforms.u_effects_a.x;
            var hsv = convert_rgb_to_hsv(rgb);

            // Force grayscale values to be slightly saturated (sprite.frag:175-178)
            let min_lightness: f32 = 0.11 / 2.0;
            let min_saturation: f32 = 0.09;
            if (hsv.z < min_lightness) {
                hsv = vec3<f32>(0.0, 1.0, min_lightness);
            } else if (hsv.y < min_saturation) {
                hsv = vec3<f32>(0.0, min_saturation, hsv.z);
            }

            // GLSL mod(x, 1.0) = x - floor(x) (sprite.frag:180-181)
            var hue = hsv.x + u_color;
            hue = hue - floor(hue);
            if (hue < 0.0) {
                hue = hue + 1.0;
            }
            hsv.x = hue;

            rgb = convert_hsv_to_rgb(hsv);
        }

        if (enable_brightness) {
            let u_brightness = uniforms.u_effects_b.y;
            // scratch-render src/shaders/sprite.frag:188
            rgb = clamp(rgb + vec3<f32>(u_brightness), vec3<f32>(0.0), vec3<f32>(1.0));
        }

        // Re-premultiply color values (sprite.frag:192)
        frag_color = vec4<f32>(rgb * (frag_color.a + EPSILON), frag_color.a);
    }

    // 7. Ghost (scratch-render src/shaders/sprite.frag:196-198)
    if ((effect_bits & EFFECT_GHOST) != 0u) {
        let u_ghost = uniforms.u_effects_b.z;
        frag_color = frag_color * u_ghost;
    }

    // Draw mode post-processing (scratch-render src/shaders/sprite.frag:200-222)
    if (draw_mode == DRAW_MODE_SILHOUETTE) {
        // Discard fully transparent pixels for stencil test (sprite.frag:202-206)
        if (frag_color.a == 0.0) {
            discard;
        }
        frag_color = uniforms.u_silhouette_color;
    } else if (draw_mode == DRAW_MODE_COLOR_MASK) {
        // scratch-render src/shaders/sprite.frag:210-215
        let mask_distance = abs(frag_color.rgb - uniforms.u_color_mask_and_tol.xyz);
        let tol = uniforms.u_color_mask_and_tol.w;
        if (any(mask_distance > vec3<f32>(tol))) {
            discard;
        }
    }

    if (draw_mode == DRAW_MODE_STRAIGHT_ALPHA) {
        // Un-premultiply alpha (sprite.frag:221)
        frag_color = vec4<f32>(frag_color.rgb / (frag_color.a + EPSILON), frag_color.a);
    }

    return frag_color;
}

// -----------------------------------------------------------------------------
// Pen line vertex & fragment entry points (DRAW_MODE_line)
// scratch-render src/shaders/sprite.vert:30-75, sprite.frag:226-244
// -----------------------------------------------------------------------------

struct LineVertexInput {
    @location(0) a_position: vec2<f32>,
    @location(1) a_line_color: vec4<f32>,
    @location(2) a_line_thickness_and_length: vec2<f32>,
    @location(3) a_pen_points: vec4<f32>,
};

struct LineVertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) v_tex_coord: vec2<f32>,
    @location(1) v_line_color: vec4<f32>,
    @location(2) v_line_thickness: f32,
    @location(3) v_line_length: f32,
};

@vertex
fn vs_line(in: LineVertexInput) -> LineVertexOutput {
    var out: LineVertexOutput;
    let u_stage_size = uniforms.u_skin_and_stage_size.zw;

    // scratch-render src/shaders/sprite.vert:37-44
    var position = in.a_position;
    let expanded_radius = (in.a_line_thickness_and_length.x * 0.5) + SQRT_2;

    let tx = mix(0.0, in.a_line_thickness_and_length.y + (expanded_radius * 2.0), in.a_position.x) - expanded_radius;
    let ty = ((in.a_position.y - 0.5) * expanded_radius) + 0.5;
    out.v_tex_coord = vec2<f32>(tx, ty);

    // scratch-render src/shaders/sprite.vert:46-50
    position.x = position.x * (in.a_line_thickness_and_length.y + (2.0 * expanded_radius));
    position.y = position.y * (2.0 * expanded_radius);
    position = position - vec2<f32>(expanded_radius);

    // scratch-render src/shaders/sprite.vert:53-63
    var point_diff = in.a_pen_points.zw;
    if (abs(point_diff.x) < EPSILON && abs(point_diff.y) < EPSILON) {
        point_diff.x = EPSILON;
    }
    let normalized = point_diff / max(in.a_line_thickness_and_length.y, EPSILON);
    position = mat2x2<f32>(normalized.x, normalized.y, -normalized.y, normalized.x) * position;

    // scratch-render src/shaders/sprite.vert:66-70
    position = position + in.a_pen_points.xy;
    position = position * (2.0 / u_stage_size);
    out.clip_position = vec4<f32>(position, 0.0, 1.0);

    out.v_line_color = in.a_line_color;
    out.v_line_thickness = in.a_line_thickness_and_length.x;
    out.v_line_length = in.a_line_thickness_and_length.y;
    return out;
}

@fragment
fn fs_line(in: LineVertexOutput) -> @location(0) vec4<f32> {
    // Antialiased line with rounded caps (scratch-render src/shaders/sprite.frag:232-243)
    let d = ((in.v_tex_coord.x - clamp(in.v_tex_coord.x, 0.0, in.v_line_length)) * 0.5) + 0.5;
    var line = distance(vec2<f32>(0.5, 0.5), vec2<f32>(d, in.v_tex_coord.y)) * 2.0;
    line = line - ((in.v_line_thickness - 1.0) * 0.5);
    return in.v_line_color * clamp(1.0 - line, 0.0, 1.0);
}

// -----------------------------------------------------------------------------
// Background quad entry points (DRAW_MODE_background)
// scratch-render src/shaders/sprite.vert:76-77, sprite.frag:246-248
// -----------------------------------------------------------------------------

@vertex
fn vs_background(@location(0) a_position: vec2<f32>) -> @builtin(position) vec4<f32> {
    // scratch-render src/shaders/sprite.vert:77
    return vec4<f32>(a_position * 2.0, 0.0, 1.0);
}

@fragment
fn fs_background() -> @location(0) vec4<f32> {
    // scratch-render src/shaders/sprite.frag:247
    return uniforms.u_background_color;
}
