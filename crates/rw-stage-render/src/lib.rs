//! `rw-stage-render` — Unified Web (`wasm32`) + Native Rust + wgpu 30 port of TurboWarp's `scratch-render`.
//!
//! Ported formula-for-formula from `reference/scratch-render/src/**` (GPL-3.0-only).
//! Compiled for BOTH `wasm32-unknown-unknown` and native targets; see `docs/architecture.md`.

pub mod batch;
pub mod bounds;
pub mod drawable;
pub mod effects;
#[cfg(not(target_arch = "wasm32"))]
pub mod headless;
pub mod math;
pub mod platform;
pub mod renderer;
pub mod skin;
#[cfg(not(target_arch = "wasm32"))]
pub mod svg;
pub mod touching;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use batch::{
    decode_flat_commands, encode_flat_commands, flat_op, group_index_from_name,
    group_name_from_index, order_float_to_i64,
};
pub use bounds::{FENCE_WIDTH, Rectangle, fence_position};
pub use drawable::{Drawable, DrawableId};
pub use effects::{DrawMode, EffectTransform, EffectUniforms, GraphicEffect, effect_mask};
pub use math::Mat4;
#[cfg(not(target_arch = "wasm32"))]
pub use platform::NativeSvgRasterizer;
pub use platform::{
    ImageDecoder, RasterizedImage, SvgMetadata, SvgRasterizer, TextBubbleKind, TextRasterizer,
};
pub use renderer::{
    DEFAULT_LAYER_GROUPS, DrawableCommand, GpuStageRenderer, QuadVertex, SPRITE_QUAD_VERTICES,
    SPRITE_WGSL, SpriteUniforms, StageRenderer,
};
pub use skin::{
    BitmapSkin, ID_NONE, PenAttributes, PenLineInstance, PenSkin, SVG_MIP_INDEX_OFFSET, Silhouette,
    Skin, SkinId, SvgMip, SvgRasterizeOptions, SvgSkin,
};
pub use touching::{
    MASK_TOUCHING_COLOR_TOLERANCE, MAX_TOUCH_SIZE, StageQueryContext,
    client_space_to_scratch_bounds, color_matches, mask_matches,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: create a solid straight-alpha RGBA8 rectangle buffer.
    fn solid_rgba(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut buf = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            buf.extend_from_slice(&rgba);
        }
        buf
    }

    // -------------------------------------------------------------------------
    // 1. WGSL Shader Compilation & Validation via naga
    // -------------------------------------------------------------------------

    #[test]
    fn wgsl_sprite_shader_validates_with_naga() {
        let module = naga::front::wgsl::parse_str(SPRITE_WGSL)
            .expect("sprite.wgsl should parse cleanly as WGSL");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("sprite.wgsl should pass full naga WebGPU validation");

        let entry_names: Vec<&str> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        for expected in [
            "vs_sprite",
            "fs_sprite",
            "vs_line",
            "fs_line",
            "vs_background",
            "fs_background",
        ] {
            assert!(
                entry_names.contains(&expected),
                "missing WGSL entry point {expected}; found {entry_names:?}"
            );
        }
    }

    #[test]
    fn sprite_uniforms_size_and_alignment_match_wgsl() {
        assert_eq!(std::mem::size_of::<SpriteUniforms>(), 272);
        assert_eq!(std::mem::size_of::<SpriteUniforms>() % 16, 0);
        assert_eq!(std::mem::size_of::<QuadVertex>(), 16);
    }

    // -------------------------------------------------------------------------
    // 2. Stage Coordinates, Custom Sizes, Layer Groups & Draw Order
    // -------------------------------------------------------------------------

    #[test]
    fn custom_turbowarp_stage_sizes_update_bounds_and_pen() {
        let mut stage = StageRenderer::with_stage_dimensions(640, 360);
        assert_eq!(stage.native_size(), [640, 360]);
        let b = stage.stage_bounds();
        assert_eq!(b, Rectangle::from_bounds(-320.0, 320.0, -180.0, 180.0));

        let pen_id = stage.create_pen_skin();
        assert_eq!(stage.get_skin_size(pen_id), Some([640.0, 360.0]));

        // Resize to 16:9 widescreen 800x450
        stage.set_stage_dimensions(800, 450);
        assert_eq!(stage.native_size(), [800, 450]);
        assert_eq!(stage.get_skin_size(pen_id), Some([800.0, 450.0]));
    }

    #[test]
    fn layer_groups_and_drawable_ordering_match_scratch_render() {
        let mut stage = StageRenderer::default();
        let bg = stage.create_drawable("background").unwrap();
        let s1 = stage.create_drawable("sprite").unwrap();
        let pen = stage.create_drawable("pen").unwrap();
        let s2 = stage.create_drawable("sprite").unwrap();
        let vid = stage.create_drawable("video").unwrap();

        // Back-to-front: background -> video -> pen -> sprite(s1, s2)
        assert_eq!(stage.draw_list(), &[bg, vid, pen, s1, s2]);

        // Move s2 behind s1 within "sprite" group
        stage.set_drawable_order(s2, -1, "sprite", true, None);
        assert_eq!(stage.draw_list(), &[bg, vid, pen, s2, s1]);

        // Clamp inside "sprite" group so s1 cannot cross below pen
        stage.set_drawable_order(s1, -100, "sprite", true, None);
        assert_eq!(stage.draw_list(), &[bg, vid, pen, s1, s2]);

        // Destroy video and verify offsets stay consistent
        assert!(stage.destroy_drawable(vid, "video"));
        let s3 = stage.create_drawable("sprite").unwrap();
        assert_eq!(stage.draw_list(), &[bg, pen, s1, s2, s3]);
    }

    // -------------------------------------------------------------------------
    // 3. Transform Matrix, AABB, Convex Hull Tight Bounds, and Fencing
    // -------------------------------------------------------------------------

    #[test]
    fn drawable_aabb_and_tight_bounds_respect_transparent_margins_and_rotation() {
        let mut stage = StageRenderer::default();
        let mut rgba = vec![0u8; 20 * 20 * 4];
        for y in 8..12 {
            for x in 8..12 {
                let i = (y * 20 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let skin = stage.create_bitmap_skin(20, 20, rgba, Some(1), None);
        let d = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(d, skin);
        stage.update_drawable_position(d, [10.0, -5.0]);

        let aabb = stage.get_aabb(d).unwrap();
        assert!((aabb.left - 0.0).abs() < 1e-4);
        assert!((aabb.right - 20.0).abs() < 1e-4);
        assert!((aabb.bottom - -15.0).abs() < 1e-4);
        assert!((aabb.top - 5.0).abs() < 1e-4);

        let tight = stage.get_tight_bounding_box(d).unwrap();
        assert!(
            tight.width() < 6.0,
            "expected tight width < 6, got {}",
            tight.width()
        );
        assert!(
            tight.height() < 6.0,
            "expected tight height < 6, got {}",
            tight.height()
        );
        assert!(tight.left > aabb.left && tight.right < aabb.right);
        assert!(tight.bottom > aabb.bottom && tight.top < aabb.top);

        stage.update_drawable_direction(d, 135.0);
        let rot_aabb = stage.get_aabb(d).unwrap();
        let expected_w = 20.0 * std::f64::consts::SQRT_2;
        assert!((rot_aabb.width() - expected_w).abs() < 1e-3);
    }

    #[test]
    fn fencing_matches_scratch_render_exact_formula() {
        let mut stage = StageRenderer::default();
        let skin =
            stage.create_bitmap_skin(40, 40, solid_rgba(40, 40, [255, 0, 0, 255]), Some(1), None);
        let d = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(d, skin);

        assert_eq!(
            stage.get_fenced_position_of_drawable(d, [500.0, 0.0]),
            [245.0, 0.0]
        );
        assert_eq!(
            stage.get_fenced_position_of_drawable(d, [-500.0, 0.0]),
            [-245.0, 0.0]
        );
        assert_eq!(
            stage.get_fenced_position_of_drawable(d, [0.0, 500.0]),
            [0.0, 185.0]
        );
        assert_eq!(
            stage.get_fenced_position_of_drawable(d, [0.0, -500.0]),
            [0.0, -185.0]
        );

        let tiny_skin =
            stage.create_bitmap_skin(6, 6, solid_rgba(6, 6, [0, 255, 0, 255]), Some(1), None);
        let d_tiny = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(d_tiny, tiny_skin);
        assert_eq!(
            stage.get_fenced_position_of_drawable(d_tiny, [999.0, 999.0]),
            [240.0, 180.0]
        );
    }

    // -------------------------------------------------------------------------
    // 4. All 7 Graphic Effects Exact Math
    // -------------------------------------------------------------------------

    #[test]
    fn graphic_effect_converters_match_shader_manager() {
        assert!((GraphicEffect::Color.convert(50.0) - 0.25).abs() < 1e-6);
        assert!((GraphicEffect::Color.convert(250.0) - 0.25).abs() < 1e-6);
        assert!((GraphicEffect::Fisheye.convert(0.0) - 1.0).abs() < 1e-6);
        assert!((GraphicEffect::Fisheye.convert(100.0) - 2.0).abs() < 1e-6);
        assert!((GraphicEffect::Fisheye.convert(-150.0) - 0.0).abs() < 1e-6);
        assert!((GraphicEffect::Whirl.convert(90.0) - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-6);
        assert!((GraphicEffect::Pixelate.convert(-25.0) - 2.5).abs() < 1e-6);
        assert_eq!(GraphicEffect::Mosaic.convert(0.0), 1.0);
        assert_eq!(GraphicEffect::Mosaic.convert(10.0), 2.0);
        assert_eq!(GraphicEffect::Mosaic.convert(15.0), 3.0);
        assert_eq!(GraphicEffect::Mosaic.convert(10000.0), 512.0);
        assert!((GraphicEffect::Brightness.convert(50.0) - 0.5).abs() < 1e-6);
        assert!((GraphicEffect::Brightness.convert(-150.0) - -1.0).abs() < 1e-6);
        assert!((GraphicEffect::Ghost.convert(0.0) - 1.0).abs() < 1e-6);
        assert!((GraphicEffect::Ghost.convert(40.0) - 0.6).abs() < 1e-6);
        assert!((GraphicEffect::Ghost.convert(150.0) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn effect_transform_spatial_and_color_effects_order_and_gray_clamping() {
        let mut uniforms = EffectUniforms::default();

        uniforms.set(GraphicEffect::Mosaic, 10.0);
        let p = EffectTransform::transform_point(
            effect_mask::MOSAIC,
            &uniforms,
            [100.0, 100.0],
            [0.75, 0.25],
        );
        assert!((p[0] - 0.5).abs() < 1e-6 && (p[1] - 0.5).abs() < 1e-6);

        uniforms.set(GraphicEffect::Pixelate, 100.0);
        let p = EffectTransform::transform_point(
            effect_mask::PIXELATE,
            &uniforms,
            [100.0, 100.0],
            [0.12, 0.19],
        );
        assert!((p[0] - 0.15).abs() < 1e-6 && (p[1] - 0.15).abs() < 1e-6);

        uniforms.set(GraphicEffect::Whirl, 90.0);
        let p_mid = EffectTransform::transform_point(
            effect_mask::WHIRL,
            &uniforms,
            [100.0, 100.0],
            [0.75, 0.5],
        );
        let angle = -std::f64::consts::FRAC_PI_2 * 0.25;
        assert!((p_mid[0] - (0.5 + 0.25 * angle.cos())).abs() < 1e-6);
        assert!((p_mid[1] - (0.5 - 0.25 * angle.sin())).abs() < 1e-6);

        uniforms.set(GraphicEffect::Fisheye, 100.0);
        let p_fish = EffectTransform::transform_point(
            effect_mask::FISHEYE,
            &uniforms,
            [100.0, 100.0],
            [0.75, 0.5],
        );
        assert!((p_fish[0] - 0.625).abs() < 1e-6 && (p_fish[1] - 0.5).abs() < 1e-6);

        uniforms.set(GraphicEffect::Color, 200.0 / 3.0);
        let black_shifted = EffectTransform::transform_color(
            effect_mask::COLOR,
            &uniforms,
            [0, 0, 0, 255],
            effect_mask::ALL,
        );
        assert_eq!(black_shifted, [0, 14, 0, 255]);

        let red_to_green = EffectTransform::transform_color(
            effect_mask::COLOR,
            &uniforms,
            [255, 0, 0, 255],
            effect_mask::ALL,
        );
        assert_eq!(red_to_green, [0, 255, 0, 255]);

        uniforms.set(GraphicEffect::Brightness, 50.0);
        uniforms.set(GraphicEffect::Ghost, 50.0);
        let bright_ghost = EffectTransform::transform_color(
            effect_mask::BRIGHTNESS | effect_mask::GHOST,
            &uniforms,
            [100, 0, 0, 255],
            effect_mask::ALL,
        );
        assert!((bright_ghost[0] as i32 - 114).abs() <= 1);
        assert!((bright_ghost[1] as i32 - 64).abs() <= 1);
        assert!((bright_ghost[3] as i32 - 128).abs() <= 1);
    }

    // -------------------------------------------------------------------------
    // 5. Skins: BitmapSkin, PenSkin, SvgSkin (Native & Web Rasterized Boundary)
    // -------------------------------------------------------------------------

    #[test]
    fn bitmap_skin_2x_resolution_and_rotation_center() {
        let mut stage = StageRenderer::default();
        let skin = stage.create_bitmap_skin(
            100,
            60,
            solid_rgba(100, 60, [10, 20, 30, 255]),
            Some(2),
            None,
        );
        assert_eq!(stage.get_skin_size(skin), Some([50.0, 30.0]));
        assert_eq!(stage.get_skin_rotation_center(skin), Some([25.0, 15.0]));
    }

    #[test]
    fn pen_skin_point_line_stamp_and_clear() {
        let mut stage = StageRenderer::default();
        let pen_skin = stage.create_pen_skin();
        let pen_drawable = stage.create_drawable("pen").unwrap();
        stage.update_drawable_skin_id(pen_drawable, pen_skin);

        stage.pen_line(
            pen_skin,
            PenAttributes {
                color4f: [1.0, 0.0, 0.0, 1.0],
                diameter: 6.0,
            },
            -20.0,
            0.0,
            20.0,
            0.0,
        );

        let c_mid = stage.sample_stage_color(0.0, 0.0);
        assert_eq!([c_mid[0], c_mid[1], c_mid[2]], [255, 0, 0]);
        let c_cap = stage.sample_stage_color(-21.0, 0.0);
        assert!(c_cap[0] > 200 && c_cap[1] < 50);

        stage.pen_point(
            pen_skin,
            PenAttributes {
                color4f: [0.0, 1.0, 0.0, 1.0],
                diameter: 4.0,
            },
            50.0,
            50.0,
        );
        let c_pt = stage.sample_stage_color(50.0, 50.0);
        assert_eq!([c_pt[0], c_pt[1], c_pt[2]], [0, 255, 0]);

        let blue_skin =
            stage.create_bitmap_skin(10, 10, solid_rgba(10, 10, [0, 0, 255, 255]), Some(1), None);
        let stamper = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(stamper, blue_skin);
        stage.update_drawable_position(stamper, [-60.0, 40.0]);
        stage.update_drawable_visible(stamper, false);
        stage.pen_stamp(pen_skin, stamper);

        let c_stamp = stage.sample_stage_color(-60.0, 40.0);
        assert_eq!([c_stamp[0], c_stamp[1], c_stamp[2]], [0, 0, 255]);

        stage.pen_clear(pen_skin);
        let c_cleared = stage.sample_stage_color(0.0, 0.0);
        assert_eq!([c_cleared[0], c_cleared[1], c_cleared[2]], [255, 255, 255]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn svg_skin_rasterizes_via_resvg_and_supports_mip_scaling() {
        let svg =
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" width="40" height="40">
            <rect x="4" y="4" width="32" height="32" fill="rgb(0, 128, 255)" />
        </svg>"#;

        let mut stage = StageRenderer::default();
        let svg_skin = stage
            .create_svg_skin(svg, None)
            .expect("SVG should parse & rasterize");
        assert_eq!(stage.get_skin_size(svg_skin), Some([40.0, 40.0]));

        let d = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(d, svg_skin);

        let center = stage.sample_stage_color(0.0, 0.0);
        assert_eq!([center[0], center[1], center[2]], [0, 128, 255]);
        let margin = stage.sample_stage_color(19.0, 19.0);
        assert_eq!([margin[0], margin[1], margin[2]], [255, 255, 255]);

        if let Some(Skin::Svg(s)) = stage.get_skin_mut(svg_skin) {
            let mip = s.ensure_mip([200.0, 200.0]).unwrap();
            assert_eq!((mip.width, mip.height), (80, 80));
        } else {
            panic!("expected SvgSkin");
        }
    }

    /// The native runtime creates every SVG costume through the `SvgRasterizer` binding
    /// (`__rw_stage_create_svg_skin` -> `create_svg_skin_with_rasterizer`), not `create_svg_skin`.
    /// TurboWarp rasterizes one MIP per drawn size (`scratch-render src/SVGSkin.js:115-152`), so
    /// that path must be able to rasterize MIPs above 1x too; otherwise every vector costume is
    /// drawn from the primed 1x texture and comes out blurrier than TurboWarp's.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn svg_skin_created_through_the_rasterizer_trait_rasterizes_higher_mips() {
        let svg =
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" width="40" height="40">
            <rect x="4" y="4" width="32" height="32" fill="rgb(0, 128, 255)" />
        </svg>"#;

        let mut stage = StageRenderer::default();
        let id = stage
            .create_svg_skin_with_rasterizer(svg, None, &crate::platform::NativeSvgRasterizer)
            .expect("SVG should parse & rasterize");
        let Some(Skin::Svg(skin)) = stage.get_skin_mut(id) else {
            panic!("expected SvgSkin");
        };
        // `SVGSkin.getTexture([200, 200])` picks the 2x MIP (`SVGSkin.js:164-175`).
        let mip = skin.ensure_mip([200.0, 200.0]).expect("2x MIP");
        assert_eq!((mip.width, mip.height), (80, 80));
    }

    #[test]
    fn platform_svg_rasterizer_trait_and_browser_rasterized_upload_work_cross_platform() {
        struct MockBrowserSvgRasterizer;
        impl SvgRasterizer for MockBrowserSvgRasterizer {
            fn parse_metadata(&self, _svg_bytes: &[u8]) -> Result<SvgMetadata, String> {
                Ok(SvgMetadata {
                    size: [20.0, 20.0],
                    viewbox_origin: [2.0, 3.0],
                })
            }
            fn rasterize(
                &self,
                _svg_bytes: &[u8],
                scale: f32,
                _max_dim: u32,
            ) -> Result<RasterizedImage, String> {
                let w = (20.0 * scale).round() as u32;
                let h = (20.0 * scale).round() as u32;
                Ok(RasterizedImage {
                    width: w,
                    height: h,
                    rgba8: solid_rgba(w, h, [255, 128, 0, 255]),
                    premultiplied: true,
                })
            }
        }

        let mut stage = StageRenderer::default();
        let sid = stage
            .create_svg_skin_with_rasterizer(
                b"<svg/>",
                Some([12.0, 13.0]),
                &MockBrowserSvgRasterizer,
            )
            .unwrap();
        assert_eq!(stage.get_skin_size(sid), Some([20.0, 20.0]));
        // Rotation center compensated by viewBox origin [2, 3] -> [10, 10]
        assert_eq!(stage.get_skin(sid).unwrap().rotation_center(), [10.0, 10.0]);

        // Also test direct browser-rasterized upload path (wasm32 ImageBitmap path)
        let sid2 = stage.create_svg_skin_from_rasterized(
            [16.0, 16.0],
            [0.0, 0.0],
            None,
            RasterizedImage {
                width: 16,
                height: 16,
                rgba8: solid_rgba(16, 16, [0, 200, 100, 255]),
                premultiplied: false,
            },
            1.0,
        );
        let d = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(d, sid2);
        let px = stage.sample_stage_color(0.0, 0.0);
        assert_eq!([px[0], px[1], px[2]], [0, 200, 100]);
    }

    // -------------------------------------------------------------------------
    // 6. Batched Per-Frame Command Queue
    // -------------------------------------------------------------------------

    #[test]
    fn batched_drawable_commands_apply_all_setters_and_pen_ops_in_order() {
        let mut stage = StageRenderer::default();
        let pen_skin = stage.create_pen_skin();
        let pen_d = stage.create_drawable("pen").unwrap();
        let red_skin =
            stage.create_bitmap_skin(10, 10, solid_rgba(10, 10, [255, 0, 0, 255]), Some(1), None);
        let s1 = stage.create_drawable("sprite").unwrap();
        let s2 = stage.create_drawable("sprite").unwrap();

        let batch = vec![
            DrawableCommand::UpdateSkinId {
                drawable_id: pen_d,
                skin_id: pen_skin,
            },
            DrawableCommand::UpdateSkinId {
                drawable_id: s1,
                skin_id: red_skin,
            },
            DrawableCommand::UpdateSkinId {
                drawable_id: s2,
                skin_id: red_skin,
            },
            DrawableCommand::UpdatePosition {
                drawable_id: s1,
                position: [25.0, -10.0],
            },
            DrawableCommand::UpdateDirectionScale {
                drawable_id: s1,
                direction: 180.0,
                scale: [200.0, 150.0],
            },
            DrawableCommand::UpdateEffect {
                drawable_id: s1,
                effect: GraphicEffect::Ghost,
                value: 25.0,
            },
            DrawableCommand::UpdateVisible {
                drawable_id: s2,
                visible: false,
            },
            DrawableCommand::SetDrawableOrder {
                drawable_id: s2,
                order: -1,
                group: "sprite".to_string(),
                is_relative: true,
                min_in_group: None,
            },
            DrawableCommand::PenClear {
                pen_skin_id: pen_skin,
            },
            DrawableCommand::PenLine {
                pen_skin_id: pen_skin,
                attrs: PenAttributes {
                    color4f: [0.0, 0.0, 1.0, 1.0],
                    diameter: 4.0,
                },
                x0: -10.0,
                y0: 50.0,
                x1: 10.0,
                y1: 50.0,
            },
            DrawableCommand::PenStamp {
                pen_skin_id: pen_skin,
                stamp_drawable_id: s2,
            },
        ];

        stage.apply_batch(&batch);

        let d1 = stage.get_drawable(s1).unwrap();
        assert_eq!(d1.position(), [25.0, -10.0]);
        assert_eq!(d1.direction(), 180.0);
        assert_eq!(d1.scale(), [200.0, 150.0]);
        assert!((d1.effect_uniforms().u_ghost - 0.75).abs() < 1e-6);
        assert!(!stage.get_drawable(s2).unwrap().visible());
        assert_eq!(stage.draw_list(), &[pen_d, s2, s1]);

        // Pen line at (0, 50) is blue; stamped s2 at (0, 0) is red despite s2 being hidden
        let c_line = stage.sample_stage_color(0.0, 50.0);
        assert_eq!([c_line[0], c_line[1], c_line[2]], [0, 0, 255]);
        let c_stamp = stage.sample_stage_color(0.0, 0.0);
        assert_eq!([c_stamp[0], c_stamp[1], c_stamp[2]], [255, 0, 0]);
    }

    // -------------------------------------------------------------------------
    // 7. Collision Detection & Hit-Testing
    // -------------------------------------------------------------------------

    #[test]
    fn is_touching_drawables_respects_alpha_visibility_and_position() {
        let mut stage = StageRenderer::default();
        let skin =
            stage.create_bitmap_skin(20, 20, solid_rgba(20, 20, [255, 0, 0, 255]), Some(1), None);
        let a = stage.create_drawable("sprite").unwrap();
        let b = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(a, skin);
        stage.update_drawable_skin_id(b, skin);

        stage.update_drawable_position(a, [0.0, 0.0]);
        stage.update_drawable_position(b, [15.0, 0.0]);
        assert!(stage.is_touching_drawables(a, Some(&[b])));

        stage.update_drawable_position(b, [30.0, 0.0]);
        assert!(!stage.is_touching_drawables(a, Some(&[b])));

        stage.update_drawable_position(b, [5.0, 0.0]);
        stage.update_drawable_visible(b, false);
        assert!(!stage.is_touching_drawables(a, Some(&[b])));

        stage.update_drawable_visible(b, true);
        stage.update_drawable_visible(a, false);
        assert!(!stage.is_touching_drawables(a, Some(&[b])));
    }

    #[test]
    fn is_touching_color_matches_scratch_5_5_4_bit_tolerance_and_mask() {
        assert!(color_matches([0xA0, 0x58, 0x30], [0xA7, 0x5F, 0x3F]));
        assert!(!color_matches([0xA0, 0x58, 0x30], [0xA8, 0x58, 0x30]));
        assert!(!color_matches([0xA0, 0x58, 0x30], [0xA0, 0x60, 0x30]));
        assert!(!color_matches([0xA0, 0x58, 0x30], [0xA0, 0x58, 0x40]));

        assert!(mask_matches([0x80, 0x40, 0x20, 255], [0x83, 0x43, 0x23]));
        assert!(!mask_matches([0x80, 0x40, 0x20, 0], [0x80, 0x40, 0x20]));
        assert!(!mask_matches([0x80, 0x40, 0x20, 255], [0x84, 0x40, 0x20]));

        let mut stage = StageRenderer::default();
        let target_skin = stage.create_bitmap_skin(
            40,
            40,
            solid_rgba(40, 40, [0xA2, 0x5A, 0x35, 255]),
            Some(1),
            None,
        );
        let target = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(target, target_skin);
        stage.update_drawable_position(target, [0.0, 0.0]);

        let mut tester_rgba = vec![0u8; 20 * 20 * 4];
        for y in 0..20 {
            for x in 0..20 {
                let i = (y * 20 + x) * 4;
                if x < 10 {
                    tester_rgba[i..i + 4].copy_from_slice(&[240, 0, 0, 255]);
                } else {
                    tester_rgba[i..i + 4].copy_from_slice(&[0, 240, 0, 255]);
                }
            }
        }
        let tester_skin = stage.create_bitmap_skin(20, 20, tester_rgba, Some(1), None);
        let tester = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(tester, tester_skin);
        stage.update_drawable_position(tester, [25.0, 0.0]);

        assert!(stage.is_touching_color(tester, [0xA7, 0x5F, 0x3F], None));
        assert!(!stage.is_touching_color(tester, [0xA8, 0x5A, 0x35], None));

        assert!(stage.is_touching_color(tester, [0xA0, 0x58, 0x30], Some([240, 0, 0])));
        assert!(!stage.is_touching_color(tester, [0xA0, 0x58, 0x30], Some([0, 240, 0])));

        stage.update_drawable_visible(tester, false);
        assert!(stage.is_touching_color(tester, [0xA0, 0x58, 0x30], Some([240, 0, 0])));
    }

    #[test]
    fn drawable_touching_and_pick_respect_z_order_and_ghost() {
        let mut stage = StageRenderer::default();
        let skin =
            stage.create_bitmap_skin(40, 40, solid_rgba(40, 40, [255, 0, 0, 255]), Some(1), None);
        let back = stage.create_drawable("sprite").unwrap();
        let front = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(back, skin);
        stage.update_drawable_skin_id(front, skin);

        assert!(stage.drawable_touching_point(front, 0.0, 0.0));
        assert!(stage.drawable_touching(front, 480.0, 360.0, 240.0, 180.0, 1.0, 1.0));
        assert!(!stage.drawable_touching_point(front, 100.0, 100.0));

        assert_eq!(
            stage.pick(480.0, 360.0, 240.0, 180.0, 1.0, 1.0, None),
            front
        );

        stage.update_drawable_effect(front, GraphicEffect::Ghost, 100.0);
        assert_eq!(stage.pick(480.0, 360.0, 240.0, 180.0, 1.0, 1.0, None), back);

        assert_eq!(stage.pick(480.0, 360.0, 5.0, 5.0, 1.0, 1.0, None), ID_NONE);
    }

    #[test]
    fn headless_software_renderer_composites_layers_and_effects() {
        let mut stage = StageRenderer::default();
        stage.set_background_color(0.0, 0.0, 0.0, 1.0);

        let red_skin =
            stage.create_bitmap_skin(40, 40, solid_rgba(40, 40, [255, 0, 0, 255]), Some(1), None);
        let blue_skin =
            stage.create_bitmap_skin(20, 20, solid_rgba(20, 20, [0, 0, 255, 255]), Some(1), None);

        let d1 = stage.create_drawable("sprite").unwrap();
        let d2 = stage.create_drawable("sprite").unwrap();
        stage.update_drawable_skin_id(d1, red_skin);
        stage.update_drawable_skin_id(d2, blue_skin);
        stage.update_drawable_effect(d2, GraphicEffect::Ghost, 50.0);

        let frame = stage.render_to_rgba8(480, 360);
        assert_eq!(frame.len(), 480 * 360 * 4);

        let center_idx = (180 * 480 + 240) * 4;
        assert!((frame[center_idx] as i32 - 128).abs() <= 2);
        assert_eq!(frame[center_idx + 1], 0);
        assert!((frame[center_idx + 2] as i32 - 128).abs() <= 2);
        assert_eq!(frame[center_idx + 3], 255);

        let red_idx = (180 * 480 + 225) * 4;
        assert_eq!(&frame[red_idx..red_idx + 4], &[255, 0, 0, 255]);
        assert_eq!(&frame[0..4], &[0, 0, 0, 255]);
    }

    // -------------------------------------------------------------------------
    // 8. Flat Float32Array Batch Protocol (Web & V8 zero-overhead dispatch)
    // -------------------------------------------------------------------------

    #[test]
    fn flat_command_stream_decodes_and_applies_all_ops_including_infinity_order() {
        let mut stage = StageRenderer::default();
        let pen_skin = stage.create_pen_skin();
        let pen_d = stage.create_drawable("pen").unwrap();
        let red_skin =
            stage.create_bitmap_skin(10, 10, solid_rgba(10, 10, [255, 0, 0, 255]), Some(1), None);
        let s1 = stage.create_drawable("sprite").unwrap();
        let s2 = stage.create_drawable("sprite").unwrap();

        #[rustfmt::skip]
        let flat: Vec<f32> = vec![
            // Bind skins
            flat_op::UPDATE_SKIN_ID as f32, pen_d as f32, pen_skin as f32,
            flat_op::UPDATE_SKIN_ID as f32, s1 as f32, red_skin as f32,
            flat_op::UPDATE_SKIN_ID as f32, s2 as f32, red_skin as f32,
            // Transforms + effects
            flat_op::UPDATE_POSITION as f32, s1 as f32, 30.0, -20.0,
            flat_op::UPDATE_DIRECTION as f32, s1 as f32, 45.0,
            flat_op::UPDATE_SCALE as f32, s1 as f32, 150.0, 150.0,
            flat_op::UPDATE_DIRECTION_SCALE as f32, s2 as f32, 180.0, 200.0, 100.0,
            flat_op::UPDATE_EFFECT as f32, s1 as f32, GraphicEffect::Ghost.index() as f32, 40.0,
            flat_op::UPDATE_EFFECT as f32, s1 as f32, GraphicEffect::Color.index() as f32, 50.0,
            flat_op::CLEAR_EFFECTS as f32, s1 as f32,
            flat_op::UPDATE_EFFECT as f32, s1 as f32, GraphicEffect::Brightness.index() as f32, 25.0,
            flat_op::UPDATE_VISIBLE as f32, s2 as f32, 0.0,
            // Move s1 to front using Infinity (matching scratch-vm goToFront)
            flat_op::SET_DRAWABLE_ORDER as f32, s1 as f32, f32::INFINITY, 3.0, 0.0, -1.0,
            // Pen clear + point + line + stamp
            flat_op::PEN_CLEAR as f32, pen_skin as f32,
            flat_op::PEN_POINT as f32, pen_skin as f32, 0.0, 1.0, 0.0, 1.0, 6.0, -40.0, 40.0,
            flat_op::PEN_LINE as f32, pen_skin as f32, 0.0, 0.0, 1.0, 1.0, 6.0, -20.0, 60.0, 20.0, 60.0,
            flat_op::PEN_STAMP as f32, pen_skin as f32, s2 as f32,
        ];

        let applied = stage.apply_flat_commands(&flat);
        assert_eq!(applied, 17);

        let d1 = stage.get_drawable(s1).unwrap();
        assert_eq!(d1.position(), [30.0, -20.0]);
        assert_eq!(d1.direction(), 45.0);
        assert_eq!(d1.scale(), [150.0, 150.0]);
        assert_eq!(d1.enabled_effects(), effect_mask::BRIGHTNESS);
        assert!((d1.effect_uniforms().u_brightness - 0.25).abs() < 1e-6);

        let d2 = stage.get_drawable(s2).unwrap();
        assert!(!d2.visible());
        assert_eq!(d2.direction(), 180.0);
        assert_eq!(d2.scale(), [200.0, 100.0]);
        assert_eq!(stage.draw_list(), &[pen_d, s2, s1]);

        // Verify pen point, pen line, and stamped s2 pixels
        let pt = stage.sample_stage_color(-40.0, 40.0);
        assert_eq!([pt[0], pt[1], pt[2]], [0, 255, 0]);
        let ln = stage.sample_stage_color(0.0, 60.0);
        assert_eq!([ln[0], ln[1], ln[2]], [0, 0, 255]);
        let st = stage.sample_stage_color(0.0, 0.0);
        assert_eq!([st[0], st[1], st[2]], [255, 0, 0]);

        // Round-trip encode/decode consistency and safe truncation handling
        let decoded = decode_flat_commands(&flat);
        let reencoded = encode_flat_commands(&decoded);
        assert_eq!(decode_flat_commands(&reencoded), decoded);

        let truncated = &flat[..flat.len() - 1];
        assert_eq!(decode_flat_commands(truncated).len(), 16);
    }
}
