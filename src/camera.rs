use crate::sim::MAP_SIZE;
use glam::Vec2;

/// 2D camera. `zoom` is physical pixels per meter; `viewport` is in physical pixels.
#[derive(Clone, Copy)]
pub struct Camera {
    pub center: Vec2,
    pub zoom: f32,
    pub viewport: Vec2,
    /// Screen area covered by UI panels on the left / top (physical px).
    pub inset: Vec2,
}

pub const MIN_ZOOM: f32 = 0.35;
pub const MAX_ZOOM: f32 = 90.0;

impl Camera {
    pub fn new(viewport: Vec2) -> Self {
        let mut c = Self { center: Vec2::splat(MAP_SIZE * 0.5), zoom: 1.0, viewport, inset: Vec2::ZERO };
        c.fit();
        c
    }

    pub fn fit(&mut self) {
        let usable = (self.viewport - self.inset).max(Vec2::splat(64.0));
        self.zoom = (usable.x.min(usable.y) / (MAP_SIZE * 1.04)).clamp(MIN_ZOOM, MAX_ZOOM);
        let screen_mid = self.inset + usable * 0.5;
        self.center = Vec2::splat(MAP_SIZE * 0.5) - (screen_mid - self.viewport * 0.5) / self.zoom;
    }

    pub fn screen_to_world(&self, px: Vec2) -> Vec2 {
        (px - self.viewport * 0.5) / self.zoom + self.center
    }

    pub fn world_to_screen(&self, p: Vec2) -> Vec2 {
        (p - self.center) * self.zoom + self.viewport * 0.5
    }

    /// Zoom by `factor`, keeping the world point under `px` fixed.
    pub fn zoom_at(&mut self, px: Vec2, factor: f32) {
        let before = self.screen_to_world(px);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let after = self.screen_to_world(px);
        self.center += before - after;
        self.clamp();
    }

    pub fn pan_pixels(&mut self, delta_px: Vec2) {
        self.center -= delta_px / self.zoom;
        self.clamp();
    }

    pub fn clamp(&mut self) {
        let margin = MAP_SIZE * 0.25;
        self.center = self.center.clamp(Vec2::splat(-margin), Vec2::splat(MAP_SIZE + margin));
    }
}
