//! Canvas-space integer coordinates and rectangles.

/// Maximum canvas window width/height in pixels (matches GPU texture limits).
pub const MAX_CANVAS_DIM: u32 = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Point2i {
    pub x: i32,
    pub y: i32,
}

impl Point2i {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Axis-aligned rectangle in plane pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct CanvasRect {
    pub origin: Point2i,
    pub width: u32,
    pub height: u32,
}

impl CanvasRect {
    pub const fn from_xywh(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            origin: Point2i::new(x, y),
            width,
            height,
        }
    }

    pub const fn x0(&self) -> i32 {
        self.origin.x
    }

    pub const fn y0(&self) -> i32 {
        self.origin.y
    }

    pub const fn x1(&self) -> i32 {
        self.origin.x.saturating_add(self.width as i32)
    }

    pub const fn y1(&self) -> i32 {
        self.origin.y.saturating_add(self.height as i32)
    }

    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub const fn contains(&self, other: CanvasRect) -> bool {
        other.x0() >= self.x0()
            && other.y0() >= self.y0()
            && other.x1() <= self.x1()
            && other.y1() <= self.y1()
    }

    pub fn union(&self, other: CanvasRect) -> CanvasRect {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return *self;
        }
        let x0 = self.x0().min(other.x0());
        let y0 = self.y0().min(other.y0());
        let x1 = self.x1().max(other.x1());
        let y1 = self.y1().max(other.y1());
        CanvasRect::from_xywh(
            x0,
            y0,
            (x1 as i64 - x0 as i64).max(0) as u32,
            (y1 as i64 - y0 as i64).max(0) as u32,
        )
    }
}
