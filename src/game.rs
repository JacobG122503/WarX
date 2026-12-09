//! Game state: tools, battle phases, input -> world edits, sim stepping.

use crate::camera::Camera;
use crate::scenarios;
use crate::sim::world::Snapshot;
use crate::sim::{Kind, Tile, World, MAP_SIZE};
use glam::Vec2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Troop(Kind),
    Defense(Tile),
    Erase,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceMode {
    Formation,
    Brush,
    Single,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Setup,
    Running,
    Paused,
}

#[derive(Clone, Copy)]
pub struct Drag {
    pub start: Vec2,
    pub last: Vec2,
}

#[derive(Default, Clone, Copy)]
pub struct PanKeys {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
}

pub struct Game {
    pub world: World,
    pub cam: Camera,
    pub tool: Tool,
    pub team: u8,
    pub place_mode: PlaceMode,
    pub wall_line: bool,
    pub spacing: f32,
    pub brush_radius: f32,
    pub brush_rate: u32,
    pub wall_radius: f32,
    pub phase: Phase,
    pub speed: f32,
    snapshot: Option<Snapshot>,
    pub drag: Option<Drag>,
    pub mouse_px: Vec2,
    pub mouse_world: Vec2,
    pub pointer_over_ui: bool,
    pub panning: bool,
    pub pan_keys: PanKeys,
    pub time: f32,
    pub initial_teams: u32,
    pub winner: Option<Option<u8>>,
    pub toast: Option<(String, f32)>,
    pub show_help: bool,
    /// Frames left during which the camera re-fits the map (panel sizes settle
    /// over egui's first few frames).
    pub fit_frames: u32,
    pub show_left: bool,
    pub show_right: bool,
    rng: fastrand::Rng,
}

impl Game {
    pub fn new(viewport: Vec2) -> Self {
        Self {
            world: World::new(),
            cam: Camera::new(viewport),
            tool: Tool::Troop(Kind::Infantry),
            team: 0,
            place_mode: PlaceMode::Formation,
            wall_line: true,
            spacing: 1.3,
            brush_radius: 8.0,
            brush_rate: 30,
            wall_radius: 1.2,
            phase: Phase::Setup,
            speed: 1.0,
            snapshot: None,
            drag: None,
            mouse_px: Vec2::ZERO,
            mouse_world: Vec2::ZERO,
            pointer_over_ui: false,
            panning: false,
            pan_keys: PanKeys::default(),
            time: 0.0,
            initial_teams: 0,
            winner: None,
            toast: None,
            show_help: true,
            fit_frames: 4,
            show_left: true,
            show_right: true,
            rng: fastrand::Rng::new(),
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 2.5));
    }

    // ------------------------------------------------------------------ phases

    pub fn start_or_toggle(&mut self) {
        match self.phase {
            Phase::Setup => {
                self.world.recount();
                let teams = self.world.present.count_ones();
                if teams < 2 {
                    self.toast("Place troops for at least two teams first");
                    return;
                }
                self.snapshot = Some(self.world.snapshot());
                self.initial_teams = teams;
                self.winner = None;
                self.phase = Phase::Running;
                self.show_help = false;
            }
            Phase::Running => self.phase = Phase::Paused,
            Phase::Paused => self.phase = Phase::Running,
        }
    }

    /// Back to the moment "Start Battle" was pressed.
    pub fn reset(&mut self) {
        if let Some(s) = &self.snapshot {
            self.world.restore(s);
        }
        self.phase = Phase::Setup;
        self.winner = None;
    }

    pub fn clear(&mut self) {
        self.world.clear_all();
        self.snapshot = None;
        self.phase = Phase::Setup;
        self.winner = None;
    }

    pub fn load_demo(&mut self) {
        self.clear();
        scenarios::demo(&mut self.world);
        let n = self.world.units.len();
        self.toast(format!("Siege demo loaded: {} troops", fmt_num(n)));
    }

    pub fn load_stress(&mut self, per_team: usize) {
        self.clear();
        scenarios::stress(&mut self.world, per_team);
        let n = self.world.units.len();
        self.toast(format!("4-way battle loaded: {} troops", fmt_num(n)));
    }

    // ------------------------------------------------------------------ input

    pub fn mouse_moved(&mut self, px: Vec2) {
        if self.panning {
            let d = px - self.mouse_px;
            self.cam.pan_pixels(d);
        }
        self.mouse_px = px;
        self.mouse_world = self.cam.screen_to_world(px);
    }

    pub fn left_pressed(&mut self) {
        let p = self.mouse_world;
        self.drag = Some(Drag { start: p, last: p });
        match self.tool {
            Tool::Troop(kind) if self.place_mode == PlaceMode::Single => {
                let f = self.default_facing(p);
                self.world.spawn(kind, self.team, p, f);
            }
            Tool::Defense(t) if !self.wall_line => self.world.walls.paint(p, self.wall_radius, t),
            Tool::Erase => self.world.erase(p, self.brush_radius, true, true),
            _ => {}
        }
    }

    pub fn left_released(&mut self) {
        let Some(d) = self.drag.take() else { return };
        let end = self.mouse_world;
        match self.tool {
            Tool::Troop(kind) if self.place_mode == PlaceMode::Formation => {
                let f = self.default_facing((d.start + end) * 0.5);
                let n = if d.start.distance(end) < 0.5 {
                    self.world.spawn(kind, self.team, end, f) as usize
                } else {
                    scenarios::fill_rect(&mut self.world, kind, self.team, d.start, end, self.spacing, f)
                };
                if n > 1 {
                    self.toast(format!("+{} {}", fmt_num(n), kind.name()));
                }
            }
            Tool::Defense(t) if self.wall_line => {
                self.world.walls.paint_line(d.start, end, self.wall_radius, t);
            }
            _ => {}
        }
    }

    pub fn scroll(&mut self, lines: f32) {
        self.zoom_by(1.2f32.powf(lines), self.mouse_px);
    }

    pub fn zoom_by(&mut self, factor: f32, at_px: Vec2) {
        self.cam.zoom_at(at_px, factor);
        self.mouse_world = self.cam.screen_to_world(self.mouse_px);
    }

    fn default_facing(&self, p: Vec2) -> Vec2 {
        // Face the nearest enemy army if there is one, else the map center.
        let mut best = None;
        let mut bd = f32::MAX;
        for t in 0..crate::sim::MAX_TEAMS {
            if t as u8 == self.team {
                continue;
            }
            if let Some(c) = self.world.centroids[t] {
                let d = c.distance_squared(p);
                if d < bd {
                    bd = d;
                    best = Some(c);
                }
            }
        }
        let target = best.unwrap_or(Vec2::splat(MAP_SIZE * 0.5));
        (target - p).try_normalize().unwrap_or(Vec2::X)
    }

    // ------------------------------------------------------------------ per frame

    pub fn update(&mut self, dt: f32) {
        self.time += dt;
        if let Some((_, t)) = &mut self.toast {
            *t -= dt;
            if *t <= 0.0 {
                self.toast = None;
            }
        }

        // Keyboard panning (speed scales with zoom so it feels constant on screen).
        let mut pan = Vec2::ZERO;
        if self.pan_keys.up {
            pan.y += 1.0;
        }
        if self.pan_keys.down {
            pan.y -= 1.0;
        }
        if self.pan_keys.left {
            pan.x += 1.0;
        }
        if self.pan_keys.right {
            pan.x -= 1.0;
        }
        if pan != Vec2::ZERO {
            self.cam.pan_pixels(pan * 900.0 * dt);
            self.mouse_world = self.cam.screen_to_world(self.mouse_px);
        }

        // Continuous tools while the left button is held.
        if let Some(mut d) = self.drag {
            let p = self.mouse_world;
            match self.tool {
                Tool::Troop(kind) if self.place_mode == PlaceMode::Brush => {
                    let f = self.default_facing(p);
                    let r = self.brush_radius;
                    for _ in 0..self.brush_rate {
                        let a = self.rng.f32() * std::f32::consts::TAU;
                        let rr = r * self.rng.f32().sqrt();
                        let q = p + Vec2::from_angle(a) * rr;
                        self.world.spawn(kind, self.team, q, f);
                    }
                }
                Tool::Defense(t) if !self.wall_line => {
                    self.world.walls.paint_line(d.last, p, self.wall_radius, t);
                }
                Tool::Erase => {
                    self.world.erase(p, self.brush_radius, true, true);
                }
                _ => {}
            }
            d.last = p;
            self.drag = Some(d);
        }

        // Simulation.
        if self.phase == Phase::Running {
            let frame_dt = dt.min(1.0 / 30.0);
            if self.speed <= 1.0 {
                self.world.step(frame_dt * self.speed);
            } else {
                for _ in 0..(self.speed as usize) {
                    self.world.step(frame_dt);
                }
            }
            if self.winner.is_none() && self.initial_teams >= 2 && self.world.present.count_ones() <= 1 {
                let w = if self.world.present == 0 { None } else { Some(self.world.present.trailing_zeros() as u8) };
                self.winner = Some(w);
            }
        } else {
            self.world.recount();
        }
    }
}

pub fn fmt_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
