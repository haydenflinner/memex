//! Two-dimensional point, the port's `FloatPoint`.

use std::ops::{Add, AddAssign, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    pub const ZERO: Pt = Pt { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Pt {
        Pt { x, y }
    }

    pub fn hypot(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn length(self) -> f64 {
        self.hypot()
    }
}

impl Add for Pt {
    type Output = Pt;

    fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
}

impl AddAssign for Pt {
    fn add_assign(&mut self, o: Pt) {
        self.x += o.x;
        self.y += o.y;
    }
}

impl Sub for Pt {
    type Output = Pt;

    fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
}

impl Mul<Pt> for f64 {
    type Output = Pt;

    fn mul(self, p: Pt) -> Pt {
        Pt::new(self * p.x, self * p.y)
    }
}

impl Mul<f64> for Pt {
    type Output = Pt;

    fn mul(self, s: f64) -> Pt {
        Pt::new(self.x * s, self.y * s)
    }
}
