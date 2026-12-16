// Graphic effects, uniform converters, draw modes, and CPU EffectTransform parity.
// Reference:
// - scratch-render src/ShaderManager.js:103-200
// - scratch-render src/EffectTransform.js:1-197
// - scratch-render src/shaders/sprite.frag:119-198
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

use crate::math::{clamp_u8_round, hsv_to_rgb, rgb_to_hsv};

/// Scratch graphic effect bitmasks (`scratch-render src/ShaderManager.js:103-157`).
pub mod effect_mask {
    /// Color effect bit (`ShaderManager.js:107`).
    pub const COLOR: u32 = 1 << 0;
    /// Fisheye effect bit (`ShaderManager.js:114`).
    pub const FISHEYE: u32 = 1 << 1;
    /// Whirl effect bit (`ShaderManager.js:121`).
    pub const WHIRL: u32 = 1 << 2;
    /// Pixelate effect bit (`ShaderManager.js:128`).
    pub const PIXELATE: u32 = 1 << 3;
    /// Mosaic effect bit (`ShaderManager.js:135`).
    pub const MOSAIC: u32 = 1 << 4;
    /// Brightness effect bit (`ShaderManager.js:146`).
    pub const BRIGHTNESS: u32 = 1 << 5;
    /// Ghost effect bit (`ShaderManager.js:153`).
    pub const GHOST: u32 = 1 << 6;
    /// All effects mask.
    pub const ALL: u32 = COLOR | FISHEYE | WHIRL | PIXELATE | MOSAIC | BRIGHTNESS | GHOST;
    /// Effects that alter the drawn silhouette / convex hull shape
    /// (`ShaderManager.js:116, 123, 130, 141`).
    pub const SHAPE_CHANGING: u32 = FISHEYE | WHIRL | PIXELATE | MOSAIC;
}

/// The 7 Scratch graphic effects (`scratch-render src/ShaderManager.js:103-157`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum GraphicEffect {
    Color,
    Fisheye,
    Whirl,
    Pixelate,
    Mosaic,
    Brightness,
    Ghost,
}

impl GraphicEffect {
    /// Bitmask in `enabled_effects` (`scratch-render src/ShaderManager.js:107-153`).
    #[inline]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Color => effect_mask::COLOR,
            Self::Fisheye => effect_mask::FISHEYE,
            Self::Whirl => effect_mask::WHIRL,
            Self::Pixelate => effect_mask::PIXELATE,
            Self::Mosaic => effect_mask::MOSAIC,
            Self::Brightness => effect_mask::BRIGHTNESS,
            Self::Ghost => effect_mask::GHOST,
        }
    }

    /// Whether enabling/changing this effect can change the drawable's rendered shape
    /// (`scratch-render src/ShaderManager.js:109, 116, 123, 130, 141, 148, 155`).
    #[inline]
    pub const fn shape_changes(self) -> bool {
        matches!(
            self,
            Self::Fisheye | Self::Whirl | Self::Pixelate | Self::Mosaic
        )
    }

    /// Convert a raw Scratch effect value to the shader uniform value
    /// (`scratch-render src/ShaderManager.js:108-154`).
    pub fn convert(self, x: f64) -> f32 {
        match self {
            // ShaderManager.js:108: x => (x / 200) % 1
            Self::Color => ((x / 200.0) % 1.0) as f32,
            // ShaderManager.js:115: x => Math.max(0, (x + 100) / 100)
            Self::Fisheye => ((x + 100.0) / 100.0).max(0.0) as f32,
            // ShaderManager.js:122: x => -x * Math.PI / 180
            Self::Whirl => (-x * std::f64::consts::PI / 180.0) as f32,
            // ShaderManager.js:129: x => Math.abs(x) / 10
            Self::Pixelate => (x.abs() / 10.0) as f32,
            // ShaderManager.js:136-140:
            // x = Math.round((Math.abs(x) + 10) / 10);
            // return Math.max(1, Math.min(x, 512));
            // Note: JS Math.round(n) = Math.floor(n + 0.5) for non-negative inputs.
            Self::Mosaic => {
                let r = (((x.abs() + 10.0) / 10.0) + 0.5).floor();
                r.clamp(1.0, 512.0) as f32
            }
            // ShaderManager.js:147: x => Math.max(-100, Math.min(x, 100)) / 100
            Self::Brightness => (x.clamp(-100.0, 100.0) / 100.0) as f32,
            // ShaderManager.js:154: x => 1 - (Math.max(0, Math.min(x, 100)) / 100)
            Self::Ghost => (1.0 - (x.clamp(0.0, 100.0) / 100.0)) as f32,
        }
    }

    /// Parse from Scratch effect name string (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "color" => Some(Self::Color),
            "fisheye" => Some(Self::Fisheye),
            "whirl" => Some(Self::Whirl),
            "pixelate" => Some(Self::Pixelate),
            "mosaic" => Some(Self::Mosaic),
            "brightness" => Some(Self::Brightness),
            "ghost" => Some(Self::Ghost),
            _ => None,
        }
    }

    /// Compact numeric ID (`0..=6`) used by the flat JS<->Rust batched command protocol.
    #[inline]
    pub const fn index(self) -> u32 {
        match self {
            Self::Color => 0,
            Self::Fisheye => 1,
            Self::Whirl => 2,
            Self::Pixelate => 3,
            Self::Mosaic => 4,
            Self::Brightness => 5,
            Self::Ghost => 6,
        }
    }

    /// Decode from the compact numeric ID (`0..=6`) used by the flat batched command protocol.
    #[inline]
    pub const fn from_index(index: u32) -> Option<Self> {
        match index {
            0 => Some(Self::Color),
            1 => Some(Self::Fisheye),
            2 => Some(Self::Whirl),
            3 => Some(Self::Pixelate),
            4 => Some(Self::Mosaic),
            5 => Some(Self::Brightness),
            6 => Some(Self::Ghost),
            _ => None,
        }
    }
}

/// Shader draw modes (`scratch-render src/ShaderManager.js:170-200`).
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum DrawMode {
    /// Draw normally with premultiplied alpha output (`ShaderManager.js:174`).
    Default = 0,
    /// Draw with straight (non-premultiplied) alpha output (`ShaderManager.js:179`).
    StraightAlpha = 1,
    /// Draw a solid silhouette color where `alpha > 0` (`ShaderManager.js:184`).
    Silhouette = 2,
    /// Draw only pixels matching `u_colorMask` within tolerance (`ShaderManager.js:189`).
    ColorMask = 3,
}

/// Converted shader uniform values for all 7 graphic effects on a `Drawable`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectUniforms {
    pub u_color: f32,
    pub u_fisheye: f32,
    pub u_whirl: f32,
    pub u_pixelate: f32,
    pub u_mosaic: f32,
    pub u_brightness: f32,
    pub u_ghost: f32,
}

impl Default for EffectUniforms {
    fn default() -> Self {
        // Initialize each effect with converter(0) (scratch-render src/Drawable.js:90-96)
        Self {
            u_color: GraphicEffect::Color.convert(0.0),
            u_fisheye: GraphicEffect::Fisheye.convert(0.0),
            u_whirl: GraphicEffect::Whirl.convert(0.0),
            u_pixelate: GraphicEffect::Pixelate.convert(0.0),
            u_mosaic: GraphicEffect::Mosaic.convert(0.0),
            u_brightness: GraphicEffect::Brightness.convert(0.0),
            u_ghost: GraphicEffect::Ghost.convert(0.0),
        }
    }
}

impl EffectUniforms {
    /// Update one effect uniform from its raw Scratch value (`Drawable.js:275-288`).
    pub fn set(&mut self, effect: GraphicEffect, raw_value: f64) {
        let v = effect.convert(raw_value);
        match effect {
            GraphicEffect::Color => self.u_color = v,
            GraphicEffect::Fisheye => self.u_fisheye = v,
            GraphicEffect::Whirl => self.u_whirl = v,
            GraphicEffect::Pixelate => self.u_pixelate = v,
            GraphicEffect::Mosaic => self.u_mosaic = v,
            GraphicEffect::Brightness => self.u_brightness = v,
            GraphicEffect::Ghost => self.u_ghost = v,
        }
    }
}

/// CPU implementation of `EffectTransform` matching `scratch-render src/EffectTransform.js:1-197`.
pub struct EffectTransform;

impl EffectTransform {
    /// Texture coordinate center (`scratch-render src/EffectTransform.js:16, 22`).
    const CENTER: f64 = 0.5;

    /// Transform a texture coordinate `[u, v]` through the active spatial effects
    /// in exact Scratch shader order: `mosaic` -> `pixelate` -> `whirl` -> `fisheye`.
    ///
    /// Exact port of `EffectTransform.transformPoint` (`scratch-render src/EffectTransform.js:128-194`).
    pub fn transform_point(
        enabled_effects: u32,
        uniforms: &EffectUniforms,
        skin_size: [f64; 2],
        uv: [f64; 2],
    ) -> [f64; 2] {
        let mut x = uv[0];
        let mut y = uv[1];

        // 1. Mosaic (EffectTransform.js:133-137, sprite.frag:121-123)
        if (enabled_effects & effect_mask::MOSAIC) != 0 {
            let m = uniforms.u_mosaic as f64;
            x = (m * x).rem_euclid(1.0);
            y = (m * y).rem_euclid(1.0);
        }

        // 2. Pixelate (EffectTransform.js:138-147, sprite.frag:125-131)
        if (enabled_effects & effect_mask::PIXELATE) != 0 {
            let p = uniforms.u_pixelate as f64;
            if p > 0.0 && skin_size[0] > 0.0 && skin_size[1] > 0.0 {
                let texel_x = skin_size[0] / p;
                let texel_y = skin_size[1] / p;
                x = ((x * texel_x).floor() + Self::CENTER) / texel_x;
                y = ((y * texel_y).floor() + Self::CENTER) / texel_y;
            }
        }

        // 3. Whirl (EffectTransform.js:148-176, sprite.frag:133-149)
        if (enabled_effects & effect_mask::WHIRL) != 0 {
            const RADIUS: f64 = 0.5;
            let offset_x = x - Self::CENTER;
            let offset_y = y - Self::CENTER;
            let offset_mag = (offset_x * offset_x + offset_y * offset_y).sqrt();
            let whirl_factor = (1.0 - (offset_mag / RADIUS)).max(0.0);
            let whirl_actual = (uniforms.u_whirl as f64) * whirl_factor * whirl_factor;
            let sin_whirl = whirl_actual.sin();
            let cos_whirl = whirl_actual.cos();

            // EffectTransform.js:168-175
            let rot1 = cos_whirl;
            let rot2 = -sin_whirl;
            let rot3 = sin_whirl;
            let rot4 = cos_whirl;
            x = (rot1 * offset_x) + (rot3 * offset_y) + Self::CENTER;
            y = (rot2 * offset_x) + (rot4 * offset_y) + Self::CENTER;
        }

        // 4. Fisheye (EffectTransform.js:177-191, sprite.frag:151-160)
        if (enabled_effects & effect_mask::FISHEYE) != 0 {
            let vx = (x - Self::CENTER) / Self::CENTER;
            let vy = (y - Self::CENTER) / Self::CENTER;
            let v_length = (vx * vx + vy * vy).sqrt();
            if v_length > 0.0 {
                let r = v_length.min(1.0).powf(uniforms.u_fisheye as f64) * v_length.max(1.0);
                let unit_x = vx / v_length;
                let unit_y = vy / v_length;
                x = Self::CENTER + (r * unit_x * Self::CENTER);
                y = Self::CENTER + (r * unit_y * Self::CENTER);
            }
        }

        [x, y]
    }

    /// Transform a premultiplied RGBA8 color `[r, g, b, a]` through the active color effects
    /// in exact Scratch shader order: `color` -> `brightness` -> `ghost`.
    ///
    /// Exact port of `EffectTransform.transformColor` (`scratch-render src/EffectTransform.js:40-119`).
    pub fn transform_color(
        enabled_effects: u32,
        uniforms: &EffectUniforms,
        color: [u8; 4],
        effect_mask_filter: u32,
    ) -> [u8; 4] {
        // EffectTransform.js:42-44
        if color[3] == 0 {
            return color;
        }

        let effects = enabled_effects & effect_mask_filter;
        let enable_color = (effects & effect_mask::COLOR) != 0;
        let enable_brightness = (effects & effect_mask::BRIGHTNESS) != 0;

        let mut r = color[0] as f64;
        let mut g = color[1] as f64;
        let mut b = color[2] as f64;
        let mut a = color[3] as f64;

        if enable_color || enable_brightness {
            // Un-premultiply (EffectTransform.js:60-63)
            let alpha = a / 255.0;
            r = (r / alpha).clamp(0.0, 255.0);
            g = (g / alpha).clamp(0.0, 255.0);
            b = (b / alpha).clamp(0.0, 255.0);

            // 5. Color effect (EffectTransform.js:65-92, sprite.frag:169-185)
            if enable_color {
                let mut hsv = rgb_to_hsv([r, g, b]);

                // Force grayscale values to be slightly saturated (EffectTransform.js:72-84, sprite.frag:175-178)
                const MIN_V: f64 = 0.11 / 2.0;
                const MIN_S: f64 = 0.09;
                if hsv[2] < MIN_V {
                    hsv = [0.0, 1.0, MIN_V];
                } else if hsv[1] < MIN_S {
                    hsv = [0.0, MIN_S, hsv[2]];
                }

                // Shift hue (EffectTransform.js:88, sprite.frag:180-181)
                hsv[0] = ((uniforms.u_color as f64) + hsv[0]).rem_euclid(1.0);
                let out_rgb = hsv_to_rgb(hsv);
                r = out_rgb[0] as f64;
                g = out_rgb[1] as f64;
                b = out_rgb[2] as f64;
            }

            // 6. Brightness effect (EffectTransform.js:94-101, sprite.frag:187-189)
            if enable_brightness {
                let brightness = (uniforms.u_brightness as f64) * 255.0;
                r = (r + brightness).clamp(0.0, 255.0);
                g = (g + brightness).clamp(0.0, 255.0);
                b = (b + brightness).clamp(0.0, 255.0);
            }

            // Re-premultiply (EffectTransform.js:103-107)
            r *= alpha;
            g *= alpha;
            b *= alpha;
        }

        // 7. Ghost effect (EffectTransform.js:110-116, sprite.frag:196-198)
        if (effects & effect_mask::GHOST) != 0 {
            let ghost = uniforms.u_ghost as f64;
            r *= ghost;
            g *= ghost;
            b *= ghost;
            a *= ghost;
        }

        [
            clamp_u8_round(r),
            clamp_u8_round(g),
            clamp_u8_round(b),
            clamp_u8_round(a),
        ]
    }
}
