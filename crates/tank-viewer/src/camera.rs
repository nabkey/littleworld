//! The camera: world coordinates are tiles; zoom is CSS pixels per tile.

/// Zoom bands (CSS px per tile) for semantic zoom.
pub const FAR_BELOW: f64 = 2.0;
pub const NEAR_ABOVE: f64 = 9.0;
pub const MAX_ZOOM: f64 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Band {
    Far,
    Mid,
    Near,
}

#[derive(Clone, Copy, Debug)]
enum Motion {
    Still,
    /// Zoom eases toward `zoom` while the world point `anchor` stays under `screen`.
    Anchored {
        zoom: f64,
        anchor: (f64, f64),
        screen: (f64, f64),
    },
    /// Centre and zoom ease toward a target (follow, ambient, go-to).
    Glide {
        cx: f64,
        cy: f64,
        zoom: f64,
        rate: f64,
    },
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub cx: f64,
    pub cy: f64,
    pub zoom: f64,
    /// Viewport in CSS pixels.
    pub w: f64,
    pub h: f64,
    pub map_w: f64,
    pub map_h: f64,
    motion: Motion,
}

impl Camera {
    pub fn new(map_w: f64, map_h: f64, w: f64, h: f64) -> Camera {
        let mut c = Camera {
            cx: map_w / 2.0,
            cy: map_h / 2.0,
            zoom: 1.0,
            w,
            h,
            map_w,
            map_h,
            motion: Motion::Still,
        };
        c.zoom = c.fit_zoom();
        c
    }

    pub fn fit_zoom(&self) -> f64 {
        (self.w / self.map_w).min(self.h / self.map_h) * 0.95
    }

    /// Fit the whole map into the part of the screen not covered by a panel of
    /// `right` CSS pixels on the right and `top` pixels at the top.
    pub fn fit_beside(&mut self, right: f64, top: f64, bottom: f64) {
        let aw = (self.w - right).max(self.w * 0.4);
        let ah = (self.h - top - bottom).max(self.h * 0.3);
        let zoom = (aw / self.map_w).min(ah / self.map_h) * 0.94;
        self.zoom = zoom.max(self.min_zoom());
        // Centre of the free area, expressed as a camera centre.
        self.cx = self.map_w / 2.0 + (self.w / 2.0 - aw / 2.0) / self.zoom;
        self.cy = self.map_h / 2.0 + ((bottom - top) / 2.0) / self.zoom;
        self.motion = Motion::Still;
    }

    pub fn min_zoom(&self) -> f64 {
        self.fit_zoom() * 0.6
    }

    pub fn band(&self) -> Band {
        if self.zoom < FAR_BELOW {
            Band::Far
        } else if self.zoom < NEAR_ABOVE {
            Band::Mid
        } else {
            Band::Near
        }
    }

    /// Cross-fade weights (far, mid, near), summing to 1.
    pub fn band_weights(&self) -> [f32; 3] {
        let z = self.zoom.ln();
        let soft = 0.18;
        let t1 = smooth(((z - FAR_BELOW.ln()) / soft).clamp(-1.0, 1.0) * 0.5 + 0.5);
        let t2 = smooth(((z - NEAR_ABOVE.ln()) / soft).clamp(-1.0, 1.0) * 0.5 + 0.5);
        let far = 1.0 - t1;
        let near = t2;
        let mid = (1.0 - far - near).max(0.0);
        [far as f32, mid as f32, near as f32]
    }

    pub fn screen_to_world(&self, sx: f64, sy: f64) -> (f64, f64) {
        (
            self.cx + (sx - self.w / 2.0) / self.zoom,
            self.cy + (sy - self.h / 2.0) / self.zoom,
        )
    }

    pub fn world_to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.cx) * self.zoom + self.w / 2.0,
            (y - self.cy) * self.zoom + self.h / 2.0,
        )
    }

    /// Visible world rectangle (x0, y0, x1, y1), clamped to the map.
    pub fn visible(&self) -> (u16, u16, u16, u16) {
        let (x0, y0) = self.screen_to_world(0.0, 0.0);
        let (x1, y1) = self.screen_to_world(self.w, self.h);
        let c = |v: f64, m: f64| v.clamp(0.0, m) as u16;
        (
            c(x0.floor(), self.map_w),
            c(y0.floor(), self.map_h),
            c(x1.ceil(), self.map_w),
            c(y1.ceil(), self.map_h),
        )
    }

    pub fn resize(&mut self, w: f64, h: f64) {
        self.w = w.max(1.0);
        self.h = h.max(1.0);
        self.clamp();
    }

    /// Drag by a screen delta; immediate.
    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        self.cx -= dx / self.zoom;
        self.cy -= dy / self.zoom;
        self.motion = Motion::Still;
        self.clamp();
    }

    /// Zoom by a factor around a screen point, eased.
    pub fn zoom_at(&mut self, sx: f64, sy: f64, factor: f64) {
        let current_target = match self.motion {
            Motion::Anchored { zoom, .. } => zoom,
            _ => self.zoom,
        };
        let zoom = (current_target * factor).clamp(self.min_zoom(), MAX_ZOOM);
        self.motion = Motion::Anchored {
            zoom,
            anchor: self.screen_to_world(sx, sy),
            screen: (sx, sy),
        };
    }

    /// Ease to a centre and zoom. `rate` is the easing speed (1/s).
    pub fn glide_to(&mut self, cx: f64, cy: f64, zoom: f64, rate: f64) {
        self.motion = Motion::Glide {
            cx,
            cy,
            zoom: zoom.clamp(self.min_zoom(), MAX_ZOOM),
            rate,
        };
    }

    pub fn set_view(&mut self, cx: f64, cy: f64, zoom: f64) {
        self.cx = cx;
        self.cy = cy;
        self.zoom = zoom.clamp(self.min_zoom(), MAX_ZOOM);
        self.motion = Motion::Still;
        self.clamp();
    }

    pub fn is_moving(&self) -> bool {
        !matches!(self.motion, Motion::Still)
    }

    pub fn stop(&mut self) {
        self.motion = Motion::Still;
    }

    /// Advance easing by `dt` seconds.
    pub fn update(&mut self, dt: f64) {
        match self.motion {
            Motion::Still => {}
            Motion::Anchored {
                zoom,
                anchor,
                screen,
            } => {
                let k = 1.0 - (-dt * 14.0).exp();
                self.zoom = (self.zoom.ln() + (zoom.ln() - self.zoom.ln()) * k).exp();
                if (self.zoom / zoom - 1.0).abs() < 1e-3 {
                    self.zoom = zoom;
                    self.motion = Motion::Still;
                }
                self.cx = anchor.0 - (screen.0 - self.w / 2.0) / self.zoom;
                self.cy = anchor.1 - (screen.1 - self.h / 2.0) / self.zoom;
            }
            Motion::Glide { cx, cy, zoom, rate } => {
                let k = 1.0 - (-dt * rate).exp();
                self.cx += (cx - self.cx) * k;
                self.cy += (cy - self.cy) * k;
                self.zoom = (self.zoom.ln() + (zoom.ln() - self.zoom.ln()) * k).exp();
                if (self.cx - cx).abs() < 0.01
                    && (self.cy - cy).abs() < 0.01
                    && (self.zoom / zoom - 1.0).abs() < 1e-3
                {
                    self.motion = Motion::Still;
                }
            }
        }
        self.clamp();
    }

    fn clamp(&mut self) {
        let margin_x = (self.w / self.zoom) * 0.35;
        let margin_y = (self.h / self.zoom) * 0.35;
        self.cx = self.cx.clamp(-margin_x, self.map_w + margin_x);
        self.cy = self.cy.clamp(-margin_y, self.map_h + margin_y);
    }
}

fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_toward_pointer_keeps_the_point_under_it() {
        let mut c = Camera::new(256.0, 256.0, 1000.0, 800.0);
        c.set_view(128.0, 128.0, 4.0);
        let (sx, sy) = (700.0, 200.0);
        let before = c.screen_to_world(sx, sy);
        c.zoom_at(sx, sy, 3.0);
        for _ in 0..120 {
            c.update(1.0 / 60.0);
            let now = c.screen_to_world(sx, sy);
            assert!((now.0 - before.0).abs() < 1e-6 && (now.1 - before.1).abs() < 1e-6);
        }
        assert!((c.zoom - 12.0).abs() < 1e-6);
    }

    #[test]
    fn bands_cross_fade() {
        let mut c = Camera::new(1024.0, 1024.0, 1000.0, 800.0);
        c.set_view(128.0, 128.0, 0.9);
        assert_eq!(c.band(), Band::Far);
        assert!(c.band_weights()[0] > 0.99);
        c.set_view(128.0, 128.0, 5.0);
        assert_eq!(c.band(), Band::Mid);
        c.set_view(128.0, 128.0, 20.0);
        assert_eq!(c.band(), Band::Near);
        let w = c.band_weights();
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn camera_stays_near_the_map() {
        let mut c = Camera::new(256.0, 256.0, 1000.0, 800.0);
        c.set_view(128.0, 128.0, 10.0);
        c.pan_by(1e7, 1e7);
        assert!(c.cx >= -100.0 && c.cy >= -100.0);
    }
}
