//! Game state: tools, battle phases, input -> world edits, sim stepping.

use crate::camera::Camera;
use crate::scenarios;
use crate::sim::forts::{Fort, Gate};
use crate::sim::world::pilot::{self, Button, Hands};
use crate::sim::world::Snapshot;
use crate::sim::walls::is_defense;
use crate::sim::{Kind, Tile, World};
use glam::Vec2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// Nothing selected: left drag pans the map.
    None,
    Troop(Kind),
    Defense(Tile),
    Fort,
    Erase,
    /// Click or drag a box to pick troops, then change them as if placing them anew.
    Edit,
    /// Click a troop to place more just like it.
    Duplicate,
    /// A click lays one, a drag a row of them.
    Mine,
}

/// Mines along a dragged row are this far apart, m.
pub const MINE_ROW: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceMode {
    /// Drag a rectangle; fill it with a grid of troops.
    Box,
    /// Drag a rectangle; fill it with separate square blocks of troops.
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

/// Where a button is held down: it's let go once neither holds it any more.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Held {
    Mouse = 0,
    Key = 1,
}

/// The player's side of controlling a troop.
#[derive(Default)]
struct Controls {
    /// By `Held`, then by `Button`.
    held: [[bool; 4]; 2],
    /// Pressed since the last battle update, even if let go again already.
    tapped: [bool; 4],
    run: bool,
    /// Flash: Flashtime is on, and how far time has slowed down for it (0 to 1).
    flashtime: bool,
    slowed: f32,
    /// Looking through the scope or binoculars, and how far the view has
    /// moved over because of that.
    scoped: bool,
    lean: Vec2,
    /// After a jump across the map: how far the view is still behind.
    behind: Vec2,
    last_at: Option<Vec2>,
    /// Zooming in to this.
    zoom_to: Option<f32>,
}

/// Time goes by this much slower in Flashtime: Mach 2 comes to 20 m/s on the
/// screen, and bullets crawl.
const FLASHTIME: f32 = 0.03;
/// With the scope up, the view moves over by this many times the cursor's
/// distance from the middle.
const SCOPE: f32 = 1.6;
/// Taking over a troop from further out than this zooms in to this many meters
/// of map across the screen.
const CONTROL_VIEW: f32 = 110.0;
/// The view catches up with jumps longer than this, m.
const JUMP: f32 = 6.0;

/// Undo history depth, and a rough memory ceiling for it.
const MAX_HISTORY: usize = 60;
const MAX_HISTORY_BYTES: usize = 600 << 20;

/// Shortest and longest stretch of real time one battle update covers: 60 a
/// second on a 120 Hz screen, one per frame when frames are slower than that.
const UPDATE_EVERY: f32 = 0.0125;
const MAX_UPDATE: f32 = 1.0 / 30.0;

pub struct Game {
    pub world: World,
    pub cam: Camera,
    pub tool: Tool,
    pub team: u8,
    pub place_mode: PlaceMode,
    pub wall_line: bool,
    pub spacing: f32,
    /// Troops placed know where the enemy is from the start.
    pub intel: bool,
    /// Troops placed defend the nearest flag of their color.
    pub defend: bool,
    /// Barracks placed turn out a troop every so many seconds, and stop while this
    /// many of them are alive (NONE: never).
    pub barracks_every: f32,
    pub barracks_cap: u32,
    /// Troop carriers placed take this many troops.
    pub carrier_load: u32,
    /// Scouts placed only tell where they last saw the enemy.
    pub last_seen: bool,
    /// What barracks and carriers placed come filled with: copied from one
    /// with the Duplicate tool, EMPTY_GARRISON otherwise.
    pub fill: u8,
    /// The terrain editor: what it makes, and whether it's open.
    pub terrain: crate::sim::terrain::Settings,
    pub terrain_open: bool,
    pub fort: Fort,
    pub fort_gate: Gate,
    /// Troops along each side of a Formation-mode block.
    pub block: u32,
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
    controls: Controls,
    pub time: f32,
    pub initial_teams: u32,
    pub winner: Option<Option<u8>>,
    /// False after the win banner is dismissed by editing, until two teams are
    /// on the field again (so it doesn't pop straight back up).
    winner_armed: bool,
    pub toast: Option<(String, f32)>,
    /// Frames left during which the camera re-fits the map (panel sizes settle
    /// over egui's first few frames).
    pub fit_frames: u32,
    /// Real seconds not yet played out in the battle, since the last update
    /// (counting that frame), and that it covered.
    owed: f32,
    since_update: f32,
    update_len: f32,
    pub show_left: bool,
    pub show_right: bool,
    /// Shows what the side being placed knows: the enemy it has seen, and
    /// the walls it hasn't.
    pub show_intel: bool,
    /// Startup view: whole map (true) or zoomed in on the middle (false).
    pub start_fit_whole_map: bool,
    pub muted: bool,
    /// Frames per second for the top-bar counter, refreshed once a second.
    pub fps: f32,
    fps_frames: u32,
    fps_time: f32,
    /// Shift held: keep the tool selected after placing.
    keep_tool: bool,
    /// Something was placed with the current tool while Shift was held, so
    /// letting go of Shift puts the tool away.
    placed_kept: bool,
    /// Panning with the left button (no tool selected).
    left_panning: bool,
    /// Where (screen px) the current left press began: a press that barely
    /// moves with no tool selected is a click, which picks a unit to follow.
    press_px: Vec2,
    /// Name typed in the "save preset" box.
    pub preset_name: String,
    /// Saved preset names on disk.
    pub presets: Vec<String>,
    /// Preset awaiting a second click to confirm deletion.
    pub pending_delete: Option<String>,
    /// Setup-phase edit history: layouts before each edit / after each undo.
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    /// (troop count, walls version, world rev) when the current mouse edit
    /// began, to drop history entries for clicks that changed nothing.
    edit_start: Option<(usize, u64, u64)>,
    /// The last change made to the troops picked with the Edit tool: more of
    /// the same sort go in the same history entry.
    last_change: Option<crate::sim::world::edit::Change>,
    rng: fastrand::Rng,
}

impl Game {
    pub fn new(viewport: Vec2) -> Self {
        Self {
            world: World::new(),
            cam: Camera::new(viewport),
            tool: Tool::None,
            team: 0,
            place_mode: PlaceMode::Box,
            wall_line: true,
            spacing: 1.3,
            intel: true,
            defend: false,
            barracks_every: 1.0,
            barracks_cap: crate::sim::NONE,
            carrier_load: 10,
            fill: crate::sim::world::EMPTY_GARRISON,
            last_seen: false,
            terrain: Default::default(),
            terrain_open: false,
            fort: Fort::Simple,
            fort_gate: Gate::Down,
            block: 8,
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
            controls: Controls::default(),
            time: 0.0,
            initial_teams: 0,
            winner: None,
            winner_armed: true,
            toast: None,
            fit_frames: 4,
            owed: 0.0,
            since_update: 0.0,
            update_len: 0.0,
            show_left: true,
            show_right: true,
            show_intel: false,
            start_fit_whole_map: false,
            muted: false,
            fps: 0.0,
            fps_frames: 0,
            fps_time: 0.0,
            keep_tool: false,
            placed_kept: false,
            left_panning: false,
            press_px: Vec2::ZERO,
            preset_name: String::new(),
            presets: crate::presets::list(),
            pending_delete: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            edit_start: None,
            last_change: None,
            rng: fastrand::Rng::new(),
        }
    }

    /// Count frames; the displayed rate updates once a second so it's readable.
    /// Nothing happens in the game that would change the picture or the sound,
    /// except in response to input.
    pub fn at_rest(&self) -> bool {
        let k = &self.pan_keys;
        self.phase != Phase::Running
            && self.drag.is_none()
            && self.toast.is_none()
            && self.fit_frames == 0
            && !(k.up || k.down || k.left || k.right)
    }

    pub fn note_frame(&mut self, dt: f32) {
        self.fps_frames += 1;
        self.fps_time += dt;
        if self.fps_time >= 1.0 {
            self.fps = self.fps_frames as f32 / self.fps_time;
            self.fps_frames = 0;
            self.fps_time = 0.0;
        }
    }

    pub fn effective_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            1.0
        }
    }

    /// Pick a tool; picking the one already selected puts it away.
    pub fn select(&mut self, tool: Tool) {
        self.tool = if self.tool == tool { Tool::None } else { tool };
        self.fill = crate::sim::world::EMPTY_GARRISON;
        self.placed_kept = false;
        self.finish_edit();
        self.drag = None;
    }

    /// Change every troop picked with the Edit tool.
    pub fn edit(&mut self, change: crate::sim::world::edit::Change) {
        let more = self.last_change.is_some_and(|c| c.same_sort(change));
        let before = (self.phase == Phase::Setup && !more).then(|| self.world.snapshot());
        let n = self.world.edit(change);
        if n == 0 {
            return;
        }
        if let Some(s) = before {
            self.push_undo(s);
            self.redo_stack.clear();
        }
        self.last_change = Some(change);
        if let crate::sim::world::edit::Change::Team(t) = change {
            self.toast(format!("{} → {}", fmt_num(n), crate::sim::TEAM_NAMES[t as usize]));
        }
    }

    /// After a placement: back to "nothing selected" unless Shift is held.
    fn placed(&mut self) {
        if self.keep_tool {
            self.placed_kept = true;
        } else {
            self.tool = Tool::None;
            self.placed_kept = false;
        }
    }

    /// Shift pressed or released. Releasing it after placing something puts
    /// the tool away; mid-drag, that waits for the drag to finish.
    pub fn set_keep_tool(&mut self, held: bool) {
        self.keep_tool = held;
        if !held && self.placed_kept && self.drag.is_none() {
            self.tool = Tool::None;
            self.placed_kept = false;
        }
    }

    /// The eraser box being dragged right now, if any.
    pub fn erase_preview(&self) -> Option<(Vec2, Vec2)> {
        let d = self.drag?;
        matches!(self.tool, Tool::Erase | Tool::Edit).then_some((d.start, self.mouse_world))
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
            }
            Phase::Running => self.phase = Phase::Paused,
            Phase::Paused => self.phase = Phase::Running,
        }
    }

    // ------------------------------------------------------------------ undo / redo

    pub fn can_undo(&self) -> bool {
        self.phase == Phase::Setup && !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.phase == Phase::Setup && !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self) {
        self.finish_edit();
        if !self.can_undo() {
            return;
        }
        let prev = self.undo_stack.pop().unwrap();
        self.redo_stack.push(self.world.snapshot());
        self.world.restore(&prev);
        self.drag = None;
    }

    pub fn redo(&mut self) {
        self.finish_edit();
        if !self.can_redo() {
            return;
        }
        let next = self.redo_stack.pop().unwrap();
        self.undo_stack.push(self.world.snapshot());
        self.world.restore(&next);
        self.drag = None;
    }

    fn push_undo(&mut self, s: Snapshot) {
        self.undo_stack.push(s);
        let mut bytes: usize = self.undo_stack.iter().map(|s| s.approx_bytes()).sum();
        while self.undo_stack.len() > 1 && (self.undo_stack.len() > MAX_HISTORY || bytes > MAX_HISTORY_BYTES) {
            bytes -= self.undo_stack.remove(0).approx_bytes();
        }
    }

    /// Before replacing the whole layout (clear, load preset): remember the
    /// setup layout (during a battle, the one the battle started from).
    fn checkpoint_layout(&mut self) {
        let s = if self.phase == Phase::Setup { Some(self.world.snapshot()) } else { self.snapshot.clone() };
        if let Some(s) = s {
            self.push_undo(s);
            self.redo_stack.clear();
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

    /// Everything off the battlefield but the lay of the land.
    pub fn clear(&mut self) {
        let w = &self.world;
        if !w.units.is_empty() || !w.mines.is_empty() || w.walls.tile.iter().any(|&t| is_defense(t)) || self.phase != Phase::Setup {
            self.checkpoint_layout();
        }
        self.world.clear_keep_terrain();
        self.snapshot = None;
        self.phase = Phase::Setup;
        self.winner = None;
    }

    /// Blank map and all: for the demos, which are laid out on open ground.
    fn wipe(&mut self) {
        self.clear();
        self.world.clear_all();
    }

    /// A new map from the editor's settings, or a blank one. Everything on
    /// the old one goes (undo brings it back).
    pub fn make_terrain(&mut self, blank: bool) {
        self.checkpoint_layout();
        self.world.apply_terrain((!blank).then_some(self.terrain));
        self.snapshot = None;
        self.phase = Phase::Setup;
        self.winner = None;
        self.terrain_open = false;
        self.fit_frames = 2;
        self.start_fit_whole_map = true;
    }

    pub fn can_save_preset(&self) -> bool {
        self.phase == Phase::Setup && !crate::presets::sanitize(&self.preset_name).is_empty()
    }

    pub fn save_preset(&mut self) {
        if self.phase != Phase::Setup {
            self.toast("Reset the battle first: presets save the starting layout");
            return;
        }
        let name = crate::presets::sanitize(&self.preset_name);
        if name.is_empty() {
            self.toast("Type a name for the preset first");
            return;
        }
        let overwrite = crate::presets::exists(&name);
        match crate::presets::save(&name, &self.world) {
            Ok(()) => {
                self.presets = crate::presets::list();
                self.preset_name.clear();
                let n = self.world.units.len();
                let verb = if overwrite { "Updated" } else { "Saved" };
                self.toast(format!("{verb} preset \"{name}\" ({} troops)", fmt_num(n)));
            }
            Err(e) => self.toast(format!("Couldn't save preset: {e}")),
        }
    }

    pub fn load_preset(&mut self, name: &str) {
        self.checkpoint_layout();
        self.snapshot = None;
        self.phase = Phase::Setup;
        self.winner = None;
        match crate::presets::load(name, &mut self.world) {
            Ok(n) => {
                self.toast(format!("Loaded \"{name}\" ({} troops)", fmt_num(n)));
            }
            Err(e) => self.toast(format!("Couldn't load preset: {e}")),
        }
    }

    pub fn delete_preset(&mut self, name: &str) {
        match crate::presets::delete(name) {
            Ok(()) => self.toast(format!("Deleted preset \"{name}\"")),
            Err(e) => self.toast(format!("Couldn't delete preset: {e}")),
        }
        self.presets = crate::presets::list();
        self.pending_delete = None;
    }

    pub fn load_demo(&mut self) {
        self.wipe();
        scenarios::demo(&mut self.world);
        let n = self.world.units.len();
        self.toast(format!("Siege demo loaded: {} troops", fmt_num(n)));
    }

    pub fn load_stress(&mut self, per_team: usize) {
        self.wipe();
        scenarios::stress(&mut self.world, per_team);
        let n = self.world.units.len();
        self.toast(format!("4-way battle loaded: {} troops", fmt_num(n)));
    }

    /// The formation box being dragged right now, if any (for the ghost preview).
    pub fn formation_preview(&self) -> Option<scenarios::FormationPreview> {
        let d = self.drag?;
        let (a, b) = (d.start, self.mouse_world);
        let Tool::Troop(kind) = self.tool else { return None };
        if kind.is_building() || a.distance(b) < 0.5 {
            return None;
        }
        let block = match self.place_mode {
            PlaceMode::Box => 0,
            PlaceMode::Formation => self.block.max(1),
            _ => return None,
        };
        let facing = self.default_facing((a + b) * 0.5);
        Some(scenarios::FormationPreview { kind, team: self.team, a, b, spacing: self.spacing, block, facing })
    }

    /// The unit the camera is following, if any.
    pub fn followed(&self) -> Option<&crate::sim::world::Unit> {
        let f = self.world.follow;
        (f != crate::sim::NONE).then(|| self.world.units.get(f as usize)).flatten()
    }

    pub fn stop_following(&mut self) {
        if self.world.hands.is_some() {
            self.let_go();
        }
        self.world.follow = crate::sim::NONE;
    }

    // ------------------------------------------------------------------ control

    pub fn can_take_control(&self) -> bool {
        self.world.hands.is_none() && self.followed().is_some_and(|u| pilot::can_control(u.kind))
    }

    /// The unit the player controls, if any.
    pub fn controlled(&self) -> Option<&crate::sim::world::Unit> {
        self.world.hands.and_then(|_| self.followed())
    }

    /// Play as the followed troop. Gets the battle going if it isn't.
    pub fn take_control(&mut self) {
        if !self.can_take_control() {
            return;
        }
        if self.phase != Phase::Running {
            self.start_or_toggle();
        }
        if self.phase != Phase::Running {
            return;
        }
        self.select(Tool::None);
        self.speed = 1.0;
        self.toast = None;
        self.controls = Controls::default();
        let wide = (self.cam.free_max.x - self.cam.free_min.x).max(64.0);
        self.controls.zoom_to = Some(wide / CONTROL_VIEW).filter(|z| *z > self.cam.zoom);
        self.world.score = Default::default();
        self.world.immortal = false;
        self.world.hands = Some(Hands { aim: self.mouse_world, ..Default::default() });
    }

    /// Leave the troop to itself again, but keep following it.
    pub fn let_go(&mut self) {
        self.world.hands = None;
        self.world.immortal = false;
        self.controls = Controls::default();
        // Or the keys still held would move the map away.
        self.pan_keys = PanKeys::default();
    }

    /// Nothing is held down any more (the window lost the keyboard).
    pub fn release_all(&mut self) {
        self.pan_keys = PanKeys::default();
        self.controls.held = Default::default();
        self.controls.run = false;
    }

    /// One of the controlled troop's buttons went down or up.
    pub fn press(&mut self, b: Button, by: Held, down: bool) {
        self.controls.held[by as usize][b as usize] = down;
        if !down || self.phase != Phase::Running {
            return;
        }
        self.controls.tapped[b as usize] = true;
        if b == Button::Alt && self.controlled().is_some_and(|u| matches!(u.kind, Kind::Sniper | Kind::Scout)) {
            self.controls.scoped = !self.controls.scoped;
        }
        if b == Button::F && self.controlled().is_some_and(|u| u.kind == Kind::Flash) {
            self.controls.flashtime = !self.controls.flashtime;
        }
    }

    pub fn set_run(&mut self, held: bool) {
        self.controls.run = held;
    }

    pub fn scoped(&self) -> bool {
        self.controls.scoped
    }

    pub fn flashtime(&self) -> bool {
        self.controls.flashtime
    }

    /// How far time has slowed down, 0 to 1.
    pub fn slowed(&self) -> f32 {
        self.controls.slowed
    }

    /// Battle seconds per second, at 1x speed.
    pub fn time_scale(&self) -> f32 {
        FLASHTIME.powf(self.controls.slowed)
    }

    /// In Flashtime the world only moves at its own pace while he's running flat out.
    fn bend_time(&mut self, dt: f32) {
        let k = &self.pan_keys;
        let moving = k.up != k.down || k.left != k.right;
        let c = &mut self.controls;
        let slow = c.flashtime && !(c.run && moving);
        let to = slow as i32 as f32;
        c.slowed += (to - c.slowed) * (1.0 - (-dt * 14.0).exp());
        if (to - c.slowed).abs() < 0.002 {
            c.slowed = to;
        }
    }

    /// What the player wants, for the next battle update.
    fn hands(&mut self) -> Hands {
        let k = &self.pan_keys;
        let axis = |plus: bool, minus: bool| plus as i32 as f32 - minus as i32 as f32;
        let tapped = std::mem::take(&mut self.controls.tapped);
        let [a, b] = self.controls.held;
        Hands {
            go: Vec2::new(axis(k.right, k.left), axis(k.down, k.up)).normalize_or_zero(),
            aim: self.mouse_world,
            held: std::array::from_fn(|i| tapped[i] || a[i] || b[i]),
            run: self.controls.run,
            flashtime: self.controls.flashtime,
            pace: 1.0 / self.time_scale(),
        }
    }

    /// Keep the view on the controlled troop, which is at `at`.
    fn watch(&mut self, at: Vec2, dt: f32) {
        let c = &mut self.controls;
        if let Some(to) = c.zoom_to {
            self.cam.zoom += (to - self.cam.zoom) * (1.0 - (-dt * 6.0).exp());
            if self.cam.zoom > to * 0.99 {
                c.zoom_to = None;
            }
        }
        // By where the cursor is on the screen, so the view doesn't chase itself.
        let off = (self.mouse_px - self.cam.free_center()) / self.cam.zoom;
        let want = if c.scoped { off * SCOPE } else { Vec2::ZERO };
        c.lean += (want - c.lean) * (1.0 - (-dt * 10.0).exp());
        let moved = at - c.last_at.replace(at).unwrap_or(at);
        // Flash is all over the place: a view right on him would shake.
        if moved.length() > JUMP || self.world.units.get(self.world.follow as usize).is_some_and(|u| u.kind == Kind::Flash) {
            c.behind -= moved;
        }
        c.behind *= (-dt * 12.0).exp();
        // Never so far that the troop leaves the screen.
        let most = (self.cam.free_max - self.cam.free_min).min_element().max(64.0) * 0.3 / self.cam.zoom;
        c.behind = c.behind.clamp_length_max(most);
        self.cam.look_at(at + c.lean + c.behind);
    }

    /// Follow the unit under the cursor (a click with nothing selected).
    /// The troop under `p`, with a few pixels to spare.
    pub fn unit_near(&self, p: Vec2) -> Option<usize> {
        let slack = 8.0 / self.cam.zoom;
        let mut best = None;
        let mut bd = f32::MAX;
        for (i, u) in self.world.units.iter().enumerate() {
            let r = u.kind.stats().radius + slack;
            let d = u.pos.distance_squared(p);
            if d < r * r && d < bd {
                bd = d;
                best = Some(i);
            }
        }
        best
    }

    /// Duplicate tool: place troops just like the one at `p` from now on.
    fn duplicate(&mut self, p: Vec2) {
        let Some(i) = self.unit_near(p) else { return };
        let u = self.world.units[i];
        self.team = u.team;
        self.defend = u.defend;
        if u.kind == Kind::Scout {
            self.last_seen = u.last_seen;
        } else if u.kind != Kind::Flag {
            self.intel = u.omni;
        }
        match u.kind {
            Kind::Barracks => {
                if u.rate > 0.0 {
                    self.barracks_every = 1.0 / u.rate;
                }
                self.barracks_cap = u.cap;
            }
            Kind::Carrier => self.carrier_load = u.cap,
            _ => {}
        }
        self.tool = Tool::Troop(u.kind);
        self.fill = if matches!(u.kind, Kind::Barracks | Kind::Carrier) { u.garrison } else { crate::sim::world::EMPTY_GARRISON };
        self.placed_kept = false;
        self.toast(format!("Copied {} {}", crate::sim::TEAM_NAMES[u.team as usize], u.kind.name()));
    }

    fn pick_follow(&mut self, p: Vec2) {
        match self.unit_near(p) {
            Some(i) => {
                self.world.follow = i as u32;
                let u = self.world.units[i];
                self.toast(format!("Following {} {}", crate::sim::TEAM_NAMES[u.team as usize], u.kind.name()));
            }
            None => self.stop_following(),
        }
    }

    // ------------------------------------------------------------------ input

    pub fn mouse_moved(&mut self, px: Vec2) {
        if self.panning {
            let d = px - self.mouse_px;
            if d != Vec2::ZERO && (px - self.press_px).length() > 4.0 {
                self.stop_following();
            }
            self.cam.pan_pixels(d);
        }
        self.mouse_px = px;
        self.mouse_world = self.cam.screen_to_world(px);
    }

    pub fn left_pressed(&mut self) {
        let p = self.mouse_world;
        self.press_px = self.mouse_px;
        if self.tool == Tool::None && self.controlled().is_some() {
            self.press(Button::Fire, Held::Mouse, true);
            return;
        }
        if self.tool == Tool::None {
            self.left_panning = true;
            self.panning = true;
            return;
        }
        self.drag = Some(Drag { start: p, last: p });
        if self.winner.is_some() {
            // Editing after a win: put the banner away until the next result.
            self.winner = None;
            self.winner_armed = false;
        }
        if self.phase == Phase::Setup {
            // Remember the layout; dropped again on release if nothing changed.
            self.push_undo(self.world.snapshot());
            self.edit_start = Some((self.world.units.len(), self.world.walls.version, self.world.rev));
        }
        self.world.place_intel = self.intel;
        self.world.place_defend = self.defend;
        self.world.place_rate = 1.0 / self.barracks_every.max(1e-3);
        self.world.place_cap = self.barracks_cap;
        self.world.place_load = self.carrier_load;
        self.world.place_last_seen = self.last_seen;
        self.world.place_fill = self.fill;
        match self.tool {
            Tool::Mine => {
                self.world.place_mine(p, self.team);
            }
            Tool::Troop(kind) if kind.is_building() || self.place_mode == PlaceMode::Single => {
                let f = self.default_facing(p);
                self.world.place(kind, self.team, p, f);
            }
            Tool::Defense(t) if !self.wall_line => self.world.walls.paint(p, self.wall_radius, t),
            Tool::Fort => self.world.place_fort(self.fort, self.fort_gate, self.team, p),
            _ => {}
        }
    }

    pub fn left_released(&mut self) {
        self.press(Button::Fire, Held::Mouse, false);
        if self.left_panning {
            self.left_panning = false;
            self.panning = false;
            if (self.mouse_px - self.press_px).length() <= 4.0 {
                self.pick_follow(self.mouse_world);
            }
        }
        // Read the dragged-out formation before the drag is cleared.
        let formation = self.formation_preview();
        let Some(d) = self.drag.take() else { return };
        let end = self.mouse_world;
        let rev = self.edit_start.map(|e| e.2);
        match self.tool {
            Tool::Troop(kind) if !kind.is_building() && matches!(self.place_mode, PlaceMode::Box | PlaceMode::Formation) => {
                let n = match formation {
                    Some(pv) => scenarios::place_formation(&mut self.world, &pv),
                    None => {
                        let f = self.default_facing(end);
                        self.world.place(kind, self.team, end, f) as usize
                    }
                };
                if n > 1 {
                    self.toast(format!("+{} {}", fmt_num(n), kind.name()));
                }
            }
            Tool::Defense(t) if self.wall_line => {
                self.world.walls.paint_line(d.start, end, self.wall_radius, t);
            }
            Tool::Erase => {
                // A plain click erases a small square under the cursor.
                let (a, b) = if d.start.distance(end) < 0.5 {
                    (end - Vec2::splat(1.0), end + Vec2::splat(1.0))
                } else {
                    (d.start, end)
                };
                self.world.erase_rect(a, b);
            }
            Tool::Mine => {
                for q in mine_row(d.start, end).into_iter().skip(1) {
                    self.world.place_mine(q, self.team);
                }
            }
            Tool::Duplicate => {
                self.finish_edit();
                self.duplicate(end);
                return;
            }
            Tool::Edit => {
                let (a, b) = if d.start.distance(end) < 0.5 {
                    (end - Vec2::splat(1.5), end + Vec2::splat(1.5))
                } else {
                    (d.start, end)
                };
                self.world.select_rect(a, b);
                self.last_change = None;
                // It stays out, for what's picked to be changed.
                self.finish_edit();
                return;
            }
            _ => {}
        }
        if let (Tool::Troop(kind), Some(r)) = (self.tool, rev) {
            if self.world.rev != r {
                let at = self.world.carrier_at(end).or(self.world.carrier_at(d.start));
                if let Some((g, cap)) = at.map(|c| (self.world.units[c].garrison, self.world.units[c].cap)).filter(|_| kind.can_ride() || kind == Kind::Carrier) {
                    match Kind::from_u8(g) {
                        Some(k) => self.toast(format!("Carrier will carry {} {}", fmt_num(cap as usize), k.name())),
                        None => self.toast(format!("Carrier will carry {} troops", fmt_num(cap as usize))),
                    }
                } else if kind.can_garrison() {
                    self.toast(format!("Barracks will turn out {} every second", kind.name()));
                }
            }
        }
        self.finish_edit();
        self.placed();
    }

    /// Close the history entry opened when the current mouse edit began.
    fn finish_edit(&mut self) {
        if let Some(start) = self.edit_start.take() {
            if start == (self.world.units.len(), self.world.walls.version, self.world.rev) {
                self.undo_stack.pop();
            } else {
                self.redo_stack.clear();
            }
        }
    }

    /// Right / middle button drag pans (works with any tool selected).
    pub fn right_button(&mut self, pressed: bool, over_ui: bool) {
        if self.controlled().is_some() {
            if !(pressed && over_ui) {
                self.press(Button::Alt, Held::Mouse, pressed);
            }
            return;
        }
        if pressed {
            self.panning = !over_ui;
        } else {
            self.panning = self.left_panning;
        }
    }

    /// Two-finger trackpad swipe.
    pub fn pan_by(&mut self, d: Vec2) {
        // The view stays with a controlled troop, wherever fingers brush.
        if self.controlled().is_some() {
            return;
        }
        self.cam.pan_pixels(d);
        self.mouse_world = self.cam.screen_to_world(self.mouse_px);
    }

    pub fn scroll(&mut self, lines: f32) {
        self.zoom_by(1.2f32.powf(lines), self.mouse_px);
    }

    pub fn zoom_by(&mut self, factor: f32, at_px: Vec2) {
        self.controls.zoom_to = None;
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
        let target = best.unwrap_or(Vec2::splat(self.world.size() * 0.5));
        (target - p).try_normalize().unwrap_or(Vec2::X)
    }

    // ------------------------------------------------------------------ per frame

    pub fn update(&mut self, dt: f32) {
        self.cam.map = self.world.size();
        if self.tool != Tool::Edit && !self.world.selected.is_empty() {
            self.world.selected.clear();
            self.world.selected_mines.clear();
        }
        if self.phase == Phase::Running {
            self.bend_time(dt);
        }
        self.time += dt * self.time_scale();
        if let Some((_, t)) = &mut self.toast {
            *t -= dt;
            if *t <= 0.0 {
                self.toast = None;
            }
        }

        if self.world.hands.is_some() && self.followed().is_none() {
            self.let_go();
        }
        let controlling = self.controlled().map(|u| u.kind);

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
        if pan != Vec2::ZERO && controlling.is_none() {
            self.stop_following();
            self.cam.pan_pixels(pan * 900.0 * dt);
            self.mouse_world = self.cam.screen_to_world(self.mouse_px);
        }

        // Continuous tools while the left button is held.
        if let Some(mut d) = self.drag {
            let p = self.mouse_world;
            match self.tool {
                Tool::Troop(kind) if !kind.is_building() && self.place_mode == PlaceMode::Brush => {
                    let f = self.default_facing(p);
                    let r = self.brush_radius;
                    for _ in 0..self.brush_rate.min(crate::sim::MAX_UNITS as u32) {
                        let a = self.rng.f32() * std::f32::consts::TAU;
                        let rr = r * self.rng.f32().sqrt();
                        let q = p + Vec2::from_angle(a) * rr;
                        self.world.place(kind, self.team, q, f);
                    }
                }
                Tool::Defense(t) if !self.wall_line => {
                    self.world.walls.paint_line(d.last, p, self.wall_radius, t);
                }
                _ => {}
            }
            d.last = p;
            self.drag = Some(d);
        }

        // Simulation.
        let following = self.world.follow != crate::sim::NONE;
        if self.phase == Phase::Running {
            // The battle moves on at most every UPDATE_EVERY seconds however
            // high the frame rate; frames in between blend (see World::lag).
            let frame_dt = dt.min(MAX_UPDATE);
            self.since_update += frame_dt;
            self.owed = (self.owed + frame_dt).min(MAX_UPDATE);
            if self.owed >= UPDATE_EVERY {
                if controlling.is_some() {
                    self.world.hands = Some(self.hands());
                }
                self.world.update(self.owed * self.time_scale(), self.speed as usize);
                self.update_len = self.owed;
                self.owed = 0.0;
                self.since_update = frame_dt;
            }
            self.world.lag = (1.0 - self.since_update / self.update_len.max(1e-6)).clamp(0.0, 1.0);
            if self.world.present.count_ones() >= 2 {
                self.winner_armed = true;
            }
            let over = self.world.present.count_ones() <= 1 || self.world.only_flags();
            if self.winner.is_none() && self.winner_armed && self.initial_teams >= 2 && over {
                let w = if self.world.present.count_ones() != 1 { None } else { Some(self.world.present.trailing_zeros() as u8) };
                self.winner = Some(w);
            }
            // Only while it's true: two sides fighting again, however they
            // got back, and nobody has won.
            if self.winner.is_some() && !over {
                self.winner = None;
            }
        } else {
            self.world.recount();
        }

        if following && self.world.follow == crate::sim::NONE {
            match controlling {
                Some(kind) => {
                    let end = if kind == Kind::Bomber { "blew up" } else { "was killed" };
                    let n = self.world.score.kills as usize;
                    self.toast(format!("Your {} {end} · {} {}", kind.name(), fmt_num(n), if n == 1 { "kill" } else { "kills" }));
                    self.let_go();
                }
                None => self.toast("The troop you were following was killed"),
            }
        }
        // Follow camera: keep the followed unit in the middle of the view.
        if self.world.follow != crate::sim::NONE {
            match self.followed().map(|u| u.look(self.world.lag).pos) {
                Some(p) => {
                    if controlling.is_some() {
                        self.watch(p, dt);
                    } else {
                        self.cam.look_at(p);
                    }
                    self.mouse_world = self.cam.screen_to_world(self.mouse_px);
                }
                None => self.stop_following(),
            }
        }
    }
}

/// Where the mines of a row dragged from `a` to `b` go, `a` first.
pub fn mine_row(a: Vec2, b: Vec2) -> Vec<Vec2> {
    let len = a.distance(b);
    let n = (len / MINE_ROW) as usize;
    (0..=n).map(|k| a + (b - a) * (k as f32 * MINE_ROW / len.max(1e-6))).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn game(tool: Tool, mode: PlaceMode) -> Game {
        let mut g = Game::new(Vec2::new(1600.0, 1000.0));
        g.cam.zoom = 20.0;
        g.cam.center = Vec2::splat(500.0);
        g.tool = tool;
        g.place_mode = mode;
        g
    }

    #[test]
    fn duplicate_places_more_just_like_the_one_clicked() {
        let mut g = game(Tool::Troop(Kind::Barracks), PlaceMode::Single);
        g.team = 2;
        g.barracks_every = 4.0;
        g.barracks_cap = 7;
        drag(&mut g, A, A);
        g.tool = Tool::Troop(Kind::Swordsman);
        drag(&mut g, A, A);
        // Back to the defaults, on another team.
        (g.team, g.barracks_every, g.barracks_cap) = (0, 1.0, crate::sim::NONE);
        g.select(Tool::Duplicate);
        drag(&mut g, A, A);
        assert_eq!(g.tool, Tool::Troop(Kind::Barracks));
        let far = A + Vec2::new(40.0, 0.0);
        drag(&mut g, far, far);
        let (a, b) = (g.world.units[0], g.world.units[1]);
        assert_eq!((b.kind, b.team, b.garrison, b.cap), (Kind::Barracks, 2, Kind::Swordsman as u8, 7));
        assert_eq!(a.rate, b.rate);
        // Picking a tool by hand goes back to placing them empty.
        g.select(Tool::Troop(Kind::Barracks));
        drag(&mut g, far + Vec2::new(40.0, 0.0), far + Vec2::new(40.0, 0.0));
        assert_eq!(g.world.units[2].garrison, crate::sim::world::EMPTY_GARRISON);
    }

    #[test]
    fn the_win_banner_goes_once_a_beaten_side_is_back() {
        let mut g = game(Tool::None, PlaceMode::Single);
        g.world.spawn(Kind::Infantry, 0, Vec2::new(500.0, 500.0), Vec2::X);
        g.world.spawn(Kind::Infantry, 2, Vec2::new(520.0, 500.0), -Vec2::X);
        g.start_or_toggle();
        g.world.units[1].hp = 0.0;
        for _ in 0..30 {
            g.update(1.0 / 60.0);
        }
        assert_eq!(g.winner, Some(Some(0)));
        // Back without a click: out of a carrier, a barracks, a key.
        g.world.spawn(Kind::Infantry, 2, Vec2::new(700.0, 500.0), -Vec2::X);
        for _ in 0..5 {
            g.update(1.0 / 60.0);
        }
        assert_eq!(g.winner, None);
    }

    /// Press at `a`, drag to `b` over a few frames, release: what the mouse does.
    fn drag(g: &mut Game, a: Vec2, b: Vec2) {
        g.mouse_moved(g.cam.world_to_screen(a));
        g.left_pressed();
        for k in 1..=4 {
            g.mouse_moved(g.cam.world_to_screen(a.lerp(b, k as f32 / 4.0)));
            g.update(1.0 / 60.0);
        }
        g.left_released();
        g.update(1.0 / 60.0);
    }

    const A: Vec2 = Vec2::new(490.0, 490.0);
    const B: Vec2 = Vec2::new(510.0, 510.0);

    #[test]
    fn dragging_places_troops_in_every_mode() {
        for mode in [PlaceMode::Box, PlaceMode::Formation, PlaceMode::Brush] {
            let mut g = game(Tool::Troop(Kind::Infantry), mode);
            drag(&mut g, A, B);
            let n = g.world.units.len();
            assert!(n > 50, "{mode:?} placed only {n}");
            assert!(g.tool == Tool::None, "tool is put away after placing");
            g.undo();
            assert_eq!(g.world.units.len(), 0, "{mode:?} undoes in one step");
        }
        let mut g = game(Tool::Troop(Kind::Infantry), PlaceMode::Single);
        drag(&mut g, A, A);
        assert_eq!(g.world.units.len(), 1);
    }

    #[test]
    fn releasing_shift_after_placing_puts_the_tool_away() {
        let tool = Tool::Troop(Kind::Infantry);
        let mut g = game(tool, PlaceMode::Single);
        g.set_keep_tool(true);
        for k in 0..3 {
            drag(&mut g, A + k as f32 * 3.0, A + k as f32 * 3.0);
            assert!(g.tool == tool, "kept while Shift is held");
        }
        g.set_keep_tool(false);
        assert!(g.tool == Tool::None, "put away on release");
        assert_eq!(g.world.units.len(), 3);

        // Nothing placed yet: tapping Shift doesn't drop the tool.
        g.select(tool);
        g.set_keep_tool(true);
        g.set_keep_tool(false);
        assert!(g.tool == tool);

        // Let go of Shift in the middle of a drag: the drag still places.
        g.place_mode = PlaceMode::Box;
        g.set_keep_tool(true);
        drag(&mut g, A, B);
        let n = g.world.units.len();
        g.mouse_moved(g.cam.world_to_screen(A));
        g.left_pressed();
        g.mouse_moved(g.cam.world_to_screen(B));
        g.set_keep_tool(false);
        assert!(g.tool == tool, "not mid-drag");
        g.left_released();
        assert!(g.world.units.len() > n && g.tool == Tool::None);
    }

    #[test]
    fn clicking_places_one_troop() {
        for mode in [PlaceMode::Box, PlaceMode::Formation, PlaceMode::Single] {
            let mut g = game(Tool::Troop(Kind::Tank), mode);
            drag(&mut g, A, A);
            assert_eq!(g.world.units.len(), 1, "{mode:?}");
        }
    }

    #[test]
    fn mines_by_the_click_and_by_the_row() {
        let mut g = game(Tool::Mine, PlaceMode::Box);
        drag(&mut g, A, A);
        assert_eq!(g.world.mines.len(), 1);
        g.tool = Tool::Mine;
        drag(&mut g, Vec2::new(470.0, 520.0), Vec2::new(510.0, 520.0));
        assert_eq!(g.world.mines.len(), 1 + 11, "every {MINE_ROW} m");
        g.undo();
        assert_eq!(g.world.mines.len(), 1);
        g.tool = Tool::Erase;
        drag(&mut g, A - Vec2::splat(3.0), A + Vec2::splat(3.0));
        assert!(g.world.mines.is_empty());
    }

    #[test]
    fn carriers_start_empty_and_take_what_is_dropped_on_them() {
        let mut g = game(Tool::Troop(Kind::Carrier), PlaceMode::Single);
        g.carrier_load = 25;
        drag(&mut g, A, A);
        let c = g.world.units[0];
        assert_eq!((c.garrison, c.cap), (crate::sim::world::EMPTY_GARRISON, crate::sim::world::HOLDS), "ten at most");
        g.tool = Tool::Troop(Kind::Shotgunner);
        drag(&mut g, A, A);
        assert_eq!(g.world.units.len(), 1, "it goes in, it isn't placed");
        assert_eq!(g.world.units[0].garrison, Kind::Shotgunner as u8);
        // Vehicles don't fit: one is placed beside it as usual.
        g.tool = Tool::Troop(Kind::Tank);
        drag(&mut g, A, A);
        assert_eq!(g.world.units[0].garrison, Kind::Shotgunner as u8);
        // Heroes do.
        g.tool = Tool::Troop(Kind::Flash);
        drag(&mut g, A, A);
        assert_eq!(g.world.units[0].garrison, Kind::Flash as u8);
    }

    #[test]
    fn a_new_map_clears_everything_and_clear_keeps_the_land() {
        let mut g = game(Tool::None, PlaceMode::Box);
        g.world.spawn(Kind::Infantry, 0, A, Vec2::X);
        g.world.place_mine(B, 1);
        g.world.walls.paint(B + Vec2::X * 6.0, 1.0, Tile::Wall);
        g.terrain = crate::sim::terrain::Settings { size: 500.0, seed: 3, rivers: 2, ..Default::default() };
        g.make_terrain(false);
        assert!(g.world.units.is_empty() && g.world.mines.is_empty());
        assert!(!g.world.walls.tile.iter().any(|&t| crate::sim::walls::is_defense(t)));
        assert_eq!((g.world.arena, g.world.land), (500.0, Some(g.terrain)));
        let land = g.world.walls.tile.clone();
        // Troops, walls and mines on it go with Clear; the land stays.
        let open = (0..land.len()).find(|&i| land[i] == 0).unwrap();
        let at = Vec2::new((open % crate::sim::NAV_W) as f32 + 0.5, (open / crate::sim::NAV_W) as f32 + 0.5) * crate::sim::CELL;
        assert!(g.world.spawn(Kind::Infantry, 0, at, Vec2::X));
        g.world.walls.set_cell((open % crate::sim::NAV_W) as i32, (open / crate::sim::NAV_W) as i32, Tile::Wall);
        g.clear();
        assert!(g.world.units.is_empty());
        assert_eq!(g.world.walls.tile, land);
        assert_eq!((g.world.arena, g.world.land), (500.0, Some(g.terrain)));
        // Undo brings back what was there before the new map.
        g.undo();
        g.undo();
        assert_eq!(g.world.units.len(), 1);
        assert_eq!((g.world.mines.len(), g.world.land), (1, None));
        g.redo();
        g.make_terrain(true);
        assert!(g.world.walls.tile.iter().all(|&t| t == 0));
        assert_eq!((g.world.arena, g.world.land), (crate::sim::MAP_SIZE, None));
    }

    #[test]
    fn barracks_places_fills_and_undoes_with_the_mouse() {
        for mode in [PlaceMode::Box, PlaceMode::Formation, PlaceMode::Brush, PlaceMode::Single] {
            let mut g = game(Tool::Troop(Kind::Barracks), mode);
            drag(&mut g, A, A);
            assert_eq!(g.world.units.len(), 1, "{mode:?}");
            g.tool = Tool::Troop(Kind::Swordsman);
            g.brush_radius = 1.0;
            drag(&mut g, A, A);
            assert_eq!(g.world.units.len(), 1, "{mode:?}: filled, not placed");
            assert_eq!(g.world.units[0].garrison, Kind::Swordsman as u8, "{mode:?}");
            g.undo();
            assert_eq!(g.world.units[0].garrison, crate::sim::world::EMPTY_GARRISON, "{mode:?}");
        }
    }

    #[test]
    fn defenses_and_tools_work_with_the_mouse() {
        for line in [true, false] {
            let mut g = game(Tool::Defense(Tile::HalfWall), PlaceMode::Box);
            g.wall_line = line;
            drag(&mut g, A, B);
            assert!(g.world.walls.tile.iter().filter(|&&t| t == Tile::HalfWall as u8).count() > 8);
        }
        let mut g = game(Tool::Troop(Kind::Infantry), PlaceMode::Box);
        drag(&mut g, A, B);
        g.tool = Tool::Edit;
        drag(&mut g, A - 2.0, B + 2.0);
        assert_eq!(g.tool, Tool::Edit);
        assert_eq!(g.world.selected.len(), g.world.units.len());
        g.edit(crate::sim::world::edit::Change::Team(3));
        g.edit(crate::sim::world::edit::Change::Team(4));
        g.edit(crate::sim::world::edit::Change::Kind(Kind::Sniper));
        assert!(g.world.units.iter().all(|u| u.team == 4 && u.kind == Kind::Sniper));
        // Team changes in a row are one step back; the type change another.
        g.undo();
        assert!(g.world.units.iter().all(|u| u.team == 4 && u.kind == Kind::Infantry));
        g.undo();
        assert!(g.world.units.iter().all(|u| u.team == 0));
        g.redo();
        g.redo();
        assert!(g.world.units.iter().all(|u| u.kind == Kind::Sniper));
        g.tool = Tool::Erase;
        drag(&mut g, A - 2.0, B + 2.0);
        assert!(g.world.units.is_empty());
    }

    #[test]
    fn click_follows_and_drag_stops_following() {
        let mut g = game(Tool::Troop(Kind::Infantry), PlaceMode::Single);
        drag(&mut g, A, A);
        drag(&mut g, A, A);
        assert!(g.followed().is_some(), "a click with no tool follows");
        let c = g.cam.center;
        drag(&mut g, c, c + 5.0);
        assert!(g.followed().is_none(), "moving the map stops following");
    }

    #[test]
    fn a_click_puts_up_a_fort_and_undo_takes_it_down() {
        let mut g = game(Tool::Fort, PlaceMode::Box);
        g.fort = Fort::Advanced;
        g.team = 3;
        let at = Vec2::splat(500.0);
        drag(&mut g, at, at + Vec2::splat(6.0));
        assert!(g.tool == Tool::None);
        let flag = *g.world.flags().next().unwrap();
        assert!(flag.team == 3 && flag.pos.distance(at) < 2.0);
        assert_eq!(g.world.flags().count(), 1);
        g.undo();
        assert!(g.world.units.is_empty() && g.world.walls.tile.iter().all(|t| *t == 0));
    }

    #[test]
    fn frames_between_updates_blend() {
        for (fps, updates_per_frame) in [(120.0, 0.5), (60.0, 1.0)] {
            for speed in [1.0, 4.0, 10.0] {
                let mut g = Game::new(Vec2::new(1600.0, 1000.0));
                g.world.spawn(Kind::Infantry, 0, Vec2::new(200.0, 500.0), Vec2::X);
                g.world.spawn(Kind::Barracks, 1, Vec2::new(900.0, 500.0), Vec2::X);
                g.speed = speed;
                g.world.budget = std::time::Duration::MAX;
                g.start_or_toggle();
                for _ in 0..240 {
                    g.update(1.0 / fps);
                }
                // Marching steadily now: every frame moves it on by the same.
                let (t0, mut x) = (g.world.tick, g.world.units[0].look(g.world.lag).pos.x);
                let step = Kind::Infantry.stats().speed * speed / fps;
                for _ in 0..60 {
                    g.update(1.0 / fps);
                    let now = g.world.units[0].look(g.world.lag).pos.x;
                    assert!((now - x - step).abs() < step * 0.05, "{fps} fps at {speed}x: {} not {step}", now - x);
                    x = now;
                }
                let updates = (g.world.tick - t0) as f32 / speed;
                assert_eq!(updates, 60.0 * updates_per_frame);
            }
        }
    }

    /// A troop under control at A, with somebody to fight far off.
    fn in_control(kind: Kind) -> Game {
        let mut g = game(Tool::None, PlaceMode::Box);
        g.fit_frames = 0;
        g.world.spawn(kind, 0, A, Vec2::X);
        g.world.spawn(Kind::Barracks, 1, Vec2::new(950.0, 950.0), Vec2::X);
        g.cam.center = A;
        drag(&mut g, A, A);
        g.take_control();
        assert!(g.controlled().is_some_and(|u| u.kind == kind));
        g
    }

    fn play(g: &mut Game, secs: f32) {
        for _ in 0..(secs * 120.0) as usize {
            g.update(1.0 / 120.0);
        }
    }

    #[test]
    fn taking_control_starts_the_battle() {
        let g = in_control(Kind::Infantry);
        assert!(g.phase == Phase::Running && g.speed == 1.0);
        // Paused: goes on. With nobody to fight: stays in setup.
        let mut g = in_control(Kind::Infantry);
        g.let_go();
        assert!(g.controlled().is_none() && g.followed().is_some());
        g.start_or_toggle();
        g.speed = 10.0;
        g.take_control();
        assert!(g.phase == Phase::Running && g.speed == 1.0 && g.controlled().is_some());
        let mut g = game(Tool::None, PlaceMode::Box);
        g.world.spawn(Kind::Infantry, 0, A, Vec2::X);
        drag(&mut g, A, A);
        g.take_control();
        assert!(g.phase == Phase::Setup && g.controlled().is_none() && g.toast.is_some());
        // Nothing to play as.
        let mut g = game(Tool::None, PlaceMode::Box);
        g.world.spawn(Kind::Flag, 0, A, Vec2::X);
        drag(&mut g, A, A);
        assert!(g.followed().is_some() && !g.can_take_control());
    }

    #[test]
    fn keys_move_the_troop_and_the_view_goes_along() {
        let mut g = in_control(Kind::Infantry);
        g.pan_keys.up = true;
        play(&mut g, 2.0);
        let at = g.controlled().expect("keys don't stop it").pos;
        assert!(at.y < A.y - 6.0 && (at.x - A.x).abs() < 0.1, "up the screen: {at}");
        let mid = g.cam.screen_to_world(g.cam.free_center());
        assert!(mid.distance(at) < 0.2);
        // Two-finger swipes and right drags don't move the view away.
        g.pan_by(Vec2::new(300.0, 0.0));
        g.right_button(true, false);
        g.mouse_moved(Vec2::new(1200.0, 300.0));
        g.right_button(false, false);
        g.update(1.0 / 120.0);
        assert!(g.controlled().is_some());
        assert!(g.cam.screen_to_world(g.cam.free_center()).distance(at) < 0.5);
        g.world.immortal = true;
        // Letting go with the key still down leaves the view where it is.
        g.let_go();
        assert!(!g.world.immortal);
        play(&mut g, 0.5);
        assert!(g.followed().is_some());
    }

    #[test]
    fn space_and_click_both_fire_however_short() {
        for by in [Held::Key, Held::Mouse] {
            let mut g = in_control(Kind::Sniper);
            let shots = |g: &Game| g.world.tracers.iter().filter(|t| t.own).count();
            play(&mut g, 4.0);
            assert_eq!(shots(&g), 0);
            // Down and up again between two frames.
            for down in [true, false] {
                match by {
                    Held::Key => g.press(Button::Fire, by, down),
                    Held::Mouse if down => g.left_pressed(),
                    Held::Mouse => g.left_released(),
                }
            }
            play(&mut g, 0.02);
            assert_eq!(shots(&g), 1, "{by:?}");
            play(&mut g, 5.0);
            assert_eq!(shots(&g), 0, "{by:?}: just the one");
            assert!(g.controlled().is_some());
        }
        // While paused it's not saved up for later.
        let mut g = in_control(Kind::Sniper);
        play(&mut g, 4.0);
        g.start_or_toggle();
        g.left_pressed();
        g.left_released();
        g.start_or_toggle();
        play(&mut g, 0.1);
        assert!(g.world.tracers.is_empty());
    }

    #[test]
    fn a_tool_picked_meanwhile_still_places() {
        let mut g = in_control(Kind::Infantry);
        g.select(Tool::Troop(Kind::Tank));
        g.place_mode = PlaceMode::Single;
        let p = g.cam.center + Vec2::new(8.0, 0.0);
        drag(&mut g, p, p);
        assert_eq!(g.world.counts[0][Kind::Tank as usize], 1);
        assert!(g.controlled().is_some() && g.tool == Tool::None);
    }

    #[test]
    fn the_scope_looks_toward_the_cursor() {
        let mut g = in_control(Kind::Sniper);
        g.mouse_moved(g.cam.free_center() + Vec2::new(500.0, 0.0));
        play(&mut g, 1.0);
        let from = g.mouse_world.x;
        for k in 1..=2 {
            g.press(Button::Alt, Held::Key, true);
            g.press(Button::Alt, Held::Key, false);
            play(&mut g, 2.0);
            let off = g.mouse_world.x - from;
            assert!(if k == 1 { off > 30.0 } else { off.abs() < 0.5 }, "press {k}: {off} m further");
            assert!((g.controlled().unwrap().dir - Vec2::X).length() < 0.01);
        }
    }

    #[test]
    fn dying_ends_it_with_a_word_and_resetting_without() {
        let mut g = in_control(Kind::Infantry);
        g.pan_keys.left = true;
        play(&mut g, 0.1);
        g.world.score.kills = 12;
        let i = g.world.follow as usize;
        g.world.units[i].hp = -1.0;
        play(&mut g, 0.5);
        assert!(g.controlled().is_none() && g.followed().is_none() && g.world.hands.is_none());
        assert_eq!(g.toast.as_ref().unwrap().0, "Your Infantry was killed · 12 kills");
        assert!(g.cam.center.distance(A) < 2.0, "the key still held doesn't drag the map off");

        let mut g = in_control(Kind::Infantry);
        play(&mut g, 0.1);
        g.reset();
        play(&mut g, 0.1);
        assert!(g.controlled().is_none() && g.world.hands.is_none() && g.toast.is_none());
    }

    #[test]
    fn flashtime_slows_the_world_down_but_not_him() {
        let mut g = in_control(Kind::Flash);
        g.world.spawn(Kind::Infantry, 1, Vec2::new(300.0, 100.0), Vec2::X);
        let walker = |g: &Game| g.world.units.iter().find(|u| u.kind == Kind::Infantry).unwrap().pos;
        let flash = |g: &Game| g.controlled().unwrap().pos;
        play(&mut g, 1.0);
        g.press(Button::F, Held::Key, true);
        g.press(Button::F, Held::Key, false);
        play(&mut g, 1.0);
        assert!(g.flashtime() && g.slowed() == 1.0);

        // Everyone else all but stands still while he runs about.
        g.pan_keys.right = true;
        let (a, b, t) = (flash(&g), walker(&g), g.world.time);
        play(&mut g, 2.0);
        let (he, they) = (flash(&g).distance(a), walker(&g).distance(b));
        assert!((30.0..45.0).contains(&he) && they < 0.4, "{he} m, {they} m");
        assert!((g.world.time - t - 0.06).abs() < 0.01, "{} s", g.world.time - t);

        // At full speed time goes on as ever, until he slows down.
        g.set_run(true);
        play(&mut g, 0.5);
        g.pan_keys = PanKeys { left: true, ..Default::default() };
        let (b, t) = (walker(&g), g.world.time);
        play(&mut g, 1.0);
        assert!(g.slowed() == 0.0 && g.world.time - t > 0.98);
        assert!(walker(&g).distance(b) > 2.5);
        assert!(flash(&g).x < 400.0, "right across the map: {}", flash(&g));
        g.pan_keys.left = false;
        play(&mut g, 0.6);
        assert!(g.slowed() == 1.0, "standing still with Shift down is slow, too");
        g.set_run(false);

        // Off again, and off whenever he's let go.
        g.press(Button::F, Held::Key, true);
        play(&mut g, 0.6);
        assert!(g.slowed() == 0.0);
        g.press(Button::F, Held::Key, true);
        play(&mut g, 0.6);
        g.let_go();
        assert!(g.time_scale() == 1.0 && !g.flashtime());
        let t = g.world.time;
        play(&mut g, 1.0);
        assert!(g.world.time - t > 0.98);
    }

    #[test]
    fn in_flashtime_he_takes_out_whoever_he_passes() {
        for steer in [false, true] {
            let mut g = in_control(Kind::Flash);
            for k in 0..40 {
                g.world.spawn(Kind::Infantry, 1, A + Vec2::new(8.0 + (k % 10) as f32 * 1.5, (k / 10) as f32 * 1.5 - 2.0), -Vec2::X);
            }
            g.press(Button::F, Held::Key, true);
            play(&mut g, 0.6);
            g.mouse_moved(g.cam.world_to_screen(A + Vec2::new(15.0, 0.0)));
            g.press(Button::Fire, Held::Key, true);
            g.pan_keys.right = steer;
            let t = g.world.time;
            play(&mut g, 1.5);
            assert!(g.world.score.kills >= 8, "steered {steer}: {}", g.world.score.kills);
            assert!(g.world.time - t < 0.06);
            assert!(g.world.units.iter().all(|u| u.pos.is_finite()));
            // Hit markers go by his clock, too.
            let (at, _) = g.world.score.hit.unwrap();
            g.press(Button::Fire, Held::Key, false);
            play(&mut g, 1.0);
            assert!(g.world.clock - at > 0.9);
        }
    }

    /// A crowd in slow motion doesn't sort itself out any faster than usual.
    #[test]
    fn crowds_move_in_slow_motion_too() {
        let mut g = in_control(Kind::Flash);
        for k in 0..100 {
            g.world.spawn(Kind::Infantry, 0, Vec2::new(300.0 + (k % 10) as f32 * 0.4, 300.0 + (k / 10) as f32 * 0.4), Vec2::X);
        }
        g.press(Button::F, Held::Key, true);
        g.controls.slowed = 1.0;
        let before: Vec<Vec2> = g.world.units[2..].iter().map(|u| u.pos).collect();
        play(&mut g, 1.0);
        let most = g.world.units[2..].iter().zip(&before).map(|(u, p)| u.pos.distance(*p)).fold(0.0, f32::max);
        assert!(most < 0.6, "{most} m");
    }

    /// Wherever Flash and Zeus get to in an instant, they stay on the screen.
    #[test]
    fn the_view_keeps_up_with_jumps() {
        let mut g = in_control(Kind::Zeus);
        play(&mut g, 2.0);
        g.mouse_moved(g.cam.world_to_screen(A + Vec2::new(35.0, 0.0)));
        g.press(Button::F, Held::Key, true);
        for k in 0..60 {
            g.update(1.0 / 120.0);
            g.press(Button::F, Held::Key, false);
            let px = g.cam.world_to_screen(g.controlled().unwrap().look(g.world.lag).pos);
            assert!((px - g.cam.free_center()).length() < 400.0, "frame {k}: {px}");
        }
        assert!(g.controlled().unwrap().pos.x > A.x + 30.0);
        let mut g = in_control(Kind::Flash);
        g.set_run(true);
        for k in 0..240 {
            g.pan_keys = PanKeys { right: k / 40 % 2 == 0, left: k / 40 % 2 == 1, ..Default::default() };
            g.update(1.0 / 120.0);
            let px = g.cam.world_to_screen(g.controlled().unwrap().look(g.world.lag).pos);
            assert!((px - g.cam.free_center()).length() < 400.0, "frame {k}: {px}");
        }
    }

    #[test]
    fn rests_only_when_nothing_is_going_on() {
        let mut g = game(Tool::None, PlaceMode::Box);
        g.fit_frames = 0;
        g.toast = None;
        assert!(g.at_rest());
        g.pan_keys.up = true;
        assert!(!g.at_rest());
        g.pan_keys.up = false;
        g.toast("Saved");
        assert!(!g.at_rest());
        g.update(10.0);
        assert!(g.at_rest());
        g.world.spawn(Kind::Infantry, 0, Vec2::new(200.0, 500.0), Vec2::X);
        g.world.spawn(Kind::Infantry, 1, Vec2::new(800.0, 500.0), Vec2::X);
        g.start_or_toggle();
        assert!(!g.at_rest());
        g.start_or_toggle();
        assert!(g.at_rest());
    }
}
