//! 2D affine transforms in row-major `[a, b, tx, c, d, ty]` representation:
//! `x' = a*x + b*y + tx`, `y' = c*x + d*y + ty`.

/// Row-major 2x3 affine transform `[a, b, tx, c, d, ty]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    m: [f32; 6],
}

impl Default for Transform {
    fn default() -> Self {
        Self::identity()
    }
}

impl Transform {
    pub const fn identity() -> Self {
        Self {
            m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        }
    }

    pub const fn from_affine(m: [f32; 6]) -> Self {
        Self { m }
    }

    pub const fn affine(&self) -> [f32; 6] {
        self.m
    }

    pub fn from_kurbo(a: kurbo::Affine) -> Self {
        let c = a.as_coeffs();
        // kurbo::Affine coeffs are [a, b, c, d, e, f] where
        // x' = a*x + c*y + e, y' = b*x + d*y + f.
        Self {
            m: [
                c[0] as f32,
                c[2] as f32,
                c[4] as f32,
                c[1] as f32,
                c[3] as f32,
                c[5] as f32,
            ],
        }
    }

    pub fn to_kurbo(&self) -> kurbo::Affine {
        let m = self.m;
        kurbo::Affine::new([
            m[0] as f64,
            m[3] as f64,
            m[1] as f64,
            m[4] as f64,
            m[2] as f64,
            m[5] as f64,
        ])
    }

    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        affine_transform(&self.m, x, y)
    }

    pub fn invert(&self) -> Option<Self> {
        let [a, b, tx, c, d, ty] = self.m;
        let det = a * d - b * c;
        if det.abs() < 1e-8 {
            return None;
        }
        let inv = 1.0 / det;
        let ia = d * inv;
        let ib = -b * inv;
        let ic = -c * inv;
        let id = a * inv;
        let itx = -(ia * tx + ib * ty);
        let ity = -(ic * tx + id * ty);
        Some(Self {
            m: [ia, ib, itx, ic, id, ity],
        })
    }

    pub fn is_identity(&self) -> bool {
        let [a, b, tx, c, d, ty] = self.m;
        (a - 1.0).abs() < 1e-6
            && b.abs() < 1e-6
            && tx.abs() < 1e-6
            && c.abs() < 1e-6
            && (d - 1.0).abs() < 1e-6
            && ty.abs() < 1e-6
    }
}

pub const fn affine_translate(dx: f32, dy: f32) -> [f32; 6] {
    [1.0, 0.0, dx, 0.0, 1.0, dy]
}

pub fn affine_transform(m: &[f32; 6], x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5])
}

pub fn affine_mul(lhs: &[f32; 6], rhs: &[f32; 6]) -> [f32; 6] {
    [
        lhs[0] * rhs[0] + lhs[1] * rhs[3],
        lhs[0] * rhs[1] + lhs[1] * rhs[4],
        lhs[0] * rhs[2] + lhs[1] * rhs[5] + lhs[2],
        lhs[3] * rhs[0] + lhs[4] * rhs[3],
        lhs[3] * rhs[1] + lhs[4] * rhs[4],
        lhs[3] * rhs[2] + lhs[4] * rhs[5] + lhs[5],
    ]
}
