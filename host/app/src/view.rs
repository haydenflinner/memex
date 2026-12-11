//! Screen ↔ canvas, matching paint-core's pan/zoom (canvas center to screen
//! center plus pan, then scale).

#[derive(Debug, Clone, Copy)]
pub struct View {
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom: f32,
    pub canvas_w: f32,
    pub canvas_h: f32,
    /// The canvas window's plane-space top-left. Window-local coords are
    /// `plane - origin`; strokes/media/shapes live in the plane so the
    /// window can move over unbounded content (paint-core's canvas_origin).
    pub origin_x: f32,
    pub origin_y: f32,
    pub screen_w: f32,
    pub screen_h: f32,
    /// Flat-export mode (the GPUI canvas blit): the presented image is the
    /// whole canvas, so pan/zoom mutations are ignored and the transforms
    /// stay identity.
    pub flat: bool,
}

impl View {
    pub const ZOOM_MIN: f32 = 0.05;
    pub const ZOOM_MAX: f32 = 16.0;

    pub fn new(canvas_w: f32, canvas_h: f32) -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            canvas_w,
            canvas_h,
            origin_x: 0.0,
            origin_y: 0.0,
            screen_w: canvas_w,
            screen_h: canvas_h,
            flat: false,
        }
    }

    pub fn fit(&mut self) {
        if self.flat {
            return;
        }
        let z = (self.screen_w / self.canvas_w).min(self.screen_h / self.canvas_h);
        self.zoom = Self::clamp_zoom(z);
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn resize(&mut self, screen_w: u32, screen_h: u32) {
        self.screen_w = screen_w.max(1) as f32;
        self.screen_h = screen_h.max(1) as f32;
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        if self.flat {
            return;
        }
        self.pan_x += dx;
        self.pan_y += dy;
    }

    /// Keep the canvas point under `(screen_x, screen_y)` fixed while scaling.
    pub fn zoom_at(&mut self, screen_x: f32, screen_y: f32, factor: f32) {
        if self.flat {
            return;
        }
        let new_zoom = Self::clamp_zoom(self.zoom * factor);
        let off_x = screen_x - self.screen_w / 2.0;
        let off_y = screen_y - self.screen_h / 2.0;
        self.pan_x = off_x - (off_x - self.pan_x) * new_zoom / self.zoom;
        self.pan_y = off_y - (off_y - self.pan_y) * new_zoom / self.zoom;
        self.zoom = new_zoom;
    }

    pub fn clamp_zoom(z: f32) -> f32 {
        z.clamp(Self::ZOOM_MIN, Self::ZOOM_MAX)
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "zoom      {:.2}\npan       {:.0},{:.0}\ncanvas    {:.0}x{:.0}\nscreen    {:.0}x{:.0}",
            Self::clamp_zoom(self.zoom),
            self.pan_x,
            self.pan_y,
            self.canvas_w,
            self.canvas_h,
            self.screen_w,
            self.screen_h
        )
    }

    pub fn canvas_from_screen(&self, x: f64, y: f64) -> (f64, f64) {
        let zoom = Self::clamp_zoom(self.zoom) as f64;
        let sx = self.screen_w as f64 / 2.0 + self.pan_x as f64;
        let sy = self.screen_h as f64 / 2.0 + self.pan_y as f64;
        (
            (x - sx) / zoom + self.canvas_w as f64 / 2.0,
            (y - sy) / zoom + self.canvas_h as f64 / 2.0,
        )
    }

    pub fn screen_from_canvas(&self, x: f64, y: f64) -> (f64, f64) {
        let zoom = Self::clamp_zoom(self.zoom) as f64;
        let sx = self.screen_w as f64 / 2.0 + self.pan_x as f64;
        let sy = self.screen_h as f64 / 2.0 + self.pan_y as f64;
        (
            (x - self.canvas_w as f64 / 2.0) * zoom + sx,
            (y - self.canvas_h as f64 / 2.0) * zoom + sy,
        )
    }

    /// Screen → plane coords: what content ops (ink, media, transforms)
    /// consume. `plane = window_local + canvas_origin`.
    pub fn plane_from_screen(&self, x: f64, y: f64) -> (f64, f64) {
        let (x, y) = self.canvas_from_screen(x, y);
        (x + self.origin_x as f64, y + self.origin_y as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_when_window_matches_canvas() {
        let v = View::new(1280.0, 800.0);
        let (x, y) = v.canvas_from_screen(100.0, 50.0);
        assert!((x - 100.0).abs() < 1e-4, "{x}");
        assert!((y - 50.0).abs() < 1e-4, "{y}");
    }

    #[test]
    fn flat_view_ignores_pan_zoom() {
        let mut v = View::new(1440.0, 900.0);
        v.flat = true;
        v.pan(50.0, -20.0);
        v.zoom_at(10.0, 10.0, 4.0);
        v.fit();
        assert_eq!(v.pan_x, 0.0);
        assert_eq!(v.pan_y, 0.0);
        assert_eq!(v.zoom, 1.0);
        let (x, y) = v.canvas_from_screen(640.0, 320.0);
        assert!((x - 640.0).abs() < 1e-4);
        assert!((y - 320.0).abs() < 1e-4);
    }

    #[test]
    fn plane_coords_shift_with_window_origin() {
        let mut v = View::new(1280.0, 800.0);
        v.resize(1280, 800);
        let (x, _y) = v.plane_from_screen(100.0, 50.0);
        assert!((x - 100.0).abs() < 1e-4, "{x}");
        v.origin_x = -500.0;
        v.origin_y = 300.0;
        let (x, y) = v.plane_from_screen(100.0, 50.0);
        assert!((x - -400.0).abs() < 1e-4, "{x}");
        assert!((y - 350.0).abs() < 1e-4, "{y}");
        let (wx, wy) = v.canvas_from_screen(100.0, 50.0);
        assert!((x - (wx + v.origin_x as f64)).abs() < 1e-4);
        assert!((y - (wy + v.origin_y as f64)).abs() < 1e-4);
    }

    #[test]
    fn zoom_at_keeps_the_point_under_the_cursor() {
        let mut v = View::new(1280.0, 800.0);
        v.resize(1280, 800);
        let screen = (200.0_f32, 100.0_f32);
        let before = v.canvas_from_screen(screen.0 as f64, screen.1 as f64);
        v.zoom_at(screen.0, screen.1, 2.0);
        let after = v.canvas_from_screen(screen.0 as f64, screen.1 as f64);
        assert!((before.0 - after.0).abs() < 1e-3, "{before:?} vs {after:?}");
        assert!((before.1 - after.1).abs() < 1e-3, "{before:?} vs {after:?}");
        assert!((v.zoom - 2.0).abs() < 1e-6);
        v.zoom_at(screen.0, screen.1, 1000.0);
        assert!((v.zoom - View::ZOOM_MAX).abs() < 1e-6);
        assert_eq!(View::clamp_zoom(0.0), View::ZOOM_MIN);
        assert_eq!(View::clamp_zoom(99.0), View::ZOOM_MAX);
        assert!(
            v.counts_overlay().contains("zoom      16.00"),
            "{}",
            v.counts_overlay()
        );
    }
}
