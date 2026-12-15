use crate::sim::MAP_SIZE;
use glam::Vec2;

/// 2D camera. `zoom` is physical pixels per meter; `viewport` is in physical pixels.
#[derive(Clone, Copy)]
pub struct Camera {
    pub center: Vec2,
    pub zoom: f32,
    pub viewport: Vec2,
    /// Screen rectangle not covered by UI panels (physical px).
    pub free_min: Vec2,
    pub free_max: Vec2,
    /// Side of the map, m.
    pub map: f32,
}

/// Furthest out on a map no bigger than the least one; on bigger maps, as
/// much further as it takes to see as much of it.
pub const MIN_ZOOM: f32 = 0.35;
pub const MAX_ZOOM: f32 = 90.0;
/// How many meters of map are visible across the screen when the game starts.
pub const START_VIEW_M: f32 = 90.0;

impl Camera {
    pub fn new(viewport: Vec2) -> Self {
        let mut c =
            Self { center: Vec2::splat(MAP_SIZE * 0.5), zoom: 1.0, viewport, free_min: Vec2::ZERO, free_max: viewport, map: MAP_SIZE };
        c.fit(MAP_SIZE, MAP_SIZE);
        c
    }

    /// Show the whole battlefield, `size` across in the middle of a map `map` across.
    pub fn fit(&mut self, size: f32, map: f32) {
        self.map = map;
        let usable = (self.free_max - self.free_min).max(Vec2::splat(64.0));
        self.zoom = (usable.x.min(usable.y) / (size.clamp(1.0, self.map) * 1.04)).clamp(self.min_zoom(), MAX_ZOOM);
        let screen_mid = self.free_min + usable * 0.5;
        self.center = Vec2::splat(self.map * 0.5) - (screen_mid - self.viewport * 0.5) / self.zoom;
    }

    /// Starting view: zoomed in on the middle of the map.
    pub fn home(&mut self) {
        let usable = (self.free_max - self.free_min).max(Vec2::splat(64.0));
        self.zoom = (usable.x / START_VIEW_M).clamp(self.min_zoom(), MAX_ZOOM);
        self.look_at(Vec2::splat(self.map * 0.5));
    }

    /// Put world point `p` in the middle of the visible map area.
    pub fn look_at(&mut self, p: Vec2) {
        self.center = p - (self.free_center() - self.viewport * 0.5) / self.zoom;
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
        self.zoom = (self.zoom * factor).clamp(self.min_zoom(), MAX_ZOOM);
        let after = self.screen_to_world(px);
        self.center += before - after;
        self.clamp();
    }

    /// Center of the visible map area (between the panels), in physical px.
    pub fn free_center(&self) -> Vec2 {
        (self.free_min + self.free_max) * 0.5
    }

    pub fn pan_pixels(&mut self, delta_px: Vec2) {
        self.center -= delta_px / self.zoom;
        self.clamp();
    }

    pub fn min_zoom(&self) -> f32 {
        MIN_ZOOM * (MAP_SIZE / self.map).min(1.0)
    }

    pub fn clamp(&mut self) {
        let margin = self.map * 0.25;
        self.center = self.center.clamp(Vec2::splat(-margin), Vec2::splat(self.map + margin));
    }
}
