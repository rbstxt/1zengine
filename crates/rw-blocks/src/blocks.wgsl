struct View {
    size: vec2<f32>,
    pan: vec2<f32>,
    zoom: f32,
    srgb: u32,
    grid_spacing: f32,
    ppp: f32,
    grid_color: vec4<f32>,
    grid_center: vec2<f32>,
    grid_half_length: f32,
    snap_text: f32,
    grid_workspace: vec4<f32>,
    grid_flyout: vec4<f32>,
    solid_offset: vec2<f32>,
    pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

fn to_target_color(c: vec4<f32>) -> vec4<f32> {
    if (view.srgb & 1u) == 0u {
        return c;
    }
    let rgb = c.rgb / max(c.a, 0.0001);
    let linear = select(
        pow((rgb + 0.055) / 1.055, vec3<f32>(2.4)),
        rgb / 12.92,
        rgb <= vec3<f32>(0.04045)
    );
    return vec4<f32>(linear * c.a, c.a);
}

// ---------------------------------------------------------------------------
// 1. Solid block geometry (world coordinates -> viewport clip space)
// ---------------------------------------------------------------------------

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    // Block-body edge coverage terms:
    //   x: signed perpendicular distance from the block path in device pixels (positive outwards)
    //   y: stroke width in device pixels
    //   z: unused (0)
    //   w: 0 = plain solid, 1 = stroke, 2 = filled edge
    @location(1) aa: vec4<f32>,
}

@vertex fn vs_main(
    @location(0) position: vec2<f32>,
    @location(1) normal: vec2<f32>,
    @location(2) extrude: vec2<f32>,
    @location(3) color: vec4<f32>,
) -> VertexOutput {
    // Match scratch-blocks SVG `<g transform="translate(...) scale(zoom)">` with
    // `.blocklyPath { stroke-width: 1px; }` (scratch-blocks core/css.js:385,
    // core/workspace_svg.js:878-880): every stroke scales linearly with `zoom * ppp`, so the
    // stroke's device-pixel width is `extrude.x * px_per_wu`.
    //
    // Skia rasterizes the filled block path with analytic area coverage: a device pixel centre
    // `d` px from the path is covered by `clamp(0.5 - d / L, 0, 1)` of its area, where `L` is the
    // pixel's extent along the edge normal (1 for an axis-aligned edge, sqrt(2) at 45 degrees).
    // fs_main evaluates that for fills and filters the outline separately.
    let px_per_wu = max(view.zoom * view.ppp, 0.001);
    var world_pos = position;
    var aa = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    let n_len = length(normal);
    if n_len > 0.0001 {
        if extrude.x > -50.0 {
            // Stroke ring (geometry.rs `triangulate_stroke_ring`): `extrude.x` is the stroke width
            // with its sign selecting the ring side. The miter affects vertex position only.
            // Its projection onto either adjoining edge normal is one, so the offset itself
            // is the edge distance in pixels, including at a 90-degree join.
            let stroke_px = abs(extrude.x) * px_per_wu;
            let core = max(0.0, 0.5 * stroke_px - 0.5);
            let offset_px = sign(extrude.x) * core + extrude.y;
            world_pos = position + normal * (offset_px / px_per_wu);
            aa = vec4<f32>(offset_px, stroke_px, 0.0, 1.0);
        } else if extrude.x < -150.0 {
            // Fill fringe vertex (geometry.rs `AA_FILL_FRINGE`) `extrude.y` device pixels from the
            // block path.
            world_pos = position + normal * (extrude.y / px_per_wu);
            aa = vec4<f32>(extrude.y, 0.0, 0.0, 2.0);
        } else {
            // Filled block boundary (geometry.rs `AA_FILL_INSET`): pull the hard interior edge
            // `extrude.y` device pixels inside so it meets the analytic fill fringe without
            // overlapping it, instead of leaving the rasterizer's pixel-centre snap on the
            // boundary. `extrude.y` is capped below half the shape's on-screen thickness
            // (`geometry.rs fill_inset_px`) so a sub-pixel fill still has an interior.
            world_pos = position - normal * (max(extrude.y, 0.0) / px_per_wu);
        }
    }
    let xy = ((world_pos + view.solid_offset) * view.zoom + view.pan) / view.size;
    return VertexOutput(vec4<f32>(2.0 * xy.x - 1.0, 1.0 - 2.0 * xy.y, 0.0, 1.0), color, aa);
}

fn stroke_coverage(distance: f32, width: f32, gradient: vec2<f32>) -> f32 {
    let half_width = 0.5 * width;
    // Skia AAHairLinePathRenderer.cpp:135-145 and :830-834. The one-pixel ramp
    // carries the paint alpha for a hairline, and borders a solid core for wider strokes.
    let core = max(half_width - 0.5, 0.0);
    let ramp = min(width, 1.0) * clamp(1.0 + core - abs(distance), 0.0, 1.0);
    if width >= 1.0 || min(abs(gradient.x), abs(gradient.y)) > 0.001 {
        return ramp;
    }

    // Chromium also uses Skia's multisampled path tessellator. For axis-aligned edges,
    // the four Vulkan samples project to a regular quarter-pixel grid with the first
    // sample 1/8 px from the pixel edge (SwiftShader src/Pipeline/Constants.hpp:26-31).
    let edges = (vec2<f32>(-half_width, half_width) - distance + 0.375) * 4.0;
    let samples = clamp(ceil(edges), vec2<f32>(0.0), vec2<f32>(4.0));
    let sampled = 0.25 * (samples.y - samples.x);

    // Resolve a stroke contained in one pixel against the subpixel grid. Use the
    // hairline ramp where the band crosses a pixel edge or small shifts can flip a
    // sample. The weight repeats with the pixel grid, so it agrees on both sides.
    // 1/16 px is the legacy raster precision (SwiftShader src/Vulkan/VkConfig.hpp:101).
    let phase = abs(distance - round(distance));
    let inside = smoothstep(0.0, 0.03125, 0.5 - half_width - phase);
    let clearance = abs(edges - round(edges));
    let stable = smoothstep(0.125, 0.25, min(clearance.x, clearance.y));
    return mix(ramp, sampled, inside * stable);
}

fn edge_coverage(aa: vec4<f32>) -> f32 {
    // `aa.x` is the perpendicular distance to the block path in device pixels and the fill fringe
    // advances it by exactly one device pixel per device pixel crossed, so its screen-space
    // derivative *is* the pixel footprint's extent along the edge normal: 1 for an axis-aligned
    // edge, sqrt(2) at 45 degrees. `fwidth` keeps it correct whatever the miter length at the
    // edge's endpoints; taking it from the vertex normal made the ramp sqrt(2) px wide on the
    // 90-degree corners that bound every straight block edge.
    let gradient = vec2<f32>(dpdx(aa.x), dpdy(aa.x));
    let extent = max(abs(gradient.x) + abs(gradient.y), 0.001);
    if aa.w > 1.5 {
        // Filled half-plane, `aa.x` px from the pixel centre (Skia's non-hairline area coverage).
        return clamp(0.5 - aa.x / extent, 0.0, 1.0);
    }
    if aa.w > 0.5 {
        return stroke_coverage(aa.x, aa.y, gradient);
    }
    return 1.0;
}

@fragment fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let coverage = edge_coverage(input.aa);
    if coverage <= 0.0009 {
        discard;
    }
    return to_target_color(input.color * coverage);
}

// ---------------------------------------------------------------------------
// 2. Procedural workspace / flyout grid (1 fullscreen triangle, 0 CPU loops)
// ---------------------------------------------------------------------------

struct GridOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
}

@vertex fn vs_grid(@builtin(vertex_index) idx: u32) -> GridOutput {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = pos[idx];
    let uv = vec2<f32>(0.5 * (p.x + 1.0), 0.5 * (1.0 - p.y));
    return GridOutput(vec4<f32>(p, 0.0, 1.0), uv * view.size);
}

fn overlap1d(d: f32, half_extent: f32, half_px: f32) -> f32 {
    let lo = max(d - half_px, -half_extent);
    let hi = min(d + half_px, half_extent);
    return max(0.0, hi - lo) / (2.0 * half_px);
}

@fragment fn fs_grid(input: GridOutput) -> @location(0) vec4<f32> {
    if view.grid_spacing <= 0.0 || view.grid_color.a <= 0.0 {
        discard;
    }
    // The CPU resolves the scaled SVG pattern and its rounded translation
    // (scratch-blocks/core/grid.js:136-153,183-186).
    let spacing = view.grid_spacing;
    let rel = input.local - view.grid_center;
    let d = abs(rel - floor(rel / spacing + 0.5) * spacing);

    // Half the 2-unit SVG line equals the stroke width at the workspace scale
    // (scratch-gui/src/containers/blocks.jsx:789, scratch-blocks/core/grid.js:145-153,169).
    let half_len = view.grid_half_length;
    let half_w = half_len / 2.0;
    let half_px = 0.5 / view.ppp;

    // Sequential source-over of two separate SVG `<line>` elements (`line1_` horizontal then
    // `line2_` vertical, scratch-blocks core/grid.js:152-153,216-221). At zoom >= 1 both arms
    // have binary 1.0 coverage on the center square so this matches the union identically; at
    // sub-pixel zoom (< 1, e.g. 0.675 default) it matches Chromium SVG's two-line compositing.
    let hx = overlap1d(d.x, half_len, half_px);
    let hy = overlap1d(d.y, half_w, half_px);
    let vx = overlap1d(d.x, half_w, half_px);
    let vy = overlap1d(d.y, half_len, half_px);
    let a1 = hx * hy;
    let a2 = vx * vy;
    let coverage = a1 + a2 - a1 * a2;
    if coverage <= 0.0 {
        discard;
    }
    if view.grid_flyout.a > 0.0 {
        // Compose the dot onto the workspace before the .8-opacity SVG
        // flyout path (scratch-blocks/core/css.js:748-751).
        let workspace = mix(view.grid_workspace.rgb, view.grid_color.rgb, coverage);
        let flyout = mix(workspace, view.grid_flyout.rgb, view.grid_flyout.a);
        return to_target_color(vec4<f32>(flyout, 1.0));
    }
    let c = view.grid_color * coverage;
    return to_target_color(c);
}

// ---------------------------------------------------------------------------
// 3. World-space GPU Text Atlas quads (1 draw call for all 25,000+ labels)
// ---------------------------------------------------------------------------

@group(1) @binding(0) var atlas_tex: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

struct TextOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex fn vs_text(
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> TextOutput {
    var px = (position * view.zoom + view.pan) * view.ppp;
    if view.snap_text > 0.5 {
        px = round(px);
    }
    let xy = px / (view.size * view.ppp);
    return TextOutput(vec4<f32>(2.0 * xy.x - 1.0, 1.0 - 2.0 * xy.y, 0.0, 1.0), uv, color);
}

@fragment fn fs_text(input: TextOutput) -> @location(0) vec4<f32> {
    let tex = textureSample(atlas_tex, atlas_sampler, input.uv);
    if tex.a <= 0.002 {
        discard;
    }
    let unpremul = clamp(tex.rgb / tex.a, vec3<f32>(0.0), vec3<f32>(1.0));
    let is_white_mask = min(unpremul.r, min(unpremul.g, unpremul.b));
    let mono_rgb = input.color.rgb / max(input.color.a, 0.0001);
    let out_rgb = mix(unpremul, mono_rgb, smoothstep(0.95, 0.99, is_white_mask));
    let out_a = tex.a * input.color.a;
    return to_target_color(vec4<f32>(out_rgb * out_a, out_a));
}

// ---------------------------------------------------------------------------
// 4. GPU Mipmap downsample pass (2x2 box filter for crisp zoomed-out text)
// ---------------------------------------------------------------------------

@group(0) @binding(0) var mip_src: texture_2d<f32>;
@group(0) @binding(1) var mip_sampler: sampler;

struct MipOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex fn vs_mip(@builtin(vertex_index) idx: u32) -> MipOutput {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = pos[idx];
    let uv = vec2<f32>(0.5 * (p.x + 1.0), 0.5 * (1.0 - p.y));
    return MipOutput(vec4<f32>(p, 0.0, 1.0), uv);
}

@fragment fn fs_mip(input: MipOutput) -> @location(0) vec4<f32> {
    return textureSample(mip_src, mip_sampler, input.uv);
}

// Stack opacity is applied to the flattened, premultiplied stack.
@group(0) @binding(0) var group_color: texture_2d<f32>;
@group(0) @binding(1) var<uniform> group_opacity: f32;

@fragment fn fs_group(input: MipOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(input.uv * vec2<f32>(textureDimensions(group_color)));
    return textureLoad(group_color, pixel, 0) * group_opacity;
}

@vertex fn vs_decoration(
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> TextOutput {
    let xy = (position * view.zoom + view.pan) / view.size;
    return TextOutput(vec4<f32>(2.0 * xy.x - 1.0, 1.0 - 2.0 * xy.y, 0.0, 1.0), uv, color);
}

@fragment fn fs_decoration(input: TextOutput) -> @location(0) vec4<f32> {
    return to_target_color(textureSample(atlas_tex, atlas_sampler, input.uv) * input.color);
}
