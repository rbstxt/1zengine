// Column-major 4x4 matrix and color conversion helpers matching twgl.m4 and
// scratch-render/src/util/color-conversions.js.
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

/// Column-major 4x4 matrix (`m[col * 4 + row]`), matching `twgl.m4` layout
/// used throughout `scratch-render` (`Drawable.js`, `Rectangle.js`, `RenderWebGL.js`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Default for Mat4 {
    fn default() -> Self {
        Self::identity()
    }
}

impl Mat4 {
    /// 4x4 identity matrix.
    pub const fn identity() -> Self {
        Self([
            1.0, 0.0, 0.0, 0.0, // col 0
            0.0, 1.0, 0.0, 0.0, // col 1
            0.0, 0.0, 1.0, 0.0, // col 2
            0.0, 0.0, 0.0, 1.0, // col 3
        ])
    }

    /// Orthographic projection matching `twgl.m4.ortho(left, right, bottom, top, near, far)`
    /// (`scratch-render src/RenderWebGL.js:475`), with Z mapped to WebGPU `[0, 1]` when `z = 0`
    /// (`near = -1, far = 1` maps `z = 0` to `0.5`).
    pub fn ortho(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Self {
        let mut m = [0.0f32; 16];
        let rl = right - left;
        let tb = top - bottom;
        let fn_ = far - near;

        m[0] = 2.0 / rl;
        m[5] = 2.0 / tb;
        // Map [near, far] to [0, 1] for wgpu clip-space Z (z=0 with near=-1, far=1 -> 0.5).
        m[10] = -1.0 / fn_;
        m[12] = -(right + left) / rl;
        m[13] = -(top + bottom) / tb;
        m[14] = -near / fn_;
        m[15] = 1.0;
        Self(m)
    }

    /// Multiply two column-major 4x4 matrices (`self * rhs`).
    pub fn multiply(&self, rhs: &Self) -> Self {
        let a = &self.0;
        let b = &rhs.0;
        let mut out = [0.0f32; 16];
        for col in 0..4 {
            for row in 0..4 {
                out[col * 4 + row] = a[row] * b[col * 4]
                    + a[4 + row] * b[col * 4 + 1]
                    + a[8 + row] * b[col * 4 + 2]
                    + a[12 + row] * b[col * 4 + 3];
            }
        }
        Self(out)
    }

    /// Transform a 2D point `(x, y, 0, 1)` by this matrix (`twgl.m4.transformPoint`,
    /// `scratch-render src/Drawable.js:627`).
    #[inline]
    pub fn transform_point_2d(&self, x: f32, y: f32) -> [f32; 2] {
        let m = &self.0;
        let d = x * m[3] + y * m[7] + m[15];
        let ox = (x * m[0] + y * m[4] + m[12]) / d;
        let oy = (x * m[1] + y * m[5] + m[13]) / d;
        [ox, oy]
    }

    /// Invert a 4x4 matrix (`twgl.m4.inverse`, `scratch-render src/Drawable.js:651`).
    /// For 2D affine model matrices (`m[10] = 1`, `m[15] = 1`), falls back to identity if singular.
    pub fn inverse(&self) -> Self {
        let m = &self.0;
        let m00 = m[0] as f64;
        let m01 = m[1] as f64;
        let m02 = m[2] as f64;
        let m03 = m[3] as f64;
        let m10 = m[4] as f64;
        let m11 = m[5] as f64;
        let m12 = m[6] as f64;
        let m13 = m[7] as f64;
        let m20 = m[8] as f64;
        let m21 = m[9] as f64;
        let m22 = m[10] as f64;
        let m23 = m[11] as f64;
        let m30 = m[12] as f64;
        let m31 = m[13] as f64;
        let m32 = m[14] as f64;
        let m33 = m[15] as f64;

        let tmp0 = m22 * m33;
        let tmp1 = m32 * m23;
        let tmp2 = m12 * m33;
        let tmp3 = m32 * m13;
        let tmp4 = m12 * m23;
        let tmp5 = m22 * m13;
        let tmp6 = m02 * m33;
        let tmp7 = m32 * m03;
        let tmp8 = m02 * m23;
        let tmp9 = m22 * m03;
        let tmp10 = m02 * m13;
        let tmp11 = m12 * m03;
        let tmp12 = m20 * m31;
        let tmp13 = m30 * m21;
        let tmp14 = m10 * m31;
        let tmp15 = m30 * m11;
        let tmp16 = m10 * m21;
        let tmp17 = m20 * m11;
        let tmp18 = m00 * m31;
        let tmp19 = m30 * m01;
        let tmp20 = m00 * m21;
        let tmp21 = m20 * m01;
        let tmp22 = m00 * m11;
        let tmp23 = m10 * m01;

        let t0 = (tmp0 * m11 + tmp3 * m21 + tmp4 * m31) - (tmp1 * m11 + tmp2 * m21 + tmp5 * m31);
        let t1 = (tmp1 * m01 + tmp6 * m21 + tmp9 * m31) - (tmp0 * m01 + tmp7 * m21 + tmp8 * m31);
        let t2 = (tmp2 * m01 + tmp7 * m11 + tmp10 * m31) - (tmp3 * m01 + tmp6 * m11 + tmp11 * m31);
        let t3 = (tmp5 * m01 + tmp8 * m11 + tmp11 * m21) - (tmp4 * m01 + tmp9 * m11 + tmp10 * m21);

        let det = m00 * t0 + m10 * t1 + m20 * t2 + m30 * t3;
        if det.abs() < 1e-18 {
            return Self::identity();
        }
        let d = 1.0 / det;

        Self([
            (d * t0) as f32,
            (d * t1) as f32,
            (d * t2) as f32,
            (d * t3) as f32,
            (d * ((tmp1 * m10 + tmp2 * m20 + tmp5 * m30) - (tmp0 * m10 + tmp3 * m20 + tmp4 * m30)))
                as f32,
            (d * ((tmp0 * m00 + tmp7 * m20 + tmp8 * m30) - (tmp1 * m00 + tmp6 * m20 + tmp9 * m30)))
                as f32,
            (d * ((tmp3 * m00 + tmp6 * m10 + tmp11 * m30)
                - (tmp2 * m00 + tmp7 * m10 + tmp10 * m30))) as f32,
            (d * ((tmp4 * m00 + tmp9 * m10 + tmp10 * m20)
                - (tmp5 * m00 + tmp8 * m10 + tmp11 * m20))) as f32,
            (d * ((tmp12 * m13 + tmp15 * m23 + tmp16 * m33)
                - (tmp13 * m13 + tmp14 * m23 + tmp17 * m33))) as f32,
            (d * ((tmp13 * m03 + tmp18 * m23 + tmp21 * m33)
                - (tmp12 * m03 + tmp19 * m23 + tmp20 * m33))) as f32,
            (d * ((tmp14 * m03 + tmp19 * m13 + tmp22 * m33)
                - (tmp15 * m03 + tmp18 * m13 + tmp23 * m33))) as f32,
            (d * ((tmp17 * m03 + tmp20 * m13 + tmp23 * m23)
                - (tmp16 * m03 + tmp21 * m13 + tmp22 * m23))) as f32,
            (d * ((tmp14 * m22 + tmp17 * m32 + tmp13 * m12)
                - (tmp16 * m32 + tmp12 * m12 + tmp15 * m22))) as f32,
            (d * ((tmp20 * m32 + tmp12 * m02 + tmp19 * m22)
                - (tmp18 * m22 + tmp21 * m32 + tmp13 * m02))) as f32,
            (d * ((tmp18 * m12 + tmp23 * m32 + tmp15 * m02)
                - (tmp22 * m32 + tmp14 * m02 + tmp19 * m12))) as f32,
            (d * ((tmp22 * m22 + tmp16 * m02 + tmp21 * m12)
                - (tmp20 * m12 + tmp23 * m22 + tmp17 * m02))) as f32,
        ])
    }

    /// Return the underlying 4x4 column-major matrix as `[[f32; 4]; 4]` for WGSL uniform upload.
    #[inline]
    pub const fn to_cols_array_2d(&self) -> [[f32; 4]; 4] {
        let m = self.0;
        [
            [m[0], m[1], m[2], m[3]],
            [m[4], m[5], m[6], m[7]],
            [m[8], m[9], m[10], m[11]],
            [m[12], m[13], m[14], m[15]],
        ]
    }
}

/// Convert RGB `[0..=255]` to HSV `[0.0..=1.0]`.
/// Exact port of `scratch-render src/util/color-conversions.js:14-48`.
pub fn rgb_to_hsv(rgb: [f64; 3]) -> [f64; 3] {
    let mut k = 0.0_f64;
    let mut r = rgb[0] / 255.0;
    let mut g = rgb[1] / 255.0;
    let mut b = rgb[2] / 255.0;

    if g < b {
        std::mem::swap(&mut g, &mut b);
        k = -1.0;
    }

    if r < g {
        std::mem::swap(&mut r, &mut g);
        k = (-2.0 / 6.0) - k;
    }

    let chroma = r - g.min(b);
    let h = (k + ((g - b) / ((6.0 * chroma) + f64::EPSILON))).abs();
    let s = chroma / (r + f64::EPSILON);
    let v = r;
    [h, s, v]
}

/// Convert HSV `[0.0..=1.0]` to RGB `[0..=255]` (clamped & rounded as Uint8ClampedArray).
/// Exact port of `scratch-render src/util/color-conversions.js:63-95`.
pub fn hsv_to_rgb(hsv: [f64; 3]) -> [u8; 3] {
    let [mut h, s, v] = hsv;
    if s == 0.0 {
        let gray = clamp_u8((v * 255.0) + 0.5);
        return [gray, gray, gray];
    }

    // Keep hue in [0, 1) (color-conversions.js:70)
    h = h.rem_euclid(1.0);
    let i = (h * 6.0).floor() as i32;
    let f = (h * 6.0) - (i as f64);
    let p = v * (1.0 - s);
    let q = v * (1.0 - (s * f));
    let t = v * (1.0 - (s * (1.0 - f)));

    let (r, g, b) = match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };

    // Add 0.5 in order to round (color-conversions.js:90-93)
    [
        clamp_u8((r * 255.0) + 0.5),
        clamp_u8((g * 255.0) + 0.5),
        clamp_u8((b * 255.0) + 0.5),
    ]
}

/// Clamp and truncate a floating-point value like JS `Uint8ClampedArray` assignment
/// (note: in JS `Uint8ClampedArray` rounds half-to-even on assignment, while `+ 0.5` then floor
/// is used in `hsvToRgb`; for general arithmetic like brightness/alpha premultiply, round to nearest).
#[inline]
pub fn clamp_u8(v: f64) -> u8 {
    if v.is_nan() || v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        v as u8
    }
}

/// JS `Uint8ClampedArray` assignment semantics (round to nearest, clamp `[0, 255]`).
#[inline]
pub fn clamp_u8_round(v: f64) -> u8 {
    if v.is_nan() || v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        v.round() as u8
    }
}
