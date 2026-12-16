//! The battle world: units, defenses, combat resolution.

#[path = "beliefs.rs"]
pub mod beliefs;
#[path = "carrier.rs"]
mod carrier;
#[path = "command.rs"]
pub mod command;
#[path = "edit.rs"]
pub mod edit;
#[path = "hazards.rs"]
mod hazards;
#[cfg(test)]
#[path = "lab.rs"]
mod lab;
#[path = "lastseen.rs"]
mod lastseen;
#[path = "pilot.rs"]
pub mod pilot;
#[path = "tactics.rs"]
mod tactics;
pub use carrier::{HOLDS, TASK_UNLOAD};
pub use hazards::Mine;
use beliefs::*;
use command::*;
#[path = "trucks.rs"]
mod trucks;
#[path = "zeus.rs"]
mod zeus;

use super::flow::{FlowFields, Goals, COARSE, SAFE, TO_EXPLORE, TO_FLAG, TO_FLANK, TO_REPORT, TO_SAFE, TO_SIGHT, TO_TEAM, UNREACHABLE};
use super::fx::{Decal, Fx, PKind, Particle, Tracer, MAX_TRACERS};
use super::grid::{Body, CollisionGrid, TargetGrid, Verdict};
use super::kinds::{Kind, KIND_COUNT};
use super::squads::{self, Squad};
use super::walls::{blocks_los, blocks_move, is_defense, is_low_cover, is_terrain, Walls};
use super::{CELL, MAP_SIZE, MAX_TEAMS, MAX_UNITS, NAV_W, NONE, TEAM_COLORS};
use glam::Vec2;
use rayon::prelude::*;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

pub const F_LOS: u8 = 1;
/// Guard with a clear path to where it stands watch.
const F_CLEAR: u8 = 2;
pub const F_HEALING: u8 = 4;
pub const F_ENGAGED: u8 = 8;
pub const F_ERASED: u8 = 16;
/// Ranged unit dug in behind sandbags: holds position instead of advancing.
pub const F_HOLD: u8 = 32;
/// An enemy is close enough for a marching block to break up and fight.
pub const F_CONTACT: u8 = 128;

/// A wall or sandbags this close in the way of a target someone can see makes
/// them take the route around instead of walking up to it.
const BARRED: f32 = 25.0;

/// Medics patch people up from this far, so they needn't stand in the melee.
const HEAL_REACH: f32 = 6.0;
/// Defending engineers reach all the way through a wall this thick.
const THICK_WALL: f32 = 6.0;
/// How far behind a front-line fighter a medic with no patient stays.
const MEDIC_TRAIL: f32 = 3.5;

/// A unit stops holding cover after this long without seeing an enemy, so two
/// dug-in armies don't wait forever.
const HOLD_PATIENCE: f32 = 25.0;

#[derive(Clone, Copy, Default)]
pub struct Unit {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Unit facing vector. Trucks and tanks: where the gun points.
    pub dir: Vec2,
    /// Trucks and tanks: the way the vehicle itself points (an angle).
    pub hull: f32,
    pub hp: f32,
    pub cooldown: f32,
    pub retarget: f32,
    /// Attack animation timer (1 -> 0): muzzle flash, sword swing, heal glow.
    pub flash: f32,
    /// Damage flash timer (1 -> 0).
    pub hit: f32,
    pub target: u32,
    pub team: u8,
    pub kind: Kind,
    pub burst_left: u8,
    pub flags: u8,
    pub seed: u16,
    /// Seconds since this unit last had an enemy target.
    pub idle: f32,
    /// Engineer job (TASK_*), and the wall cell it concerns.
    pub task: u8,
    pub task_cell: u32,
    /// Special-move cooldown (Flash: lightning / infinite mass punch);
    /// barracks: seconds until the next recruit.
    pub special: f32,
    /// Barracks only: the Kind it turns out, or EMPTY_GARRISON.
    pub garrison: u8,
    /// Barracks only: troops turned out per second, and the most of its own
    /// that can be alive at once (NONE: any number).
    pub rate: f32,
    pub cap: u32,
    /// The barracks that turned this troop out (a unit index), or NONE.
    pub home: u32,
    /// The marching block this troop keeps its place in, or NONE.
    pub squad: u32,
    /// Its place, relative to the block's anchor. Scouts: where it's headed.
    /// Guards: where it stands watch.
    pub slot: Vec2,
    /// Flags only: enemy teams whose troops are attacking the place (bit per team).
    pub invaders: u8,
    /// Placed to defend the nearest flag of its color.
    pub defend: bool,
    /// The flag it's defending (a unit index), or NONE.
    pub flag: u32,
    /// Knows where every enemy is from the start.
    pub omni: bool,
    /// Scouts: tell only where they last saw the enemy, not where it is now.
    pub last_seen: bool,
    /// Enemy teams it has seen or been told about (bit per team).
    pub intel: u8,
    /// Exclamation mark over its head (1 -> 0).
    pub alert: f32,
    /// The team that mark is about, whose color it takes.
    pub alert_team: u8,
    /// The latest word from its Realistic scouts it has heard (see
    /// `World::news`), 0 for none.
    pub heard: u16,
    /// Carriers: troops in it that got in on the field (see `World::riders`).
    pub aboard: u8,
    /// The carrier it's on its way to get into (a unit index), or NONE.
    pub ride: u32,
    /// How shaken it is: pinned down from `PINNED`, falls back from `BROKEN`.
    pub fear: f32,
    /// What its army has it do (ROLE_*), and how it's holding up (MOOD_*).
    pub role: u8,
    pub mood: u8,
    /// Bodyguards: the General they keep close to (a unit index), or NONE.
    pub lead: u32,
    /// Where it's headed for cover or a medic, or NO_SPOT.
    pub spot: Vec2,
    /// Seconds it still fights on with nowhere to run (MOOD_DESPERATE).
    pub nerve: f32,
    /// Machine guns: where it last saw its target, or NO_SPOT.
    pub aim: Vec2,
    /// How it looked before the last update, to draw frames in between.
    pub was: Look,
}

/// What a frame shows of a troop.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub pos: Vec2,
    pub dir: Vec2,
    pub hull: f32,
    pub flash: f32,
    pub hit: f32,
}

impl Unit {
    /// How it looked `lag` (0 to 1) of an update ago.
    #[inline]
    pub fn look(&self, lag: f32) -> Look {
        let now = Look { pos: self.pos, dir: self.dir, hull: self.hull, flash: self.flash, hit: self.hit };
        if lag <= 0.0 {
            return now;
        }
        let was = &self.was;
        // Flashes come on at once and fade.
        let fade = |now: f32, was: f32| if now < was { now + (was - now) * lag } else { now };
        Look {
            pos: now.pos.lerp(was.pos, lag),
            dir: now.dir.lerp(was.dir, lag).try_normalize().unwrap_or(now.dir),
            hull: now.hull + ((was.hull - now.hull + PI).rem_euclid(TAU) - PI) * lag,
            flash: fade(now.flash, was.flash),
            hit: fade(now.hit, was.hit),
        }
    }

    /// Takes orders to defend: anything that can walk to a flag, but scouts.
    fn defends(&self) -> bool {
        self.defend && !self.kind.is_static() && self.kind != Kind::Scout
    }

    /// Passes on what it knows: scouts at once, others once it has sunk in.
    pub fn speaks(&self) -> bool {
        self.alert < 0.6 || self.kind == Kind::Scout
    }

    /// Teams this unit knows the whereabouts of.
    #[inline]
    pub fn known(&self) -> u8 {
        if self.omni { 0xFF } else { self.intel }
    }
}

/// Defenders placed this close to their flag stand watch right there, and
/// this is as far from it as they'll go after anyone.
const GUARD_RADIUS: f32 = 100.0;
/// Guards go after anyone this close to the flag, and after anyone attacking
/// it from this far; otherwise they only shoot at what comes in range.
const GUARD_ZONE: f32 = 45.0;
const GUARD_ANSWER: f32 = 80.0;
/// Enemies this close to the flag bring the guards running from all around.
const FLAG_REACH: f32 = 14.0;
/// How far guards leave their spot to man a wall.
const MAN_WALLS: f32 = 30.0;
/// They also see off anyone this close to where they stand watch.
const GUARD_NEAR: f32 = 45.0;
/// And they go to the help of friends this close to them, or to where they
/// stand watch, against whoever is shooting at them (if not too far from the
/// flag: see `GUARD_RADIUS`).
const GUARD_HELP: f32 = 45.0;
/// Guards go and meet an enemy who is this short a walk away, around walls if
/// need be, and from this far once the flag itself is in danger.
const SALLY: u16 = 45;
const RALLY: u16 = 160;
/// When the place is under attack, every guard around it this long a walk
/// away goes for the attackers. Except one in so many of those right beside the
/// flag, who stay with it.
const ALL_HANDS: u16 = 350;
const LAST_GUARD: f32 = 16.0;
const LAST_GUARDS: u16 = 4;
/// Guards whose weapon reaches less far than this press in on enemy shooters
/// as they fire, to this share of its range. Others stay where they are.
const PRESS_IN: f32 = 60.0;
const PRESS_TO: f32 = 0.7;
/// Pellets in a shotgun blast, and how far off the aim the widest go (radians).
const PELLETS: usize = 9;
const PELLET_SPREAD: f32 = 0.15;
/// Shotgunners keep walking as they fire, until this share of their range.
const SHOTGUN_TO: f32 = 0.4;
/// Snipers back away from enemies within this share of their range.
const KITE: f32 = 0.3;

/// `slot` of a troop that has no place of its own to stand watch yet.
const NO_POST: Vec2 = Vec2::splat(-1000.0);

/// How far guards spread out around their flag, and the room (square metres
/// each) it takes to settle for that rather than go on to the next size.
const WATCH_RINGS: [(f32, f32); 10] = [
    (16.0, 12.0), (22.0, 12.0), (30.0, 12.0), (38.0, 12.0), (46.0, 5.0),
    (60.0, 5.0), (80.0, 5.0), (110.0, 5.0), (150.0, 5.0), (200.0, 0.0),
];

/// Spots where guards stand watch, on a grid to look up what's near.
struct Taken {
    /// Cells along a side.
    w: i32,
    /// First spot in each cell; each spot then names the next one.
    head: Vec<u32>,
    spots: Vec<(Vec2, f32, u32)>,
}

impl Taken {
    const SIZE: f32 = 2.0;

    /// For a map `size` m on a side.
    fn new(size: f32) -> Self {
        let w = (size / Self::SIZE).ceil() as i32;
        Self { w, head: vec![NONE; (w * w) as usize], spots: Vec::new() }
    }

    fn cell(&self, p: Vec2) -> (i32, i32) {
        let c = |v: f32| ((v / Self::SIZE) as i32).clamp(0, self.w - 1);
        (c(p.x), c(p.y))
    }

    fn add(&mut self, p: Vec2, radius: f32) {
        let (x, y) = self.cell(p);
        let head = &mut self.head[(y * self.w + x) as usize];
        self.spots.push((p, radius, *head));
        *head = self.spots.len() as u32 - 1;
    }

    fn any(&self, mn: Vec2, mx: Vec2, hit: impl Fn(Vec2, f32) -> bool) -> bool {
        let ((x0, y0), (x1, y1)) = (self.cell(mn), self.cell(mx));
        (y0..=y1).any(|y| {
            (x0..=x1).any(|x| {
                let mut k = self.head[(y * self.w + x) as usize];
                while k != NONE {
                    let (p, r, next) = self.spots[k as usize];
                    if hit(p, r) {
                        return true;
                    }
                    k = next;
                }
                false
            })
        })
    }

    fn any_in(&self, mn: Vec2, mx: Vec2) -> bool {
        self.any(mn, mx, |p, _| p.cmpge(mn).all() && p.cmple(mx).all())
    }

    /// Is there `gap` around `p`, and then some for bigger troops?
    fn free(&self, p: Vec2, radius: f32, gap: f32) -> bool {
        let reach = Vec2::splat(gap.max(radius + 3.5));
        let close = |q: Vec2, r: f32| q.distance_squared(p) < gap.max(radius + r + 0.4).powi(2);
        // In a crowd whoever is right here settles it.
        !self.any(p, p, close) && !self.any(p - reach, p + reach, close)
    }
}

/// Shots landing this close tell troops where they're coming from.
const NEAR_MISS: f32 = 4.0;
/// How far a scout's shouting carries, and word passed on between troops.
const YELL: f32 = 12.0;
const PASS_ON: f32 = 7.0;
/// Scouts don't go nearer than this to enemies they've seen.
const SCOUT_KEEP_OFF: f32 = 90.0;
/// How much nearer (m, about) another enemy must be for a troop to turn from
/// the one it is after.
const SWITCH_TARGET: f32 = 5.0;
/// Seconds a scout keeps to where it picked before thinking again about
/// anything but getting there (the time, in quarter seconds, in `task_cell`),
/// and how much better the new place must look.
const SCOUT_COMMIT: f32 = 2.0;
const SCOUT_BETTER: f32 = 60.0;
/// How much its way may lie toward the enemy about it (see `danger` in
/// `scout_move`).
const SCOUT_INTO: f32 = 0.3;
/// Side of the squares scouts divide the map into, in meters.
const SECTOR: f32 = 64.0;
/// Scouted ground counts as unscouted again after this many seconds.
const SCOUT_STALE: f32 = 60.0;
/// Ground this close to a scout counts as scouted. Less than it can see, so
/// nobody slips between two sweeps.
const SCOUT_SWEEP: f32 = 180.0;

/// A barracks nobody has been dropped into yet.
pub const EMPTY_GARRISON: u8 = 255;

pub const TASK_NONE: u8 = 0;
pub const TASK_REPAIR_UNIT: u8 = 1;
pub const TASK_REPAIR_CELL: u8 = 2;
/// Put a wall back up where one was brought down.
pub const TASK_REBUILD: u8 = 11;
pub const TASK_BUILD_SANDBAG: u8 = 3;
pub const TASK_BUILD_WALL: u8 = 4;
/// Shardbearer lunging at `target`.
pub const TASK_LUNGE: u8 = 6;
/// Bomber setting off the vest this tick / vest already gone off.
pub const TASK_DETONATE: u8 = 7;
pub const TASK_DETONATED: u8 = 8;
/// Scout running back with news.
pub const TASK_REPORT: u8 = 9;
/// Scout going around an obstacle.
pub const TASK_DETOUR: u8 = 10;

/// A bomber held up this long (by a wall, or the backs of friends) with an
/// enemy well inside the blast stops trying to get closer.
const BOMBER_STALL: f32 = 0.5;

impl Unit {
    #[inline]
    pub fn right(&self) -> Vec2 {
        Vec2::new(-self.dir.y, self.dir.x)
    }
}

/// Where the weapon tip sits, in body radii (forward, right).
pub fn muzzle_offset(kind: Kind) -> (f32, f32) {
    match kind {
        Kind::Infantry => (1.65, 0.3),
        Kind::Sniper => (2.3, 0.28),
        Kind::Swordsman => (1.8, 0.55),
        Kind::Heavy => (1.75, 0.25),
        Kind::Medic | Kind::Scout => (0.95, 0.28),
        Kind::General => (1.05, 0.3),
        Kind::Railgunner => (2.05, 0.29),
        Kind::SuperRailgunner => (2.15, 0.63),
        Kind::Tank => (1.95, 0.0),
        Kind::Rocket => (1.7, 0.45),
        Kind::Engineer => (1.1, 0.28),
        Kind::MgNest => (1.3, 0.0),
        Kind::MortarNest => (0.6, 0.0),
        Kind::Flash => (0.9, 0.3),
        Kind::Shardbearer => (2.0, 0.5),
        Kind::Zeus => (1.2, 0.7),
        Kind::Shotgunner => (1.6, 0.3),
        Kind::Flamer => (1.7, 0.3),
        Kind::Carrier => (0.0, 0.0),
        // From the bed, see muzzle().
        Kind::MgTruck => (1.12, 0.0),
        Kind::MortarTruck => (0.45, 0.0),
        Kind::Barracks | Kind::Bomber | Kind::Flag => (0.0, 0.0),
    }
}

/// Where on the map its weapon tip is.
fn muzzle_of(u: &Unit) -> Vec2 {
    let r = u.kind.stats().radius;
    let (fwd, right) = muzzle_offset(u.kind);
    let mount = if matches!(u.kind, Kind::MgTruck | Kind::MortarTruck) { trucks::hull_dir(u) * trucks::BED * r } else { Vec2::ZERO };
    u.pos + mount + u.dir * fwd * r + u.right() * right * r
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SoundKind {
    Rifle = 0,
    Sniper = 1,
    Lmg = 2,
    Pistol = 3,
    Clash = 4,
    Cannon = 5,
    Explosion = 6,
    Rocket = 7,
    Mortar = 8,
    /// Super-speed punch.
    Punch = 9,
    /// Thrown lightning.
    Zap = 10,
    /// Greatsword swing.
    Cleave = 11,
    /// Heavy landing.
    Slam = 12,
    /// A bolt of Zeus's striking.
    Thunder = 13,
    /// Somebody going down.
    Splat = 14,
    Shotgun = 15,
    /// A gout of flame.
    Flame = 16,
    /// A railgun's discharge.
    Railgun = 17,
}

/// Something audible happened at `pos` (drained by the audio system each frame).
#[derive(Clone, Copy)]
pub struct SoundEvent {
    pub pos: Vec2,
    pub kind: SoundKind,
    /// The player's own doing: always to be heard.
    pub own: bool,
}

const MAX_SOUND_EVENTS: usize = 100_000;

/// Damage that kills anything: a railgun slug that hits.
const LETHAL: f32 = 1.0e9;

/// Steps at least this long are ordinary ones, s (see `World::grain`).
const FULL_STEP: f32 = 0.01;
/// Flash leaves his trail in pieces of at least this length, m; longer ones in
/// Flashtime, where it hangs in the air for longer and would blind.
const TRAIL: f32 = 0.25;
const SLOW_TRAIL: f32 = 2.0;

fn attack_sound(kind: Kind) -> SoundKind {
    match kind {
        Kind::Sniper => SoundKind::Sniper,
        Kind::Heavy => SoundKind::Lmg,
        Kind::Medic | Kind::Scout => SoundKind::Pistol,
        Kind::General => SoundKind::Sniper,
        Kind::Railgunner | Kind::SuperRailgunner => SoundKind::Railgun,
        Kind::Swordsman => SoundKind::Clash,
        Kind::Infantry => SoundKind::Rifle,
        Kind::Tank => SoundKind::Cannon,
        Kind::Rocket => SoundKind::Rocket,
        Kind::MortarNest | Kind::MortarTruck => SoundKind::Mortar,
        Kind::MgNest | Kind::MgTruck => SoundKind::Lmg,
        Kind::Engineer => SoundKind::Pistol,
        Kind::Flash => SoundKind::Punch,
        Kind::Shardbearer => SoundKind::Cleave,
        Kind::Zeus => SoundKind::Thunder,
        Kind::Shotgunner => SoundKind::Shotgun,
        Kind::Flamer => SoundKind::Flame,
        Kind::Barracks | Kind::Bomber | Kind::Flag | Kind::Carrier => SoundKind::Rifle,
    }
}

/// Where a shot goes and what it does there; see the same fields of `Tracer`.
struct Shot {
    to: Vec2,
    target: u32,
    dmg: f32,
    wall: u32,
    live: bool,
}

enum Ev {
    Fire { shooter: u32, target: u32 },
    /// The player's shot, at a spot instead of at someone.
    Shoot { shooter: u32, at: Vec2 },
    Heal { target: u32, amount: f32 },
    Wall { cell: u32, dmg: f32, pos: Vec2 },
    /// Tank firing point-blank at the wall in its way.
    Shell { shooter: u32, cell: u32 },
    /// Engineer fixing a vehicle / emplacement.
    Repair { target: u32, amount: f32 },
    RepairCell { cell: u32, amount: f32 },
    Build { cell: u32, tile: u8 },
    /// Flash strike; `mass` = infinite mass punch.
    Punch { shooter: u32, target: u32, mass: bool },
    /// `at`: where it goes if there's no `target` (NONE).
    Lightning { shooter: u32, target: u32, at: Vec2 },
    /// Speedster lightning trail from a step of movement.
    Streak { from: Vec2, to: Vec2, team: u8 },
    /// Zeus: a thrown bolt, a storm, a thunderclap, a trip by lightning.
    Thunderbolt { shooter: u32, target: u32, at: Vec2 },
    Storm { pos: Vec2, team: u8 },
    Clap { shooter: u32 },
    Ride { from: Vec2, to: Vec2, team: u8 },
    /// A scout that only tells what it saw saw `enemy` at `pos`.
    Sighted { team: u8, enemy: u8, pos: Vec2, by: u16 },
    /// Troops out of a carrier, and a troop into one.
    Unload { carrier: u32, count: u32 },
    Board { carrier: u32, troop: u32 },
}

/// What kind of blow a hit is; decides what can evade it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    /// Bullets, shells, shrapnel.
    Ranged,
    /// A bomber's vest: like shrapnel, but with little smoke, since dozens go
    /// off together and would bury the fight.
    Vest,
    /// Blades and fists.
    Melee,
    /// A speedster's attack: nothing outruns it.
    Speedster,
    /// A soul-severing blade: any clean hit on a person kills.
    Soul,
    /// Lightning: nothing outruns it, and Zeus thrives on it.
    Bolt,
    /// Flames: nothing to dodge, and no blood.
    Fire,
}

/// Shardbearer lunge tuning.
const LUNGE_MIN: f32 = 4.0;
const LUNGE_MAX: f32 = 18.0;
const LUNGE_SPEED: f32 = 24.0;
const LUNGE_COOLDOWN: f32 = 2.5;

/// Flash tuning (see think_flash).
/// He sees bullets in slow motion; by the time one arrives he is somewhere else.
const FLASH_DODGE: f32 = 0.995;
const LIGHTNING_MIN: f32 = 25.0;
const LIGHTNING_RANGE: f32 = 120.0;
const LIGHTNING_DMG: f32 = 260.0;
const LIGHTNING_SPLASH: f32 = 4.0;
const LIGHTNING_COOLDOWN: f32 = 6.0;
const IMP_DMG: f32 = 3000.0;
const IMP_COOLDOWN: f32 = 8.0;
/// Extra enemies within FLURRY_REACH m hit by each punch.
const FLURRY_EXTRA: usize = 2;
const FLURRY_REACH: f32 = 2.2;

/// A team's color, darkened, for blood.
fn blood(team: u8, k: f32, a: f32) -> [f32; 4] {
    let c = TEAM_COLORS[team as usize];
    [c[0] * k, c[1] * k, c[2] * k, a]
}

/// A team's color pushed bright for HDR lightning (speedsters each have their own).
/// How bright a railgun's flashes and sparks are: in full when a few fire,
/// dimmer the more beams are about, or hundreds would light up a white wall.
fn rail_calm(fx: &Fx) -> f32 {
    (60.0 / fx.beams.len().max(60) as f32).powf(0.5)
}

/// A railgun's light: the team's color, burning bright.
fn rail_color(team: u8) -> [f32; 3] {
    let c = TEAM_COLORS[team as usize];
    [c[0] * 5.0 + 0.15, c[1] * 5.0 + 0.15, c[2] * 5.0 + 0.15]
}

fn team_lightning(team: u8) -> [f32; 3] {
    let c = TEAM_COLORS[team as usize];
    [c[0] * 4.0 + 0.6, c[1] * 4.0 + 0.6, c[2] * 4.0 + 0.6]
}

#[derive(Clone)]
pub struct Snapshot {
    units: Vec<Unit>,
    squads: Vec<Squad>,
    walls: Walls,
    mines: Vec<Mine>,
    riders: Vec<carrier::Rider>,
    arena: f32,
    land: Option<super::terrain::Settings>,
}

impl Snapshot {
    /// Rough memory footprint (for capping undo history).
    pub fn approx_bytes(&self) -> usize {
        self.units.len() * std::mem::size_of::<Unit>()
            + self.squads.len() * std::mem::size_of::<Squad>()
            + self.walls.tile.len() * 5
    }
}

pub struct World {
    pub units: Vec<Unit>,
    next: Vec<Unit>,
    pub walls: Walls,
    pub cgrid: CollisionGrid,
    pub tgrid: TargetGrid,
    pub flow: FlowFields,
    pub fx: Fx,
    pub tracers: Vec<Tracer>,
    storms: Vec<zeus::Storm>,
    pub time: f32,
    pub tick: u64,
    flow_timer: f32,
    flow_walls_version: u64,
    rng: fastrand::Rng,
    remap: Vec<u32>,
    pub kills: [u32; MAX_TEAMS],
    pub losses: [u32; MAX_TEAMS],
    pub counts: [[u32; KIND_COUNT]; MAX_TEAMS],
    pub present: u8,
    /// Middle of each team's troops, scouts aside unless it has nothing else.
    pub centroids: [Option<Vec2>; MAX_TEAMS],
    /// Per team: the enemies it marches on. Nobody marches on mere scouts...
    pub foes: [u8; MAX_TEAMS],
    /// ...but teams (bit each) whose enemies have nothing else left.
    hunting: u8,
    pub last_step_ms: f32,
    pub sounds: Vec<SoundEvent>,
    /// Bumped by edits that change neither the troop count nor the walls
    /// (team conversion, filling a barracks), for undo bookkeeping.
    pub rev: u64,
    /// The unit the camera follows (kept valid across compaction), or NONE.
    pub follow: u32,
    /// Troops picked with the Edit tool (kept valid across compaction), and
    /// where the mines picked with them are.
    pub selected: Vec<u32>,
    pub selected_mines: Vec<Vec2>,
    /// What the player has the followed unit do, while they control it, and
    /// how it's going.
    pub hands: Option<pilot::Hands>,
    pub score: pilot::Score,
    /// Nothing hurts the unit the player controls.
    pub immortal: bool,
    /// Seconds gone by for the player, which Flash can stretch.
    pub clock: f32,
    /// Where Flash's trail has got to.
    trail: Vec2,
    /// For what happens at random every step: less often in steps shorter than
    /// usual, so it doesn't pile up in slow motion.
    grain: f32,
    /// What happens right now is the player's doing.
    by_player: bool,
    /// Indices of every barracks (rebuilt by recount, extended by spawn).
    barracks: Vec<u32>,
    /// The same for flags, and troop carriers.
    flags: Vec<u32>,
    carriers: Vec<u32>,
    /// Side of the square battlefield in the middle of the map, m (see
    /// terrain::arena). Outside it is off limits.
    pub arena: f32,
    /// What the terrain editor made the land from, if anything.
    pub land: Option<super::terrain::Settings>,
    pub mines: Vec<Mine>,
    fires: Vec<hazards::Fire>,
    /// Troops inside carriers, who got in on the field.
    pub riders: Vec<carrier::Rider>,
    /// Where scouts that only tell what they saw last saw the enemy.
    sightings: Vec<lastseen::Sighting>,
    /// Per team: how many times its Realistic scouts have brought word, and
    /// the enemy the latest was about.
    news: [u16; MAX_TEAMS],
    news_about: [u8; MAX_TEAMS],
    /// Teams with troops that haven't heard the latest word yet.
    unheard: u8,
    sight_occ: Vec<u8>,
    /// Per nav cell: the barracks whose footprint covers it, or NONE.
    bmap: Vec<u32>,
    bmap_cells: Vec<u32>,
    /// How many enemies are going after each unit (last tick), so attackers
    /// spread over the enemy line instead of all piling on the nearest few.
    attackers: Vec<u8>,
    /// Marching blocks; units point into this by index.
    pub squads: Vec<Squad>,
    /// Troops placed from now on know where the enemy is from the start.
    pub place_intel: bool,
    /// Troops placed from now on defend the nearest flag of their color.
    pub place_defend: bool,
    /// Troops per second, and the most alive at once, for barracks placed next.
    pub place_rate: f32,
    pub place_cap: u32,
    /// Troops a troop carrier placed next has room for.
    pub place_load: u32,
    /// What barracks and carriers placed next come filled with, or EMPTY_GARRISON.
    pub place_fill: u8,
    /// Scouts placed from now on only tell where they last saw the enemy.
    pub place_last_seen: bool,
    /// Frames are drawn this share (0 to 1) of the last update behind it, and
    /// how much battle time that update covered.
    pub lag: f32,
    batch: f32,
    /// Longest an update of the battle goes on starting more steps.
    pub budget: Duration,
    /// Per team: enemies some of its troops don't know about yet, and enemies
    /// any of them has learned of.
    ignorant: [u8; MAX_TEAMS],
    learned: [u8; MAX_TEAMS],
    /// Indices of every scout.
    scouts: Vec<u32>,
    /// Per team and map sector: when its scouts last saw it.
    scouted: Vec<f32>,
    /// Per team and map sector: its scouts there or making for it.
    scout_claims: Vec<u16>,
    /// Scouts per team.
    scout_count: [u32; MAX_TEAMS],
    /// Sectors along a side of the map.
    sectors: usize,
    report_occ: Vec<u8>,
    explore_occ: Vec<u8>,
    flag_occ: Vec<u8>,
    /// What each side's commander makes of the battle.
    pub brain: Brain,
    /// What each side knows of the ground.
    pub beliefs: Beliefs,
    flow_beliefs_version: u64,
}

struct Ctx<'a> {
    units: &'a [Unit],
    walls: &'a Walls,
    cgrid: &'a CollisionGrid,
    tgrid: &'a TargetGrid,
    flow: &'a FlowFields,
    dt: f32,
    time: f32,
    present: u8,
    centroids: &'a [Option<Vec2>; MAX_TEAMS],
    foes: [u8; MAX_TEAMS],
    hunting: u8,
    attackers: &'a [u8],
    bmap: &'a [u32],
    squads: &'a [Squad],
    ignorant: [u8; MAX_TEAMS],
    learned: [u8; MAX_TEAMS],
    scouts: &'a [u32],
    scouted: &'a [f32],
    scout_claims: &'a [u16],
    scout_count: [u32; MAX_TEAMS],
    sectors: usize,
    /// The unit the player controls, or NONE.
    driven: u32,
    sightings: &'a [lastseen::Sighting],
    /// Per team: the word its troops must have heard to go where its scouts
    /// saw the enemy (u16::MAX: nowhere to go); the latest word, and whom about.
    sight_from: [u16; MAX_TEAMS],
    news: [u16; MAX_TEAMS],
    news_about: [u8; MAX_TEAMS],
    unheard: u8,
    arena: f32,
    /// See `World::grain`.
    grain: f32,
    tick: u64,
    brain: &'a Brain,
    ease: Ease,
}

/// How far a step goes toward what a troop wants, `1 - e^(-dt·rate)`, for
/// the rates every troop uses, worked out once a step.
#[derive(Clone, Copy)]
struct Ease {
    /// Getting up to speed on foot; trucks getting going, and braking.
    walk: f32,
    drive: f32,
    brake: f32,
    /// Turning to face.
    turn: f32,
}

impl Ease {
    fn new(dt: f32) -> Self {
        let e = |rate: f32| 1.0 - (-dt * rate).exp();
        Self { walk: e(9.0), drive: e(3.0), brake: e(6.0), turn: e(12.0) }
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        let mut w = Self {
            units: Vec::new(),
            next: Vec::new(),
            walls: Walls::new(),
            cgrid: CollisionGrid::new(0),
            tgrid: TargetGrid::new(0),
            flow: FlowFields::new(0),
            fx: Fx::default(),
            tracers: Vec::new(),
            storms: Vec::new(),
            time: 0.0,
            tick: 0,
            flow_timer: 0.0,
            flow_walls_version: 0,
            rng: fastrand::Rng::with_seed(0x5EED),
            remap: Vec::new(),
            kills: [0; MAX_TEAMS],
            losses: [0; MAX_TEAMS],
            counts: [[0; KIND_COUNT]; MAX_TEAMS],
            present: 0,
            centroids: [None; MAX_TEAMS],
            foes: [0; MAX_TEAMS],
            hunting: 0,
            last_step_ms: 0.0,
            sounds: Vec::new(),
            rev: 0,
            follow: NONE,
            selected: Vec::new(),
            selected_mines: Vec::new(),
            hands: None,
            score: Default::default(),
            immortal: false,
            clock: 0.0,
            trail: Vec2::ZERO,
            grain: 1.0,
            by_player: false,
            barracks: Vec::new(),
            flags: Vec::new(),
            carriers: Vec::new(),
            arena: MAP_SIZE,
            land: None,
            mines: Vec::new(),
            fires: Vec::new(),
            riders: Vec::new(),
            sightings: Vec::new(),
            news: [0; MAX_TEAMS],
            news_about: [0; MAX_TEAMS],
            unheard: 0,
            sight_occ: Vec::new(),
            bmap: Vec::new(),
            bmap_cells: Vec::new(),
            attackers: Vec::new(),
            squads: Vec::new(),
            place_intel: true,
            place_defend: false,
            place_rate: 1.0,
            place_cap: NONE,
            place_load: 10,
            place_fill: EMPTY_GARRISON,
            place_last_seen: false,
            lag: 0.0,
            batch: 0.0,
            budget: Duration::from_millis(33),
            ignorant: [0; MAX_TEAMS],
            learned: [0; MAX_TEAMS],
            scouts: Vec::new(),
            scouted: Vec::new(),
            scout_claims: Vec::new(),
            scout_count: [0; MAX_TEAMS],
            sectors: 0,
            report_occ: Vec::new(),
            explore_occ: Vec::new(),
            flag_occ: Vec::new(),
            brain: Brain::default(),
            beliefs: Beliefs::default(),
            flow_beliefs_version: 0,
        };
        w.resize(NAV_W);
        w
    }

    /// Side of the map, m.
    pub fn size(&self) -> f32 {
        self.walls.size()
    }

    /// Make everything that goes by map cell fit a map `w` cells on a side,
    /// emptying the walls if they're another size.
    fn resize(&mut self, w: usize) {
        if self.walls.w != w {
            let v = self.walls.version;
            self.walls = Walls::sized(w);
            self.walls.version = v + 1;
        }
        if self.bmap.len() == w * w {
            return;
        }
        self.cgrid = CollisionGrid::new(w);
        self.tgrid = TargetGrid::new(w);
        self.flow = FlowFields::new(w);
        self.bmap = vec![NONE; w * w];
        self.bmap_cells.clear();
        self.sectors = (self.walls.size() / SECTOR).ceil() as usize;
        self.scouted = vec![f32::MIN; self.sectors * self.sectors * MAX_TEAMS];
        for v in [&mut self.report_occ, &mut self.explore_occ, &mut self.flag_occ, &mut self.sight_occ] {
            *v = Vec::new();
        }
    }

    // ------------------------------------------------------------------ editing

    pub fn spawn(&mut self, kind: Kind, team: u8, pos: Vec2, facing: Vec2) -> bool {
        if self.units.len() >= MAX_UNITS || team as usize >= MAX_TEAMS {
            return false;
        }
        let s = kind.stats();
        let lim = s.radius;
        if pos.x < lim || pos.y < lim || pos.x > self.walls.size() - lim || pos.y > self.walls.size() - lim {
            return false;
        }
        if blocks_move(self.walls.at(pos)) || super::terrain::outside(self.arena, pos) {
            return false;
        }
        let u = self.make_unit(kind, team, pos, facing);
        self.units.push(u);
        if kind == Kind::Barracks {
            self.barracks.push(self.units.len() as u32 - 1);
        }
        if kind == Kind::Flag {
            self.flags.push(self.units.len() as u32 - 1);
        }
        if kind == Kind::Carrier {
            self.carriers.push(self.units.len() as u32 - 1);
        }
        true
    }

    /// A troop as it is when first placed.
    fn make_unit(&mut self, kind: Kind, team: u8, pos: Vec2, facing: Vec2) -> Unit {
        let s = kind.stats();
        let dir = facing.try_normalize().unwrap_or(Vec2::X);
        Unit {
            pos,
            vel: Vec2::ZERO,
            dir,
            hull: dir.to_angle(),
            hp: s.hp,
            cooldown: self.rng.f32() * s.cooldown,
            retarget: self.rng.f32() * 0.3,
            flash: 0.0,
            hit: 0.0,
            target: NONE,
            team,
            kind,
            burst_left: s.burst,
            flags: 0,
            seed: self.rng.u16(..),
            idle: 0.0,
            task: TASK_NONE,
            task_cell: 0,
            special: 0.0,
            garrison: if matches!(kind, Kind::Barracks | Kind::Carrier) { self.place_fill } else { EMPTY_GARRISON },
            rate: if kind == Kind::Barracks { self.place_rate } else { 0.0 },
            cap: if kind == Kind::Carrier { self.place_load.min(carrier::HOLDS) } else { self.place_cap },
            home: NONE,
            squad: NONE,
            slot: Vec2::ZERO,
            defend: self.place_defend,
            flag: NONE,
            invaders: 0,
            omni: kind == Kind::Flag || (self.place_intel && kind != Kind::Scout),
            last_seen: self.place_last_seen && kind == Kind::Scout,
            intel: 0,
            alert: 0.0,
            alert_team: 0,
            heard: 0,
            aboard: 0,
            ride: NONE,
            fear: 0.0,
            role: ROLE_LINE,
            mood: MOOD_STEADY,
            lead: NONE,
            spot: NO_SPOT,
            nerve: 0.0,
            aim: NO_SPOT,
            was: Look { pos, dir, hull: dir.to_angle(), flash: 0.0, hit: 0.0 },
        }
    }

    /// Give every defender without a flag the nearest one of its color. Ones
    /// placed close by stand watch where they are. A formation keeps its shape
    /// and lines up on its side of the flag. Others walk toward it and, once
    /// they're near, each settle on some open ground around it.
    fn post_guards(&mut self) {
        let flags: Vec<(u32, u8, Vec2)> = self.flags.iter().map(|&f| (f, &self.units[f as usize])).map(|(f, u)| (f, u.team, u.pos)).collect();
        if flags.is_empty() {
            return;
        }
        let nearest = |team: u8, p: Vec2| {
            flags.iter().filter(|f| f.1 == team).map(|f| (f.0, f.2, f.2.distance(p))).min_by(|a, b| a.2.total_cmp(&b.2))
        };
        // Newcomers, and formations on their way to a flag.
        let mut blocks: HashMap<u32, (Vec2, Vec2, u8, Vec<usize>)> = HashMap::new();
        for i in 0..self.units.len() {
            let u = self.units[i];
            if u.flag != NONE || !u.defends() {
                continue;
            }
            if u.squad != NONE {
                let b = blocks.entry(self.squads[u.squad as usize].group).or_insert((u.pos, u.pos, u.team, Vec::new()));
                (b.0, b.1) = (b.0.min(u.pos), b.1.max(u.pos));
                b.3.push(i);
                continue;
            }
            let Some((f, at, _)) = nearest(u.team, u.pos) else { continue };
            // `slot` is where it stood watch before, if it ever did: when an
            // outer flag falls, they drop back to the next.
            let here = if u.slot == Vec2::ZERO { u.pos } else { u.slot };
            let stays = here.distance(at) <= GUARD_RADIUS && !blocks_move(self.walls.at(here));
            let u = &mut self.units[i];
            u.flag = f;
            u.slot = if stays { here } else { NO_POST };
        }

        // Who has arrived and needs a spot, and how many guards each flag has.
        let mut guards: HashMap<u32, usize> = HashMap::new();
        let mut arriving: Vec<(usize, Vec2)> = Vec::new();
        for i in 0..self.units.len() {
            let u = self.units[i];
            if u.flag == NONE {
                continue;
            }
            if u.slot != NO_POST {
                *guards.entry(u.flag).or_default() += 1;
                // Came all the way to the flag without finding a way to its
                // spot: it takes another one.
                let lost = u.target == NONE
                    && u.flags & F_CLEAR == 0
                    && u.slot.distance_squared(u.pos) > 16.0
                    && self.units.get(u.flag as usize).is_some_and(|f| f.pos.distance_squared(u.pos) < 100.0)
                    && !squads::walkable(&self.walls, u.pos, u.slot);
                if !lost {
                    continue;
                }
                self.units[i].slot = NO_POST;
            }
            // The route leads to whichever flag is the shortest walk.
            let Some((f, at, d)) = nearest(u.team, u.pos) else { continue };
            self.units[i].flag = f;
            *guards.entry(f).or_default() += 1;
            if d < WATCH_RINGS[WATCH_RINGS.len() - 1].0 + 8.0 {
                arriving.push((i, at));
            }
        }
        if blocks.is_empty() && arriving.is_empty() {
            return;
        }
        let mut taken = Taken::new(self.walls.size());
        for u in self.units.iter().filter(|u| u.flag != NONE && u.slot != NO_POST) {
            taken.add(u.slot, u.kind.stats().radius);
        }

        // Formations, the nearest ones first.
        let mut blocks: Vec<_> = blocks
            .into_iter()
            .filter_map(|(g, (mn, mx, team, members))| {
                let (f, at, d) = nearest(team, (mn + mx) * 0.5)?;
                Some((d, g, f, at, mn, mx, members))
            })
            .collect();
        blocks.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (d, _, f, at, mn, mx, members) in blocks {
            let mut shift = Vec2::ZERO;
            if at.clamp(mn, mx).distance(at) > GUARD_RADIUS {
                let mid = (mn + mx) * 0.5;
                let dir = (mid - at) / d;
                // Some way out from the flag, behind any that got there first.
                let half = (mx - mn) * 0.5;
                let mut out = ((half + 10.0) / dir.abs().max(Vec2::splat(1e-3))).min_element();
                while out < d && taken.any_in(at + dir * out - half - 2.0, at + dir * out + half + 2.0) {
                    out += 3.0;
                }
                shift = dir * (out.min(d) - d);
            }
            for i in members {
                let u = &mut self.units[i];
                let slot = (u.pos + shift).clamp(Vec2::splat(1.0), Vec2::splat(self.walls.size() - 1.0));
                u.flag = f;
                u.squad = NONE;
                u.slot = if blocks_move(self.walls.at(slot)) { NO_POST } else { slot };
                if u.slot != NO_POST {
                    taken.add(slot, u.kind.stats().radius);
                }
            }
        }

        // Everyone else, scattered around.
        let mut rings: HashMap<u32, (f32, f32)> = HashMap::new();
        for (i, at) in arriving {
            let u = self.units[i];
            let way = TO_FLAG + u.team as usize;
            if self.flow.ready & (1 << way) == 0 {
                continue;
            }
            if self.flow.dist_at(way, u.pos) == UNREACHABLE {
                // Sealed off from it: this will have to do.
                self.units[i].slot = u.pos;
                continue;
            }
            let (ring, gap) = *rings.entry(u.flag).or_insert_with(|| self.watch_ring(way, at, guards[&u.flag]));
            if u.pos.distance(at) > ring + 8.0 {
                continue;
            }
            if let Some(p) = self.watch_spot(i, at, ring, gap, &taken) {
                taken.add(p, u.kind.stats().radius);
                self.units[i].slot = p;
                self.units[i].flags |= F_CLEAR;
            }
        }
    }

    /// How far around a flag its guards spread out, and how far apart they
    /// stand, given the open ground there is within a short walk of it.
    fn watch_ring(&self, way: usize, at: Vec2, guards: usize) -> (f32, f32) {
        const SAMPLES: usize = 200;
        let n = guards as f32;
        let mut best = (0.0, 0.0);
        for (ring, room) in WATCH_RINGS {
            let open = (0..SAMPLES)
                .filter(|&k| {
                    let k = k as f32 + 0.5;
                    let p = at + Vec2::from_angle(k * 2.399_963) * ring * (k / SAMPLES as f32).sqrt();
                    self.good_watch(way, at, ring, p)
                })
                .count();
            let area = std::f32::consts::PI * ring * ring * open as f32 / SAMPLES as f32;
            best = (ring, (0.75 * (area / n).sqrt()).clamp(1.3, 4.5));
            if area >= n * room + 300.0 {
                break;
            }
        }
        best
    }

    /// Open ground clear of any walls, a short walk from the flag at `at`.
    fn good_watch(&self, way: usize, at: Vec2, ring: f32, p: Vec2) -> bool {
        p.min_element() > 1.5
            && p.max_element() < self.walls.size() - 1.5
            && p.distance_squared(at) > 16.0
            && [Vec2::ZERO, Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y].iter().all(|d| self.walls.at(p + *d * 1.4) == 0)
            && (self.flow.dist_at(way, p) as f32) < ring * 1.5 + 6.0
    }

    /// Somewhere open around the flag at `at` that guard `i` can walk straight
    /// to, with some room around it. None if it should keep walking for now.
    fn watch_spot(&mut self, i: usize, at: Vec2, ring: f32, gap: f32, taken: &Taken) -> Option<Vec2> {
        let u = self.units[i];
        let way = TO_FLAG + u.team as usize;
        let r = u.kind.stats().radius;
        let mut best: Option<Vec2> = None;
        let mut found = 0;
        for _ in 0..24 {
            let p = at + Vec2::from_angle(rr(&mut self.rng, 0.0, std::f32::consts::TAU)) * ring * rr(&mut self.rng, 0.0, 1.0).sqrt();
            if self.good_watch(way, at, ring, p) && taken.free(p, r, gap) && squads::walkable(&self.walls, u.pos, p) {
                // The handiest of a few, so they don't all cross over.
                if best.is_none_or(|b| p.distance_squared(u.pos) < b.distance_squared(u.pos)) {
                    best = Some(p);
                }
                found += 1;
                if found == 3 {
                    break;
                }
            }
        }
        if best.is_some() {
            return best;
        }
        // Held up by the crowd, or at the flag already: whatever is closest.
        let here = u.pos.distance(at);
        let stuck = here < ring && u.vel.length() < u.kind.stats().speed * 0.3;
        if !stuck && here > 10.0 {
            return None;
        }
        (0..160)
            .map(|k| u.pos + Vec2::from_angle(k as f32 * 2.399_963) * 0.9 * (k as f32).sqrt())
            .find(|&p| self.good_watch(way, at, ring, p) && taken.free(p, r, 1.3) && squads::walkable(&self.walls, u.pos, p))
            // Full up: right here, rather than pressing on toward the flag.
            .or(Some(u.pos))
    }

    /// Indices of every barracks on the field.
    pub fn barracks_indices(&self) -> &[u32] {
        &self.barracks
    }

    pub fn carrier_indices(&self) -> &[u32] {
        &self.carriers
    }

    pub fn flags(&self) -> impl Iterator<Item = &Unit> {
        self.flags.iter().filter_map(|&f| self.units.get(f as usize)).filter(|u| u.kind == Kind::Flag)
    }

    /// The barracks whose footprint covers `p`, if any.
    pub fn barracks_at(&self, p: Vec2) -> Option<usize> {
        self.barracks.iter().map(|&b| b as usize).find(|&b| {
            b < self.units.len() && {
                let u = &self.units[b];
                u.kind == Kind::Barracks && u.pos.distance_squared(p) <= u.kind.stats().radius.powi(2)
            }
        })
    }

    /// The troop carrier at `p`, if any.
    pub fn carrier_at(&self, p: Vec2) -> Option<usize> {
        self.carriers.iter().map(|&c| c as usize).find(|&c| {
            self.units.get(c).is_some_and(|u| u.kind == Kind::Carrier && u.hp > 0.0 && u.pos.distance_squared(p) <= (u.kind.stats().radius + 0.6).powi(2))
        })
    }

    /// Player placement. A troop dropped onto a barracks doesn't stand there:
    /// it fills the barracks, which then turns out that troop for that team.
    /// A barracks on top of another just gives that one its rate and limit.
    /// Returns true only if a new unit was placed.
    pub fn place(&mut self, kind: Kind, team: u8, pos: Vec2, facing: Vec2) -> bool {
        if kind == Kind::Barracks {
            if let Some(b) = self.barracks_at(pos) {
                let u = &mut self.units[b];
                if (u.rate, u.cap) != (self.place_rate, self.place_cap) {
                    (u.rate, u.cap) = (self.place_rate, self.place_cap);
                    u.special = 0.0;
                    self.rev += 1;
                }
                return false;
            }
        }
        if kind == Kind::Carrier {
            if let Some(c) = self.carrier_at(pos) {
                let u = &mut self.units[c];
                if u.cap != self.place_load.min(carrier::HOLDS) {
                    u.cap = self.place_load.min(carrier::HOLDS);
                    self.rev += 1;
                }
                return false;
            }
        }
        if kind.can_ride() {
            if let Some(c) = self.carrier_at(pos) {
                let u = &mut self.units[c];
                if u.garrison != kind as u8
                    || u.team != team
                    || u.omni != self.place_intel
                    || u.defend != self.place_defend
                    || u.last_seen != self.place_last_seen
                {
                    u.garrison = kind as u8;
                    u.team = team;
                    u.omni = self.place_intel;
                    u.defend = self.place_defend;
                    u.last_seen = self.place_last_seen;
                    self.rev += 1;
                    self.recount();
                }
                return false;
            }
        }
        if kind.can_garrison() {
            if let Some(b) = self.barracks_at(pos) {
                let u = &mut self.units[b];
                if u.garrison != kind as u8 || u.team != team || u.omni != self.place_intel || u.defend != self.place_defend {
                    u.defend = self.place_defend;
                    u.omni = self.place_intel;
                    u.garrison = kind as u8;
                    u.team = team;
                    u.special = 0.0;
                    self.rev += 1;
                    self.recount();
                }
                return false;
            }
        }
        self.spawn(kind, team, pos, facing)
    }

    /// Remove units and defenses inside an axis-aligned rectangle.
    pub fn erase_rect(&mut self, a: Vec2, b: Vec2) {
        let mn = a.min(b);
        let mx = a.max(b);
        let (x0, y0) = Walls::cell_of(mn);
        let (x1, y1) = Walls::cell_of(mx);
        for cy in y0.max(0)..=y1.min(self.walls.w as i32 - 1) {
            for cx in x0.max(0)..=x1.min(self.walls.w as i32 - 1) {
                // The lay of the land stays.
                if is_defense(self.walls.get(cx, cy)) {
                    self.walls.set_cell(cx, cy, super::Tile::Empty);
                }
            }
        }
        let had = self.mines.len();
        self.mines.retain(|m| !(m.pos.cmpge(mn).all() && m.pos.cmple(mx).all()));
        if self.mines.len() != had {
            self.rev += 1;
        }
        self.remove_units(|u| u.pos.x >= mn.x && u.pos.y >= mn.y && u.pos.x <= mx.x && u.pos.y <= mx.y);
    }

    /// Take troops off the map without them counting as killed.
    pub fn remove_units(&mut self, which: impl Fn(&Unit) -> bool) {
        let mut any = false;
        for u in &mut self.units {
            if which(u) {
                u.hp = 0.0;
                u.flags |= F_ERASED;
                any = true;
            }
        }
        if any {
            self.compact();
            // Erased troops aren't casualties to their block.
            let mut left = vec![0; self.squads.len()];
            for u in self.units.iter().filter(|u| u.squad != NONE) {
                left[u.squad as usize] += 1;
            }
            for (q, n) in self.squads.iter_mut().zip(left) {
                q.full = q.full.min(n);
            }
        }
    }

    /// Troops `which` change sides to `team`; returns how many weren't on it.
    fn convert(&mut self, which: &[usize], team: u8) -> usize {
        let mut n = 0;
        for &i in which {
            let u = &mut self.units[i];
            if u.team != team {
                u.team = team;
                // Old target may now be a friend; old jobs may be for the old side.
                u.target = NONE;
                u.retarget = 0.0;
                u.task = TASK_NONE;
                u.flags &= !F_HOLD;
                u.intel = 0;
                u.heard = 0;
                n += 1;
            }
        }
        if n > 0 {
            for i in 0..self.units.len() {
                let u = self.units[i];
                if u.flag != NONE && self.units.get(u.flag as usize).is_none_or(|f| f.team != u.team) {
                    self.units[i].flag = NONE;
                }
            }
            self.convert_squads(team);
            self.rev += 1;
            self.recount();
        }
        n
    }

    /// After a conversion to `team`: blocks that changed sides entirely stay
    /// together; troops split from their block leave it.
    fn convert_squads(&mut self, team: u8) {
        let mut whole = vec![true; self.squads.len()];
        for u in self.units.iter().filter(|u| u.squad != NONE) {
            whole[u.squad as usize] &= u.team == team;
        }
        let free = self.next_group();
        for (q, w) in self.squads.iter_mut().zip(&whole) {
            if *w && q.team != team {
                q.team = team;
                q.group += free;
            }
        }
        for u in self.units.iter_mut().filter(|u| u.squad != NONE) {
            if u.team != self.squads[u.squad as usize].team {
                u.squad = NONE;
            }
        }
    }

    /// An unused group id for blocks placed together.
    pub fn next_group(&self) -> u32 {
        self.squads.iter().map(|q| q.group + 1).max().unwrap_or(0)
    }

    pub fn clear_all(&mut self) {
        self.follow = NONE;
        self.selected.clear();
        self.selected_mines.clear();
        self.hands = None;
        self.immortal = false;
        self.units.clear();
        self.squads.clear();
        self.place_intel = true;
        self.place_defend = false;
        self.place_rate = 1.0;
        self.place_cap = NONE;
        self.walls.clear();
        self.resize(NAV_W);
        self.mines.clear();
        self.arena = MAP_SIZE;
        self.land = None;
        self.reset_battle_state();
    }

    /// Everything off the map but the lay of the land.
    pub fn clear_keep_terrain(&mut self) {
        let land: Vec<u8> = self.walls.tile.iter().map(|&t| if is_terrain(t) || t == super::Tile::Tree as u8 { t } else { 0 }).collect();
        let (arena, settings) = (self.arena, self.land);
        self.clear_all();
        self.set_land(&land);
        (self.arena, self.land) = (arena, settings);
    }

    /// A new map: everything on it goes, and the land is made from `land`
    /// (open ground all over if none).
    pub fn apply_terrain(&mut self, land: Option<super::terrain::Settings>) {
        self.clear_all();
        if let Some(s) = land {
            self.set_land(&super::terrain::generate(&s));
            self.arena = s.size;
            self.land = Some(s);
        }
        self.rev += 1;
        self.recount();
    }

    /// Put down the lay of the land, `tiles` for a map of their size.
    pub fn set_land(&mut self, tiles: &[u8]) {
        self.walls.set_terrain(tiles);
        self.resize(self.walls.w);
    }

    fn reset_battle_state(&mut self) {
        self.lag = 0.0;
        self.tracers.clear();
        self.sounds.clear();
        self.fx.clear();
        self.storms.clear();
        self.fires.clear();
        self.riders.clear();
        self.sightings.clear();
        self.news = [0; MAX_TEAMS];
        self.kills = [0; MAX_TEAMS];
        self.losses = [0; MAX_TEAMS];
        self.time = 0.0;
        self.tick = 0;
        self.flow_timer = 0.0;
        self.scouted.fill(f32::MIN);
        self.brain = Brain::default();
        self.beliefs = Beliefs::default();
        self.recount();
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot { units: self.units.clone(), squads: self.squads.clone(), walls: self.walls.clone(), mines: self.mines.clone(), riders: self.riders.clone(), arena: self.arena, land: self.land }
    }

    pub fn restore(&mut self, s: &Snapshot) {
        let v = self.walls.version;
        self.follow = NONE;
        self.hands = None;
        self.immortal = false;
        self.units = s.units.clone();
        let n = self.units.len() as u32;
        self.selected.retain(|&i| i < n);
        self.squads = s.squads.clone();
        self.walls = s.walls.clone();
        self.walls.version = v + 1;
        self.resize(self.walls.w);
        self.mines = s.mines.clone();
        self.arena = s.arena;
        self.land = s.land;
        self.reset_battle_state();
        self.riders = s.riders.clone();
    }

    pub fn recount(&mut self) {
        self.counts = [[0; KIND_COUNT]; MAX_TEAMS];
        self.barracks.clear();
        self.flags.clear();
        self.carriers.clear();
        self.brain.generals.clear();
        // Scouts are summed apart: their army isn't where they are.
        let mut sums = [[Vec2::ZERO; 2]; MAX_TEAMS];
        for (i, u) in self.units.iter().enumerate() {
            let t = u.team as usize;
            if u.kind == Kind::Carrier {
                // A carrier isn't a troop: whoever is in it is (those who got
                // in on the field are counted below).
                if let Some(k) = Kind::from_u8(u.garrison).filter(|_| u.packed() > 0) {
                    self.counts[t][k as usize] += u.cap;
                    sums[t][(k == Kind::Scout) as usize] += u.pos * u.cap as f32;
                }
            } else {
                self.counts[t][u.kind as usize] += 1;
                sums[t][(u.kind == Kind::Scout) as usize] += u.pos;
            }
            if u.kind == Kind::Barracks {
                self.barracks.push(i as u32);
            }
            if u.kind == Kind::Flag {
                self.flags.push(i as u32);
            }
            if u.kind == Kind::Carrier {
                self.carriers.push(i as u32);
            }
            if u.kind == Kind::General {
                self.brain.generals.push(i as u32);
            }
        }
        for r in &self.riders {
            let Some(c) = self.units.get(r.carrier as usize) else { continue };
            let k = r.unit.kind;
            self.counts[c.team as usize][k as usize] += 1;
            sums[c.team as usize][(k == Kind::Scout) as usize] += c.pos;
        }
        self.present = 0;
        let mut armies = 0u8;
        for t in 0..MAX_TEAMS {
            let scouts = self.counts[t][Kind::Scout as usize];
            let others = self.counts[t].iter().sum::<u32>() - scouts;
            self.present |= ((scouts + others > 0) as u8) << t;
            armies |= ((others > 0) as u8) << t;
            self.centroids[t] = match (others, scouts) {
                (0, 0) => None,
                (0, n) => Some(sums[t][1] / n as f32),
                (n, _) => Some(sums[t][0] / n as f32),
            };
        }
        self.hunting = 0;
        for t in 0..MAX_TEAMS {
            let others = !(1u8 << t);
            self.foes[t] = armies & others;
            if self.foes[t] == 0 {
                self.foes[t] = self.present & others;
                self.hunting |= 1 << t;
            }
        }
    }

    /// Nothing but flags left: nobody to take them.
    pub fn only_flags(&self) -> bool {
        self.flags.len() == self.units.len()
    }

    pub fn team_total(&self, t: usize) -> u32 {
        self.counts[t].iter().sum()
    }

    // ------------------------------------------------------------------ simulation

    /// One update of the battle: `steps` steps of `dt`, or as many as there's
    /// time for, so a huge battle sped up stays responsive. Frames drawn before the
    /// next one blend from how things were to how they are now (see `lag`).
    pub fn update(&mut self, dt: f32, steps: usize) {
        self.units.par_iter_mut().for_each(|u| u.was = u.look(0.0));
        self.batch = 0.0;
        let t0 = Instant::now();
        for _ in 0..steps {
            self.step(dt);
            self.batch += dt;
            if t0.elapsed() > self.budget {
                break;
            }
        }
    }

    /// How far behind the battle the frame being drawn is, in battle time.
    pub fn lag_time(&self) -> f32 {
        self.lag * self.batch
    }

    pub fn step(&mut self, dt: f32) {
        let t0 = Instant::now();
        self.tick += 1;
        self.time += dt;
        self.clock += dt * self.hands.map_or(1.0, |h| h.pace());
        self.grain = (dt / FULL_STEP).min(1.0);
        self.recount();
        // With two armies or more, everyone has better things to do than scouts.
        self.cgrid.build(&self.units, self.hunting != 0);
        if self.tick == 1 || self.tick % 15 == 0 {
            self.post_guards();
        }
        self.tgrid.build(&self.units);
        self.know_ground();
        self.stamp_barracks();
        self.count_attackers();
        self.find_rides();
        self.rally();
        if self.tick % 15 == 3 {
            self.command(dt * 15.0);
        } else if self.tick == 1 {
            self.weigh(0.0);
        }
        if self.tick % 15 == 1 {
            self.raise_alarms();
        }

        if self.tick == 1 {
            self.flow.forget();
        }
        self.flow.tick();
        self.flow_timer -= dt;
        // (A side that sees a wall in its way finds a way round it quickly.)
        let walls_changed = self.walls.version != self.flow_walls_version || self.beliefs.version != self.flow_beliefs_version;
        let want = self.tally_intel() | self.brain_fields();
        let lacks = self.flow.lacks(want, self.present);
        let due = self.flow_timer <= 0.0 || (walls_changed && self.flow_timer < 0.25);
        if lacks || (due && !self.flow.busy()) {
            self.mark_goals(want);
            self.mark_more_goals(want);
            self.mark_brain_goals(want);
            let goals = Goals {
                want,
                present: self.present,
                tiles: &self.walls.tile,
                occ: &self.cgrid.occ,
                here: &self.cgrid.here,
                report: &self.report_occ,
                explore: &self.explore_occ,
                flags: &self.flag_occ,
                sight: &self.sight_occ,
                flank: &self.brain.flank_occ,
                cost: &self.brain.cost,
                cw: self.brain.cw,
                near: &self.brain.near,
                seen: &self.beliefs.seen,
            };
            if lacks {
                self.flow.fill(&goals);
            }
            if due && !self.flow.busy() {
                self.flow.refresh(&goals);
                self.flow_timer = 0.35;
                self.flow_walls_version = self.walls.version;
                self.flow_beliefs_version = self.beliefs.version;
            }
        }

        let sight_from = self.sight_from();
        squads::update(
            &mut self.squads,
            &squads::Field {
                units: &self.units,
                walls: &self.walls,
                flow: &self.flow,
                tgrid: &self.tgrid,
                centroids: &self.centroids,
                foes: self.foes,
                dt,
                muster: self.tick == 1,
                sight_from,
                hold: std::array::from_fn(|t| self.brain.command[t].hold),
                command: &self.brain.command,
                brain: &self.brain,
            },
        );
        if self.tick % 120 == 60 {
            self.form_blocks();
        }

        // Think + move, in parallel. Each unit writes only its own next state
        // and emits events that are applied serially afterwards.
        let n = self.units.len();
        self.next.resize(n, Unit::default());
        let driven = self.driven();
        let mut own = Vec::new();
        let events: Vec<Vec<Ev>> = {
            let ctx = Ctx {
                units: &self.units,
                walls: &self.walls,
                cgrid: &self.cgrid,
                tgrid: &self.tgrid,
                flow: &self.flow,
                dt,
                time: self.time,
                present: self.present,
                centroids: &self.centroids,
                foes: self.foes,
                hunting: self.hunting,
                attackers: &self.attackers,
                bmap: &self.bmap,
                squads: &self.squads,
                ignorant: self.ignorant,
                learned: self.learned,
                scouts: &self.scouts,
                scouted: &self.scouted,
                scout_claims: &self.scout_claims,
                scout_count: self.scout_count,
                sectors: self.sectors,
                driven,
                sightings: &self.sightings,
                sight_from: self.sight_from(),
                news: self.news,
                news_about: self.news_about,
                unheard: self.unheard,
                arena: self.arena,
                grain: self.grain,
                tick: self.tick,
                brain: &self.brain,
                ease: Ease::new(dt),
            };
            const CHUNK: usize = 512;
            let events = self
                .next
                .par_chunks_mut(CHUNK)
                .enumerate()
                .map(|(ci, out)| {
                    let mut ev = Vec::new();
                    let base = ci * CHUNK;
                    for (j, o) in out.iter_mut().enumerate() {
                        *o = think(base + j, &ctx, &mut ev);
                    }
                    ev
                })
                .collect();
            if let (Some(hands), true) = (&self.hands, (driven as usize) < self.next.len()) {
                self.next[driven as usize] = pilot::think(driven as usize, &ctx, hands, &mut own);
                pilot::barge(driven as usize, &ctx, &mut self.next);
                let n = &self.next[driven as usize];
                if n.kind == Kind::Flash {
                    let from = ctx.units[driven as usize].pos;
                    let piece = if hands.pace() > 1.5 { SLOW_TRAIL } else { TRAIL };
                    if n.pos == from || self.trail.distance(from) > piece {
                        self.trail = from;
                    }
                    if n.pos.distance(self.trail) > piece {
                        own.push(Ev::Streak { from: self.trail, to: n.pos, team: n.team });
                        self.trail = n.pos;
                    }
                }
            }
            events
        };

        std::mem::swap(&mut self.units, &mut self.next);

        for evs in events {
            for e in evs {
                self.apply(e);
            }
        }
        self.by_player = true;
        own.into_iter().for_each(|e| self.apply(e));
        self.by_player = false;

        self.run_barracks(dt);
        self.run_mines();
        self.run_fires(dt);
        self.tell_sightings();
        self.run_storms(dt);
        self.update_tracers(dt);
        self.fx.update(dt);
        self.run_bombers();
        self.process_deaths();
        self.last_step_ms = t0.elapsed().as_secs_f32() * 1000.0;
    }

    /// Who knows what: fills `ignorant` and `learned`, records the ground
    /// scouts have seen, and returns the extra flow fields needed (bit each).
    fn tally_intel(&mut self) -> u64 {
        self.ignorant = [0; MAX_TEAMS];
        self.learned = [0; MAX_TEAMS];
        self.unheard = 0;
        let mut want = 0u64;
        self.scouts.clear();
        self.scout_count = [0; MAX_TEAMS];
        self.scout_claims.clear();
        self.scout_claims.resize(self.sectors * self.sectors * MAX_TEAMS, 0);
        for (i, u) in self.units.iter().enumerate() {
            let t = u.team as usize;
            let enemies = self.present & !(1u8 << t);
            let intel = u.intel & enemies;
            // What such a scout knows, it doesn't pass on as such.
            if !u.last_seen {
                self.learned[t] |= intel;
            }
            if u.flag != NONE && (u.target != NONE || u.slot.distance_squared(u.pos) > 36.0) {
                want |= 1 << (TO_FLAG + t);
            }
            if u.omni {
                continue;
            }
            if u.kind != Kind::Scout {
                if !u.kind.is_static() && u.heard < self.news[t] {
                    self.unheard |= 1 << t;
                }
                self.ignorant[t] |= enemies & !intel;
                if intel != enemies {
                    want |= (intel as u64) << TO_TEAM;
                }
                continue;
            }
            self.scouts.push(i as u32);
            self.scout_count[t] += 1;
            if u.task != TASK_REPORT {
                let (a, b) = (sector_of(u.pos, self.sectors), sector_of(u.slot, self.sectors));
                let base = t * self.sectors * self.sectors;
                self.scout_claims[base + a] = self.scout_claims[base + a].saturating_add(1);
                if b != a {
                    self.scout_claims[base + b] = self.scout_claims[base + b].saturating_add(1);
                }
            }
            match u.task {
                TASK_REPORT => want |= 1 << (TO_REPORT + t),
                TASK_DETOUR => want |= 1 << (TO_EXPLORE + t),
                _ => {}
            }
            // Looks around a few times a second.
            if (self.tick + u.seed as u64) % 12 != 0 {
                continue;
            }
            let (sx, sy) = ((u.pos.x / SECTOR) as usize, (u.pos.y / SECTOR) as usize);
            let (sx, sy) = (sx.min(self.sectors - 1), sy.min(self.sectors - 1));
            for y in sy.saturating_sub(3)..=(sy + 3).min(self.sectors - 1) {
                for x in sx.saturating_sub(3)..=(sx + 3).min(self.sectors - 1) {
                    let p = sector_center(y * self.sectors + x, self.sectors);
                    if p.distance(u.pos) < SCOUT_SWEEP && self.walls.los(u.pos, p) {
                        self.scouted[t * self.sectors * self.sectors + y * self.sectors + x] = self.time;
                    }
                }
            }
        }
        want | (self.sighted() as u64) << TO_SIGHT
    }

    /// Mark where the report, explore and flag flow fields lead.
    fn mark_goals(&mut self, want: u64) {
        let teams = |base: usize| ((want >> base) & 0xFF) as u8;
        let report = teams(TO_REPORT);
        if report != 0 {
            let mut carried = [0u8; MAX_TEAMS];
            for u in self.units.iter().filter(|u| u.kind == Kind::Scout && !u.last_seen) {
                carried[u.team as usize] |= u.intel;
            }
            self.report_occ.clear();
            self.report_occ.resize(self.walls.w * self.walls.w, 0);
            let untold = self.untold();
            for u in self.units.iter().filter(|u| u.kind != Kind::Scout && report & (1 << u.team) != 0) {
                let news = carried[u.team as usize] & self.present & !(1 << u.team);
                let unheard = !u.omni && !u.kind.is_static() && u.heard < self.news[u.team as usize];
                if news & !u.known() != 0 || untold & (1 << u.team) != 0 || unheard {
                    self.report_occ[self.cgrid.cell_index(u.pos)] |= 1 << u.team;
                }
            }
        }
        if teams(TO_FLAG) != 0 {
            self.flag_occ.clear();
            self.flag_occ.resize(self.walls.w * self.walls.w, 0);
            for &f in &self.flags {
                let u = &self.units[f as usize];
                self.flag_occ[self.cgrid.cell_index(u.pos)] |= 1 << u.team;
            }
        }
        let explore = teams(TO_EXPLORE);
        if explore != 0 {
            self.explore_occ.clear();
            self.explore_occ.resize(self.walls.w * self.walls.w, 0);
            for t in (0..MAX_TEAMS).filter(|t| explore & (1 << t) != 0) {
                for k in 0..self.sectors * self.sectors {
                    if super::terrain::outside(self.arena, sector_center(k, self.sectors)) {
                        continue;
                    }
                    if self.time - self.scouted[t * self.sectors * self.sectors + k] > SCOUT_STALE {
                        self.explore_occ[self.cgrid.cell_index(sector_center(k, self.sectors))] |= 1 << t;
                    }
                }
            }
        }
    }

    /// Where the sighting field leads.
    fn mark_more_goals(&mut self, want: u64) {
        if (want >> TO_SIGHT) & 0xFF != 0 {
            self.sight_occ.clear();
            self.sight_occ.resize(self.walls.w * self.walls.w, 0);
            for s in self.sightings.iter().filter(|s| s.told) {
                self.sight_occ[self.cgrid.cell_index(s.pos)] |= 1 << s.team;
            }
        }
    }

    /// Find out which flags have enemies close by or fighting their guards up
    /// close, and let all their guards know.
    fn raise_alarms(&mut self) {
        let mut flags: Vec<(usize, Unit, u8)> = self.flags.iter().map(|&f| (f as usize, self.units[f as usize], 0)).collect();
        if flags.is_empty() {
            return;
        }
        let fights = |u: &Unit| !u.kind.is_static() && u.kind != Kind::Scout;
        for u in &self.units {
            if fights(u) {
                for (_, f, by) in flags.iter_mut().filter(|f| f.1.team != u.team) {
                    if u.pos.distance_squared(f.pos) < GUARD_ZONE * GUARD_ZONE {
                        *by |= 1 << u.team;
                    }
                }
            }
            if u.flag != NONE && u.flags & F_ENGAGED != 0 {
                let Some(o) = self.units.get(u.target as usize).filter(|o| o.team != u.team && fights(o)) else { continue };
                if o.pos.distance_squared(if u.slot == NO_POST { u.pos } else { u.slot }) < GUARD_NEAR * GUARD_NEAR {
                    if let Some(f) = flags.iter_mut().find(|f| f.0 == u.flag as usize) {
                        f.2 |= 1 << o.team;
                    }
                }
            }
        }
        for (f, _, by) in &flags {
            self.units[*f].invaders = *by;
        }
        if flags.iter().any(|f| f.2 != 0) {
            for i in 0..self.units.len() {
                let Some(f) = self.units.get(self.units[i].flag as usize).filter(|f| f.kind == Kind::Flag) else { continue };
                let by = f.invaders;
                if by != 0 && f.team == self.units[i].team {
                    learn(&mut self.units[i], by);
                }
            }
        }
    }

    /// Mark which nav cells each barracks covers (units are kept out of them).
    fn stamp_barracks(&mut self) {
        for &c in &self.bmap_cells {
            self.bmap[c as usize] = NONE;
        }
        self.bmap_cells.clear();
        for &b in &self.barracks {
            let u = &self.units[b as usize];
            let r = u.kind.stats().radius + 1.0;
            let (x0, y0) = Walls::cell_of(u.pos - Vec2::splat(r));
            let (x1, y1) = Walls::cell_of(u.pos + Vec2::splat(r));
            for cy in y0.max(0)..=y1.min(self.walls.w as i32 - 1) {
                for cx in x0.max(0)..=x1.min(self.walls.w as i32 - 1) {
                    let idx = cy as usize * self.walls.w + cx as usize;
                    self.bmap[idx] = b;
                    self.bmap_cells.push(idx as u32);
                }
            }
        }
    }

    /// Tally how many enemies currently target each unit.
    fn count_attackers(&mut self) {
        let n = self.units.len();
        self.attackers.clear();
        self.attackers.resize(n, 0);
        for u in &self.units {
            let t = u.target as usize;
            if u.target != NONE && t < n && self.units[t].team != u.team {
                self.attackers[t] = self.attackers[t].saturating_add(1);
            }
        }
    }

    /// Set off every vest that was triggered or whose wearer was killed this
    /// tick. Blasts can kill enemy bombers, so repeat until nothing is left.
    /// Must run before dead units are compacted away.
    fn run_bombers(&mut self) {
        if self.counts.iter().all(|c| c[Kind::Bomber as usize] == 0) {
            return;
        }
        let s = Kind::Bomber.stats();
        loop {
            let mut any = false;
            for i in 0..self.units.len() {
                let u = self.units[i];
                if u.kind != Kind::Bomber || u.task == TASK_DETONATED || (u.hp > 0.0 && u.task != TASK_DETONATE) {
                    continue;
                }
                any = true;
                let survives = self.immortal && i as u32 == self.driven();
                if survives {
                    self.units[i].task = TASK_NONE;
                } else {
                    self.units[i].hp = 0.0;
                    self.units[i].task = TASK_DETONATED;
                }
                // Whoever they were running at takes the full force if reached.
                let direct = self
                    .units
                    .get(u.target as usize)
                    .filter(|t| t.pos.distance(u.pos) <= t.kind.stats().radius + s.radius + s.range + 0.5)
                    .map_or(NONE, |_| u.target);
                self.sound(u.pos, SoundKind::Explosion);
                self.by_player = i as u32 == self.driven();
                self.blast(u.pos, s.splash, s.damage, u.team, s.pierce, direct, Hit::Vest);
                self.by_player = false;
                if survives {
                    continue;
                }
                for k in 0..5 {
                    let (off, size) = if k == 0 { (0.0, 3.0) } else { (rr(&mut self.rng, 1.2, 3.2), rr(&mut self.rng, 1.0, 2.0)) };
                    let dir = Vec2::from_angle(self.rng.f32() * std::f32::consts::TAU);
                    self.fx.decal(Decal {
                        pos: u.pos + dir * off,
                        size,
                        rot: self.rng.f32() * 6.28,
                        color: blood(u.team, 0.40, 0.8),
                        kind: 0,
                        seed: self.rng.f32(),
                    });
                }
            }
            if !any {
                break;
            }
        }
    }

    /// Filled barracks turn out troops at their own rate, up to their limit,
    /// while there is an enemy on the field.
    fn run_barracks(&mut self, dt: f32) {
        if self.barracks.is_empty() {
            return;
        }
        let list = self.barracks.clone();
        // How many of each one's troops are still around, if it matters.
        let mut out: HashMap<u32, u32> = HashMap::new();
        if list.iter().any(|&b| self.units[b as usize].cap != NONE) {
            for u in self.units.iter().filter(|u| u.home != NONE && u.hp > 0.0) {
                *out.entry(u.home).or_default() += 1;
            }
        }
        for b in list {
            let b = b as usize;
            let u = self.units[b];
            if u.kind != Kind::Barracks || u.hp <= 0.0 || u.garrison == EMPTY_GARRISON {
                continue;
            }
            let Some(kind) = Kind::from_u8(u.garrison) else { continue };
            let enemies = self.foes[u.team as usize];
            if enemies == 0 {
                continue;
            }
            self.units[b].special -= dt;
            if self.units[b].special > 0.0 {
                continue;
            }
            let room = u.cap.saturating_sub(out.get(&(b as u32)).copied().unwrap_or(0)) as usize;
            if room == 0 || u.rate <= 0.0 {
                // Full: the next one is ready as soon as there's room.
                self.units[b].special = 0.0;
                continue;
            }
            // At high rates several are due at once.
            let late = -self.units[b].special;
            let due = ((late * u.rate) as usize).saturating_add(1);
            self.units[b].special = (due as f32 / u.rate - late).max(0.0);
            let due = due.min(room).min(MAX_UNITS.saturating_sub(self.units.len()));
            // March out toward the nearest enemy army.
            let mut face = u.dir;
            let mut bd = f32::MAX;
            for t in 0..MAX_TEAMS {
                if enemies & (1 << t) != 0 {
                    if let Some(cp) = self.centroids[t] {
                        let d = cp.distance_squared(u.pos);
                        if d < bd {
                            bd = d;
                            face = (cp - u.pos).normalize_or(u.dir);
                        }
                    }
                }
            }
            // Out the front door; the side and back doors if the front is walled off.
            let out = u.kind.stats().radius + kind.stats().radius + 0.35;
            let side = u.right();
            // A crowd coming out at once needs more ground than the doorstep.
            let spread = (due as f32 - 1.0).sqrt() * 0.6;
            'recruits: for _ in 0..due {
                for d in [u.dir, side, -side, -u.dir] {
                    let step = u.pos + d * out;
                    let across = Vec2::new(-d.y, d.x);
                    let mut p = step + across * rr(&mut self.rng, -1.4, 1.4);
                    if spread > 0.0 {
                        let far = p + d * rr(&mut self.rng, 0.0, spread) + across * rr(&mut self.rng, -spread, spread);
                        if squads::walkable(&self.walls, step, far) {
                            p = far;
                        }
                    }
                    if self.spawn(kind, u.team, p, face) {
                        // Recruits know what their barracks knows.
                        let r = self.units.last_mut().unwrap();
                        r.omni = u.omni && kind != Kind::Scout;
                        r.intel = if kind == Kind::Scout { 0 } else { u.intel };
                        r.defend = u.defend;
                        r.home = b as u32;
                        // Off to a spot of its own, not its place in the doorway.
                        r.slot = NO_POST;
                        self.units[b].flash = 1.0;
                        continue 'recruits;
                    }
                }
                // Walled in on every side.
                break;
            }
        }
    }

    /// The unit the player controls, or NONE.
    pub fn driven(&self) -> u32 {
        if self.hands.is_some() { self.follow } else { NONE }
    }

    /// How much shorter the lights of the player's own doing last in Flashtime,
    /// where they'd linger for seconds and pile up.
    fn lasting(&self) -> f32 {
        let pace = self.hands.filter(|_| self.by_player).map_or(1.0, |h| h.pace());
        (4.0 / pace).min(1.0)
    }

    fn sound(&mut self, pos: Vec2, kind: SoundKind) {
        if self.sounds.len() < MAX_SOUND_EVENTS {
            self.sounds.push(SoundEvent { pos, kind, own: self.by_player });
        }
    }

    fn apply(&mut self, e: Ev) {
        match e {
            Ev::Fire { shooter, target } => self.fire(shooter as usize, target as usize),
            Ev::Shoot { shooter, at } => self.shoot(shooter as usize, at),
            Ev::Shell { shooter, cell } => {
                let u = self.units[shooter as usize];
                let s = u.kind.stats();
                self.sound(u.pos, SoundKind::Cannon);
                let center = Vec2::new((cell as usize % self.walls.w) as f32 + 0.5, (cell as usize / self.walls.w) as f32 + 0.5) * CELL;
                self.explode(center - u.dir * CELL * 0.4, s.splash, s.damage, u.team, s.pierce, NONE);
            }
            Ev::Punch { shooter, target, mass } => self.punch(shooter as usize, target as usize, mass),
            Ev::Lightning { shooter, target, at } => self.lightning(shooter as usize, target, at),
            Ev::Thunderbolt { shooter, target, at } => self.thunderbolt(shooter as usize, target, at),
            Ev::Storm { pos, team } => self.call_storm(pos, team),
            Ev::Clap { shooter } => self.thunderclap(shooter as usize),
            Ev::Ride { from, to, team } => self.ride(from, to, team),
            Ev::Sighted { team, enemy, pos, by } => self.note_sighting(team, enemy, pos, by),
            Ev::Unload { carrier, count } => self.unload(carrier as usize, count),
            Ev::Board { carrier, troop } => self.board(carrier as usize, troop as usize),
            Ev::Streak { from, to, team } => {
                if self.tracers.len() < MAX_TRACERS {
                    self.tracers.push(Tracer {
                        from,
                        to,
                        t: 0.0,
                        dur: 0.14 * self.lasting(),
                        target: NONE,
                        dmg: 0.0,
                        team,
                        wall: NONE,
                        width: 0.16,
                        color: team_lightning(team),
                        len: 0.0,
                        splash: 0.0,
                        pierce: 0.0,
                        scout: false,
                        style: 3,
                        live: false,
                        own: false,
                        lethal: false,
                    });
                }
            }
            Ev::Heal { target, amount } => {
                let r = self.rng.f32();
                let u = &mut self.units[target as usize];
                let max = u.kind.stats().hp;
                if u.hp > 0.0 {
                    u.hp = (u.hp + amount).min(max);
                    let p = u.pos;
                    if r < 0.05 * self.grain {
                        self.fx.spawn(Particle {
                            pos: p + Vec2::new(self.rng.f32() - 0.5, self.rng.f32() - 0.5),
                            vel: Vec2::new(0.0, -1.2),
                            life: 0.6,
                            max_life: 0.6,
                            size: 0.35,
                            grow: 0.2,
                            drag: 0.5,
                            color: [0.4, 2.2, 0.6, 1.0],
                            kind: PKind::Glow,
                        });
                    }
                }
            }
            Ev::Repair { target, amount } => {
                let r = self.rng.f32();
                let u = &mut self.units[target as usize];
                let max = u.kind.stats().hp;
                if u.hp > 0.0 && u.hp < max {
                    u.hp = (u.hp + amount).min(max);
                    let p = u.pos;
                    if r < 0.08 * self.grain {
                        self.weld_sparks(p);
                    }
                }
            }
            Ev::RepairCell { cell, amount } => {
                self.walls.repair(cell as usize, amount);
                if self.rng.f32() < 0.06 * self.grain {
                    let p = cell_center(cell as usize, self.walls.w);
                    self.weld_sparks(p);
                }
            }
            Ev::Build { cell, tile } => {
                let c = cell as usize;
                if self.walls.tile[c] == 0 && self.cgrid.cell(c).is_empty() {
                    self.walls.build(c, super::Tile::from_u8(tile));
                    let p = cell_center(c, self.walls.w);
                    for _ in 0..4 {
                        let a = self.rng.f32() * std::f32::consts::TAU;
                        self.fx.spawn(Particle {
                            pos: p,
                            vel: Vec2::from_angle(a) * rr(&mut self.rng, 0.5, 1.5),
                            life: 0.8,
                            max_life: 0.8,
                            size: 0.5,
                            grow: 1.0,
                            drag: 2.0,
                            color: [0.50, 0.44, 0.33, 0.45],
                            kind: PKind::Smoke,
                        });
                    }
                }
            }
            Ev::Wall { cell, dmg, pos } => {
                let destroyed = self.walls.damage(cell as usize, dmg);
                let n = if destroyed { 10 } else { 2 };
                for _ in 0..n {
                    let a = self.rng.f32() * std::f32::consts::TAU;
                    let sp = 0.5 + self.rng.f32() * if destroyed { 3.0 } else { 1.5 };
                    self.fx.spawn(Particle {
                        pos,
                        vel: Vec2::from_angle(a) * sp,
                        life: 0.9,
                        max_life: 0.9,
                        size: if destroyed { 0.8 } else { 0.4 },
                        grow: 1.2,
                        drag: 2.0,
                        color: [0.42, 0.40, 0.36, 0.55],
                        kind: PKind::Smoke,
                    });
                }
                if destroyed {
                    let cx = (cell as usize % self.walls.w) as f32;
                    let cy = (cell as usize / self.walls.w) as f32;
                    self.fx.decal(Decal {
                        pos: Vec2::new((cx + 0.5) * CELL, (cy + 0.5) * CELL),
                        size: CELL * 1.3,
                        rot: self.rng.f32() * 6.28,
                        color: [0.20, 0.19, 0.17, 0.6],
                        kind: 2,
                        seed: self.rng.f32(),
                    });
                }
            }
        }
    }


    fn weld_sparks(&mut self, p: Vec2) {
        for _ in 0..3 {
            let a = self.rng.f32() * std::f32::consts::TAU;
            self.fx.spawn(Particle {
                pos: p + Vec2::new(rr(&mut self.rng, -0.4, 0.4), rr(&mut self.rng, -0.4, 0.4)),
                vel: Vec2::from_angle(a) * rr(&mut self.rng, 1.0, 4.0),
                life: 0.25,
                max_life: 0.25,
                size: 0.1,
                grow: 0.0,
                drag: 4.0,
                color: [3.5, 2.8, 1.4, 1.0],
                kind: PKind::Spark,
            });
        }
    }

    fn fire(&mut self, s: usize, t: usize) {
        let su = self.units[s];
        let tu = self.units[t];
        if tu.hp <= 0.0 {
            return;
        }
        let st = su.kind.stats();
        let ts = tu.kind.stats();
        // Slow projectiles (rockets, shells) aim where the target is heading.
        let aim = if !st.melee && st.bullet_speed > 0.0 && st.bullet_speed < 200.0 {
            let t_flight = tu.pos.distance(su.pos) / st.bullet_speed;
            tu.pos + tu.vel * t_flight
        } else {
            tu.pos
        };
        let delta = aim - su.pos;
        let d = delta.length().max(1e-3);
        let dir = delta / d;

        if su.kind == Kind::Flamer {
            self.flame(s, dir);
            return;
        }
        self.sound(su.pos, attack_sound(su.kind));

        if su.kind == Kind::Shotgunner {
            self.buckshot(s, t as u32, dir);
            return;
        }
        if st.melee && su.kind.cleave() > 1 {
            self.cleave(s, t, dir);
            return;
        }
        if st.melee {
            if self.rng.f32() < st.accuracy {
                let dmg = st.damage * (1.0 - tu.kind.melee_armor()) * rr(&mut self.rng, 0.8, 1.2);
                self.damage_unit(t, dmg, su.team, dir, Hit::Melee);
            }
            let contact = su.pos + dir * (st.radius + 0.25);
            for _ in 0..3 {
                let side = Vec2::new(-dir.y, dir.x) * rr(&mut self.rng, -3.0, 3.0);
                self.fx.spawn(Particle {
                    pos: contact,
                    vel: side + dir * rr(&mut self.rng, 0.5, 2.0),
                    life: 0.12,
                    max_life: 0.12,
                    size: 0.12,
                    grow: 0.0,
                    drag: 6.0,
                    color: [2.5, 2.6, 3.0, 1.0],
                    kind: PKind::Spark,
                });
            }
            return;
        }

        let mut p = st.accuracy * (1.0 - 0.5 * (d / st.range).min(1.0).powi(2));
        // Hard to aim while keeping your head down.
        p *= match su.mood {
            MOOD_PINNED if su.flags & F_HOLD == 0 && su.flag == NONE => 0.6,
            MOOD_BROKEN => 0.35,
            _ => 1.0,
        };
        if tu.vel.length_squared() > 1.0 {
            p *= 0.8;
        }
        let cover = if st.indirect { None } else { self.walls.cover(tu.pos, dir) };
        let cover_mult = if cover.is_some() { 0.45 } else { 1.0 };
        let roll = self.rng.f32();
        let muzzle = muzzle_of(&su);

        let (to, target, dmg, wall) = if st.indirect {
            // Shells land around the target: close on a "hit", scattered on a miss.
            let spread = if roll < p { 1.5 } else { 7.0 };
            let off = Vec2::new(rr(&mut self.rng, -spread, spread), rr(&mut self.rng, -spread, spread));
            (aim + off, NONE, 0.0, NONE)
        } else if roll < p * cover_mult {
            let dmg = st.damage * (1.0 - ts.armor * (1.0 - st.pierce)) * rr(&mut self.rng, 0.85, 1.15);
            let jitter = Vec2::new(rr(&mut self.rng, -0.2, 0.2), rr(&mut self.rng, -0.2, 0.2));
            (aim + jitter, t as u32, dmg, NONE)
        } else if let (Some(c), true) = (cover, roll < p) {
            let cx = (c % self.walls.w) as f32;
            let cy = (c / self.walls.w) as f32;
            let center = Vec2::new((cx + 0.5) * CELL, (cy + 0.5) * CELL);
            let to = center + Vec2::new(rr(&mut self.rng, -0.6, 0.6), rr(&mut self.rng, -0.6, 0.6));
            (to, NONE, st.damage * 0.5, c as u32)
        } else if st.splash > 0.0 {
            // A shell that misses still lands close and explodes.
            let side = Vec2::new(-dir.y, dir.x) * rr(&mut self.rng, -2.0, 2.0);
            let over = dir * rr(&mut self.rng, -1.5, 4.0);
            (aim + side + over, NONE, 0.0, NONE)
        } else {
            let side = Vec2::new(-dir.y, dir.x) * rr(&mut self.rng, -2.5, 2.5);
            let over = dir * rr(&mut self.rng, 0.5, 9.0);
            (aim + side + over, NONE, 0.0, NONE)
        };
        // Whoever is hit, or has a shell land among them, learns how far
        // off the enemy's guns reach them, and from where. Shells come from
        // guns that reach a lot further than where they happen to land.
        if target != NONE || st.splash > 0.0 {
            let reach = if st.indirect { st.range } else { d };
            self.brain.fired_on(tu.team, su.pos, reach, st.indirect, self.time);
        }
        // Shells deal their damage through the explosion, wherever they land.
        let dmg = if st.splash > 0.0 { st.damage * rr(&mut self.rng, 0.9, 1.1) } else { dmg };
        self.launch(&su, muzzle, Shot { to, target, dmg, wall, live: false });
    }

    /// The player's shot: it goes where they point, and hits whoever it meets.
    /// Shells come down there; bullets fly on as far as they go.
    fn shoot(&mut self, s: usize, at: Vec2) {
        let su = self.units[s];
        let st = su.kind.stats();
        if su.hp <= 0.0 {
            return;
        }
        if su.kind == Kind::Flamer {
            self.flame(s, (at - su.pos).normalize_or(su.dir));
            return;
        }
        self.sound(su.pos, attack_sound(su.kind));
        let d = at.distance(su.pos);
        if su.kind == Kind::Shotgunner {
            self.buckshot(s, NONE, (at - su.pos).normalize_or(su.dir));
            return;
        }
        let dmg = st.damage * rr(&mut self.rng, 0.85, 1.15);
        let muzzle = muzzle_of(&su);
        if st.indirect {
            let off = Vec2::from_angle(self.rng.f32() * TAU) * self.rng.f32() * 1.5;
            let to = su.pos + (at - su.pos).normalize_or(su.dir) * d.clamp(st.min_range, st.range) + off;
            self.launch(&su, muzzle, Shot { to, target: NONE, dmg, wall: NONE, live: false });
            return;
        }
        // Somebody or something closer than the end of the barrel.
        let blocked = self.first_met(su.team, su.pos, muzzle).is_some();
        let from = if blocked { su.pos } else { muzzle };
        let near = d < from.distance(su.pos) + 2.0;
        let aim = if near { su.dir } else { (at - from).normalize_or(su.dir) };
        let off = (rr(&mut self.rng, -1.0, 1.0) + rr(&mut self.rng, -1.0, 1.0)) * 0.5 * pilot::spread(su.kind);
        let far = if st.splash > 0.0 { at.distance(from).min(st.range) } else { st.range };
        let to = from + Vec2::from_angle(off).rotate(aim) * far;
        self.launch(&su, from, Shot { to, target: NONE, dmg, wall: NONE, live: true });
    }

    /// The first enemy of `team` or wall on the way from `a` to `b`: where, and
    /// the unit or the wall cell (the other is NONE).
    fn first_met(&self, team: u8, a: Vec2, b: Vec2) -> Option<(Vec2, u32, u32)> {
        let len = a.distance(b);
        let dir = (b - a).try_normalize()?;
        let (mut dist, mut unit, mut wall) = (len, NONE, NONE);
        let mut d = 0.0;
        while d <= len {
            let (x, y) = Walls::cell_of(a + dir * d);
            if self.walls.in_bounds(x, y) && blocks_los(self.walls.get(x, y)) {
                (dist, wall) = (d, (y as usize * self.walls.w + x as usize) as u32);
                break;
            }
            d += CELL * 0.1;
        }
        // Troops are up to this big, and have moved since the grid was made.
        let wide = Vec2::splat(4.0);
        let ((x0, y0), (x1, y1)) = (Walls::cell_of(a.min(b) - wide), Walls::cell_of(a.max(b) + wide));
        for y in y0.max(0)..=y1.min(self.walls.w as i32 - 1) {
            for x in x0.max(0)..=x1.min(self.walls.w as i32 - 1) {
                for &j in self.cgrid.cell(y as usize * self.walls.w + x as usize) {
                    let Some(u) = self.units.get(j as usize).filter(|u| u.team != team && u.hp > 0.0) else { continue };
                    let at = u.pos - a;
                    let (along, off) = (at.dot(dir), at.perp_dot(dir));
                    let r = u.kind.stats().radius + 0.15;
                    if off.abs() >= r {
                        continue;
                    }
                    let half = (r * r - off * off).sqrt();
                    if along + half > 0.0 && along - half < dist {
                        (dist, unit, wall) = ((along - half).max(0.0), j, NONE);
                    }
                }
            }
        }
        (unit != NONE || wall != NONE).then(|| (a + dir * dist, unit, wall))
    }

    /// Stop a live shot at whatever it came across in the last `dt`.
    fn meet(&mut self, tr: &mut Tracer, dt: f32) {
        let on = |t: f32| tr.from.lerp(tr.to, (t / tr.dur).clamp(0.0, 1.0));
        let Some((at, unit, wall)) = self.first_met(tr.team, on(tr.t - dt), on(tr.t)) else { return };
        let dir = (tr.to - tr.from).normalize_or_zero();
        tr.to = at;
        tr.dur = tr.t;
        tr.target = unit;
        tr.wall = wall;
        if tr.splash > 0.0 {
            return;
        }
        if let Some(u) = self.units.get(unit as usize) {
            let cover = self.walls.cover(u.pos, dir).filter(|_| self.rng.f32() > 0.45);
            if let Some(cell) = cover {
                (tr.target, tr.wall) = (NONE, cell as u32);
                tr.dmg *= 0.5;
            } else {
                tr.dmg *= 1.0 - u.kind.stats().armor * (1.0 - tr.pierce);
            }
        } else {
            tr.dmg *= 0.5;
        }
    }

    /// A railgun slug arriving: the beam it leaves hanging in the air, and
    /// where it hits a small flash, a shockwave, a few sparks and a scorch
    /// mark, with ionized motes drifting off the length of the beam. (No
    /// blast at the gun: only where it hits.)
    fn rail_impact(&mut self, tr: &Tracer, dir: Vec2) {
        let big = tr.width / 0.13;
        let calm = rail_calm(&self.fx);
        let [r, g, b] = tr.color.map(|c| c * calm);
        // Many at once: shorter beams, fewer sparks, no motes.
        let busy = self.fx.beams.len() > 200;
        let life = if busy { 0.4 } else { 0.9 } * big.sqrt();
        self.fx.beam(super::fx::Beam {
            from: tr.from,
            to: tr.to,
            life,
            max_life: life,
            width: tr.width,
            color: tr.color,
            seed: self.rng.f32(),
        });
        self.fx.spawn(Particle {
            pos: tr.to,
            vel: Vec2::ZERO,
            life: 0.2,
            max_life: 0.2,
            size: 0.4 * big,
            grow: 1.2 * big,
            drag: 0.0,
            color: [r * 0.15 + 0.1 * calm, g * 0.15 + 0.1 * calm, b * 0.15 + 0.1 * calm, 1.0],
            kind: PKind::Glow,
        });
        for &(life, grow, k) in if busy { &[(0.3, 12.0, 0.15)][..] } else { &[(0.3, 12.0, 0.22)] } {
            self.fx.spawn(Particle {
                pos: tr.to,
                vel: Vec2::ZERO,
                life,
                max_life: life,
                size: 0.3 * big,
                grow: grow * big,
                drag: 0.0,
                color: [r * k, g * k, b * k, 1.0],
                kind: PKind::Ring,
            });
        }
        let side = dir.perp();
        let sparks = if busy { 2.0 } else { 5.0 };
        for _ in 0..(sparks * big * self.grain.max(0.5)) as usize {
            let v = (-dir * rr(&mut self.rng, -0.6, 1.0) + side * rr(&mut self.rng, -1.2, 1.2)).normalize_or_zero() * rr(&mut self.rng, 3.0, 10.0);
            let hot = rr(&mut self.rng, 0.0, 0.4) * calm;
            self.fx.spawn(Particle {
                pos: tr.to,
                vel: v,
                life: rr(&mut self.rng, 0.15, 0.45),
                max_life: 0.45,
                size: rr(&mut self.rng, 0.06, 0.12) * big,
                grow: -0.15,
                drag: 3.5,
                color: [r + hot, g + hot, b + hot, 1.0],
                kind: PKind::Spark,
            });
        }
        self.fx.spawn(Particle {
            pos: tr.to,
            vel: -dir * 1.0,
            life: 1.0,
            max_life: 1.0,
            size: 0.5 * big,
            grow: 1.0,
            drag: 1.5,
            color: [0.55, 0.56, 0.6, 0.22],
            kind: PKind::Smoke,
        });
        self.fx.decal(Decal {
            pos: tr.to,
            size: rr(&mut self.rng, 0.9, 1.3) * big,
            rot: self.rng.f32() * 6.28,
            color: [0.10, 0.09, 0.09, 0.55],
            kind: 2,
            seed: self.rng.f32(),
        });
        if busy {
            return;
        }
        let len = tr.from.distance(tr.to);
        for _ in 0..((len / 6.0) * self.grain.max(0.5)) as usize {
            let at = tr.from.lerp(tr.to, self.rng.f32());
            let out = side * rr(&mut self.rng, -1.0, 1.0);
            self.fx.spawn(Particle {
                pos: at + out * 0.3 * big,
                vel: out * rr(&mut self.rng, 1.0, 3.5) + dir * rr(&mut self.rng, 0.0, 1.5),
                life: rr(&mut self.rng, 0.4, 1.1),
                max_life: 1.1,
                size: rr(&mut self.rng, 0.06, 0.14) * big,
                grow: -0.05,
                drag: 1.2,
                color: [r * 0.6 + 0.2, g * 0.6 + 0.2, b * 0.6 + 0.2, 1.0],
                kind: PKind::Spark,
            });
        }
    }

    /// Send a shot on its way, with everything there is to see of it.
    fn launch(&mut self, su: &Unit, from: Vec2, shot: Shot) {
        let st = su.kind.stats();
        let muzzle = muzzle_of(su);
        let Shot { to, target, dmg, wall, live } = shot;
        let style = match su.kind {
            Kind::Rocket => 1,
            Kind::MortarNest | Kind::MortarTruck => 2,
            _ => 0,
        };
        let (width, color, len) = match su.kind {
            Kind::Tank => (0.22, [5.0, 3.4, 1.6], 2.2),
            Kind::Rocket => (0.16, [6.0, 3.0, 1.0], 1.2),
            Kind::MortarNest | Kind::MortarTruck => (0.24, [3.0, 2.2, 1.3], 0.5),
            Kind::MgNest | Kind::MgTruck => (0.075, [2.8, 1.45, 0.5], 6.0),
            Kind::Sniper => (0.10, [4.2, 3.2, 1.9], 16.0),
            Kind::Railgunner => (0.13, rail_color(su.team), 0.0),
            // The Super Railgunner's gun is the same gun.
            Kind::SuperRailgunner => (0.13, rail_color(su.team), 0.0),
            Kind::Heavy => (0.075, [2.8, 1.45, 0.5], 6.0),
            Kind::Medic | Kind::Scout => (0.05, [1.8, 1.5, 0.9], 4.0),
            _ => (0.06, [2.3, 1.7, 0.85], 5.0),
        };
        if self.tracers.len() < MAX_TRACERS {
            let dist = from.distance(to);
            self.tracers.push(Tracer {
                from,
                to,
                t: 0.0,
                dur: (dist / st.bullet_speed).max(0.016),
                target,
                dmg,
                team: su.team,
                wall,
                width,
                color,
                len,
                splash: st.splash,
                pierce: st.pierce,
                scout: su.kind == Kind::Scout,
                style,
                live,
                own: self.by_player,
                lethal: su.kind.kills_outright(),
            });
        }
        if matches!(su.kind, Kind::Rocket | Kind::MortarNest | Kind::MortarTruck) {
            // Launch flash + smoke (rockets also blast smoke out the back).
            let back = if su.kind == Kind::Rocket { su.pos - su.dir * 0.9 + su.right() * 0.2 } else { muzzle };
            for _ in 0..5 {
                let v = (back - su.pos).normalize_or_zero() * rr(&mut self.rng, 0.5, 3.0)
                    + Vec2::new(rr(&mut self.rng, -0.8, 0.8), rr(&mut self.rng, -0.8, 0.8));
                self.fx.spawn(Particle {
                    pos: back,
                    vel: v,
                    life: 1.2,
                    max_life: 1.2,
                    size: 0.45,
                    grow: 1.2,
                    drag: 1.5,
                    color: [0.70, 0.68, 0.64, 0.4],
                    kind: PKind::Smoke,
                });
            }
            self.fx.spawn(Particle {
                pos: muzzle,
                vel: Vec2::ZERO,
                life: 0.1,
                max_life: 0.1,
                size: 1.2,
                grow: 2.0,
                drag: 0.0,
                color: [6.0, 3.6, 1.6, 1.0],
                kind: PKind::Glow,
            });
        }
        if su.kind == Kind::Tank {
            self.fx.spawn(Particle {
                pos: muzzle,
                vel: Vec2::ZERO,
                life: 0.12,
                max_life: 0.12,
                size: 2.6,
                grow: 4.0,
                drag: 0.0,
                color: [7.0, 4.5, 2.0, 1.0],
                kind: PKind::Glow,
            });
            for _ in 0..6 {
                let v = su.dir * rr(&mut self.rng, 1.0, 4.0) + Vec2::new(rr(&mut self.rng, -1.2, 1.2), rr(&mut self.rng, -1.2, 1.2));
                self.fx.spawn(Particle {
                    pos: muzzle,
                    vel: v,
                    life: 1.6,
                    max_life: 1.6,
                    size: 0.8,
                    grow: 1.6,
                    drag: 1.4,
                    color: [0.72, 0.70, 0.66, 0.4],
                    kind: PKind::Smoke,
                });
            }
        }
        if su.kind == Kind::Sniper {
            self.fx.spawn(Particle {
                pos: muzzle,
                vel: Vec2::ZERO,
                life: 0.09,
                max_life: 0.09,
                size: 1.3,
                grow: 2.0,
                drag: 0.0,
                color: [6.0, 4.0, 2.0, 1.0],
                kind: PKind::Glow,
            });
        }
        let smoke_chance = if su.kind == Kind::Heavy { 0.12 } else { 0.25 };
        if self.rng.f32() < smoke_chance {
            let v = su.dir * rr(&mut self.rng, 0.8, 2.0) + Vec2::new(rr(&mut self.rng, -0.3, 0.3), rr(&mut self.rng, -0.3, 0.3));
            self.fx.spawn(Particle {
                pos: muzzle,
                vel: v,
                life: 0.7,
                max_life: 0.7,
                size: 0.25,
                grow: 1.1,
                drag: 1.5,
                color: [0.75, 0.74, 0.72, 0.32],
                kind: PKind::Smoke,
            });
        }
    }

    /// A shotgun blast: every pellet flies its own way and hits the first enemy
    /// (or wall) on it. All of them find a target up close; further out they
    /// spread over whoever stands around it.
    fn buckshot(&mut self, s: usize, t: u32, aim: Vec2) {
        let su = self.units[s];
        let st = su.kind.stats();
        let far = st.range + st.radius + 2.0;
        // Who could be in the way.
        let mut near: Vec<(u32, Vec2, f32)> = Vec::new();
        let end = su.pos + aim * far;
        let wide = Vec2::splat(far * PELLET_SPREAD + CELL);
        let ((x0, y0), (x1, y1)) = (Walls::cell_of(su.pos.min(end) - wide), Walls::cell_of(su.pos.max(end) + wide));
        let mut consider = |j: u32, u: &Unit| {
            if u.team != su.team && u.hp > 0.0 {
                near.push((j, u.pos - su.pos, u.kind.stats().radius));
            }
        };
        if let Some(u) = self.units.get(t as usize) {
            consider(t, u);
        }
        for y in y0.max(0)..=y1.min(self.walls.w as i32 - 1) {
            for x in x0.max(0)..=x1.min(self.walls.w as i32 - 1) {
                for &j in self.cgrid.cell(y as usize * self.walls.w + x as usize) {
                    if let Some(u) = self.units.get(j as usize).filter(|_| j != t) {
                        consider(j, u);
                    }
                }
            }
        }
        let muzzle = muzzle_of(&su);
        for _ in 0..PELLETS {
            // Denser in the middle.
            let off = (rr(&mut self.rng, -0.5, 0.5) + rr(&mut self.rng, -0.5, 0.5)) * PELLET_SPREAD;
            let dir = Vec2::from_angle(off).rotate(aim);
            let mut dist = far * rr(&mut self.rng, 0.85, 1.1);
            let mut target = NONE;
            for &(j, at, r) in &near {
                let along = at.dot(dir);
                if along > 0.0 && along < dist && at.perp_dot(dir).abs() < r {
                    (dist, target) = (along, j);
                }
            }
            // Walls stop pellets on the way; low ones do so by chance, for
            // those who stand behind them.
            let mut wall = NONE;
            let mut d = 0.0;
            while d < dist {
                let (cx, cy) = Walls::cell_of(su.pos + dir * d);
                if blocks_los(self.walls.get(cx, cy)) && self.walls.in_bounds(cx, cy) {
                    (dist, target, wall) = (d, NONE, (cy as usize * self.walls.w + cx as usize) as u32);
                    break;
                }
                d += CELL * 0.25;
            }
            if target != NONE {
                if let Some(c) = self.walls.cover(self.units[target as usize].pos, dir).filter(|_| self.rng.f32() > 0.45) {
                    (dist, target, wall) = ((dist - 1.5).max(0.5), NONE, c as u32);
                }
            }
            let dmg = if target != NONE {
                let armor = self.units[target as usize].kind.stats().armor * (1.0 - st.pierce);
                st.damage * (1.0 - armor) * rr(&mut self.rng, 0.85, 1.15)
            } else {
                st.damage * 0.5
            };
            let to = su.pos + dir * dist;
            if self.tracers.len() < MAX_TRACERS {
                self.tracers.push(Tracer {
                    from: muzzle,
                    to,
                    t: 0.0,
                    dur: (muzzle.distance(to) / st.bullet_speed).max(0.016),
                    target,
                    dmg,
                    team: su.team,
                    wall,
                    width: 0.045,
                    color: [2.8, 1.8, 0.8],
                    len: 2.2,
                    splash: 0.0,
                    pierce: st.pierce,
                    scout: false,
                    style: 0,
                    live: false,
                    own: self.by_player,
                    lethal: false,
                });
            }
        }
        self.fx.spawn(Particle {
            pos: muzzle,
            vel: Vec2::ZERO,
            life: 0.08,
            max_life: 0.08,
            size: 0.65,
            grow: 1.5,
            drag: 0.0,
            color: [3.2, 1.9, 0.8, 1.0],
            kind: PKind::Glow,
        });
        for _ in 0..2 {
            let vel = aim * rr(&mut self.rng, 1.5, 4.0) + Vec2::new(rr(&mut self.rng, -0.5, 0.5), rr(&mut self.rng, -0.5, 0.5));
            self.fx.spawn(Particle {
                pos: muzzle,
                vel,
                life: 0.8,
                max_life: 0.8,
                size: 0.3,
                grow: 1.3,
                drag: 2.2,
                color: [0.75, 0.74, 0.72, 0.3],
                kind: PKind::Smoke,
            });
        }
    }

    /// A wide melee swing: the target plus the nearest other enemies in a
    /// frontal arc within reach, up to the weapon's cleave count.
    fn cleave(&mut self, s: usize, t: usize, fwd: Vec2) {
        let su = self.units[s];
        let st = su.kind.stats();
        let reach = st.range + st.radius;
        let mut hits: Vec<(usize, f32)> = vec![(t, 0.0)];
        let (cx, cy) = Walls::cell_of(su.pos);
        let r = (reach / CELL).ceil() as i32 + 1;
        for yy in (cy - r)..=(cy + r) {
            for xx in (cx - r)..=(cx + r) {
                if !self.walls.in_bounds(xx, yy) {
                    continue;
                }
                for &j in self.cgrid.cell(yy as usize * self.walls.w + xx as usize) {
                    let j = j as usize;
                    if j == t || j >= self.units.len() {
                        continue;
                    }
                    let o = &self.units[j];
                    if o.team == su.team || o.hp <= 0.0 {
                        continue;
                    }
                    let dv = o.pos - su.pos;
                    let d = dv.length();
                    if d <= reach + o.kind.stats().radius && dv.dot(fwd) > d * 0.2 {
                        hits.push((j, d));
                    }
                }
            }
        }
        hits[1..].sort_by(|a, b| a.1.total_cmp(&b.1));
        hits.truncate(su.kind.cleave());
        let side = Vec2::new(-fwd.y, fwd.x);
        for (j, _) in hits {
            if self.rng.f32() >= st.accuracy {
                continue;
            }
            let o = self.units[j];
            let dir = (o.pos - su.pos).normalize_or_zero();
            if su.kind == Kind::Shardbearer && !o.kind.is_machine() && o.kind != Kind::Zeus {
                // The blade passes through the body and severs the soul.
                self.damage_unit(j, o.hp + 1.0, su.team, dir, Hit::Soul);
            } else {
                // Steel and stone just part (pierce 1 for the Shardbearer).
                let armor = o.kind.melee_armor() * (1.0 - st.pierce);
                let dmg = st.damage * (1.0 - armor) * rr(&mut self.rng, 0.85, 1.15);
                self.damage_unit(j, dmg, su.team, dir, Hit::Melee);
            }
            for _ in 0..2 {
                self.fx.spawn(Particle {
                    pos: o.pos - dir * o.kind.stats().radius,
                    vel: side * rr(&mut self.rng, -3.0, 3.0) + dir * rr(&mut self.rng, 0.5, 2.0),
                    life: 0.14,
                    max_life: 0.14,
                    size: 0.12,
                    grow: 0.0,
                    drag: 6.0,
                    color: if su.kind == Kind::Shardbearer { [2.2, 2.8, 3.6, 1.0] } else { [2.6, 2.4, 2.2, 1.0] },
                    kind: PKind::Spark,
                });
            }
        }
    }

    /// A speedster's strike (applied after think so damage stays serial).
    fn punch(&mut self, s: usize, t: usize, mass: bool) {
        let su = self.units[s];
        let tu = self.units[t];
        if tu.hp <= 0.0 || su.hp <= 0.0 {
            return;
        }
        let dir = (tu.pos - su.pos).normalize_or_zero();
        if mass {
            // Infinite mass punch: struck at near light speed, armor is irrelevant.
            self.damage_unit(t, IMP_DMG, su.team, dir, Hit::Speedster);
            self.blast_fx(tu.pos, 2.5, false);
            self.sound(tu.pos, SoundKind::Explosion);
        } else {
            // A super-speed flurry: the target, plus whoever else is within
            // arm's reach gets hit in the same instant.
            let st = su.kind.stats();
            let mut victims = vec![t];
            let (cx, cy) = Walls::cell_of(su.pos);
            'search: for yy in (cy - 1)..=(cy + 1) {
                for xx in (cx - 1)..=(cx + 1) {
                    if !self.walls.in_bounds(xx, yy) {
                        continue;
                    }
                    for &j in self.cgrid.cell(yy as usize * self.walls.w + xx as usize) {
                        let j = j as usize;
                        let ok = j != t
                            && j < self.units.len()
                            && self.units[j].team != su.team
                            && self.units[j].hp > 0.0
                            && self.units[j].pos.distance_squared(su.pos) < FLURRY_REACH * FLURRY_REACH;
                        if ok {
                            victims.push(j);
                            if victims.len() > FLURRY_EXTRA {
                                break 'search;
                            }
                        }
                    }
                }
            }
            for j in victims {
                let o = self.units[j];
                let dmg = st.damage * (1.0 - o.kind.stats().armor) * rr(&mut self.rng, 0.85, 1.15);
                self.damage_unit(j, dmg, su.team, (o.pos - su.pos).normalize_or_zero(), Hit::Speedster);
            }
        }
        self.sound(su.pos, SoundKind::Punch);
        let c = team_lightning(su.team);
        let contact = su.pos + dir * (su.kind.stats().radius + 0.3);
        let life = 0.12 * self.lasting();
        for _ in 0..3 {
            let side = Vec2::new(-dir.y, dir.x) * rr(&mut self.rng, -4.0, 4.0);
            self.fx.spawn(Particle {
                pos: contact,
                vel: side + dir * rr(&mut self.rng, 1.0, 4.0),
                life,
                max_life: life,
                size: 0.1,
                grow: 0.0,
                drag: 6.0,
                color: [c[0], c[1], c[2], 1.0],
                kind: PKind::Spark,
            });
        }
    }

    /// Speedster throws lightning: an instant bolt that blasts a small area.
    fn lightning(&mut self, s: usize, t: u32, at: Vec2) {
        let su = self.units[s];
        let tu = self.units.get(t as usize);
        if tu.is_some_and(|tu| tu.hp <= 0.0) || su.hp <= 0.0 {
            return;
        }
        let at = tu.map_or(at, |tu| tu.pos);
        let hit = if tu.is_some_and(|tu| tu.kind == Kind::Zeus) { Hit::Bolt } else { Hit::Speedster };
        let c = team_lightning(su.team);
        if self.tracers.len() < MAX_TRACERS {
            self.tracers.push(Tracer {
                from: su.pos,
                to: at,
                t: 0.0,
                dur: 0.25,
                target: NONE,
                dmg: 0.0,
                team: su.team,
                wall: NONE,
                width: 0.32,
                color: [c[0] * 1.3, c[1] * 1.3, c[2] * 1.3],
                len: 0.0,
                splash: 0.0,
                pierce: 0.0,
                scout: false,
                style: 3,
                live: false,
                own: false,
                lethal: false,
            });
        }
        self.sound(at, SoundKind::Zap);
        self.fx.spawn(Particle {
            pos: at,
            vel: Vec2::ZERO,
            life: 0.16,
            max_life: 0.16,
            size: 1.8,
            grow: 1.5,
            drag: 0.0,
            color: [c[0], c[1], c[2], 1.0],
            kind: PKind::Glow,
        });
        self.blast(at, LIGHTNING_SPLASH, LIGHTNING_DMG, su.team, 0.5, t, hit);
    }

    fn damage_unit(&mut self, t: usize, dmg: f32, from_team: u8, dir: Vec2, hit: Hit) {
        let pos;
        let killed;
        let team;
        let victim = self.units[t].kind;
        if self.immortal && t as u32 == self.driven() {
            return;
        }
        if victim == Kind::Flag {
            self.damage_flag(t, dmg, from_team);
            return;
        }
        if victim == Kind::Zeus && hit == Hit::Bolt {
            let u = &mut self.units[t];
            if u.hp > 0.0 {
                u.hp = (u.hp + dmg).min(victim.stats().hp);
            }
            return;
        }
        let evade = match (victim, hit) {
            (Kind::Flash, Hit::Ranged | Hit::Vest | Hit::Melee | Hit::Soul) => FLASH_DODGE,
            _ => 0.0,
        };
        if evade > 0.0 && self.rng.f32() < evade {
            // Avoided. Now and then show it (every time would bury the unit in
            // glow under heavy fire): a flicker where the speedster was.
            if self.rng.f32() > 0.04 {
                return;
            }
            let u = &self.units[t];
            let c = team_lightning(u.team);
            self.fx.spawn(Particle {
                pos: u.pos,
                vel: Vec2::ZERO,
                life: 0.06,
                max_life: 0.06,
                size: 0.5,
                grow: 0.5,
                drag: 0.0,
                color: [c[0] * 0.25, c[1] * 0.25, c[2] * 0.25, 1.0],
                kind: PKind::Glow,
            });
            return;
        }
        {
            let u = &mut self.units[t];
            if u.hp <= 0.0 {
                return;
            }
            team = u.team;
            u.hp -= dmg;
            u.hit = 1.0;
            pos = u.pos;
            killed = u.hp <= 0.0;
        }
        if killed {
            self.kills[from_team as usize] += 1;
        }
        if self.by_player {
            self.score.hit(self.clock, killed);
        }
        if hit == Hit::Soul && killed {
            // Eyes burn out: two wisps of dark smoke (blood still shows, so
            // every death marks where the fighting was).
            {
                let face = self.units[t].dir;
                let side = Vec2::new(-face.y, face.x) * 0.15;
                for s in [-1.0f32, 1.0] {
                    self.fx.spawn(Particle {
                        pos: pos + face * 0.25 + side * s,
                        vel: Vec2::new(rr(&mut self.rng, -0.2, 0.2), -0.8),
                        life: 1.3,
                        max_life: 1.3,
                        size: 0.12,
                        grow: 0.35,
                        drag: 0.8,
                        color: [0.05, 0.05, 0.06, 0.75],
                        kind: PKind::Smoke,
                    });
                }
            }
        }
        if hit == Hit::Fire {
            if self.rng.f32() < 0.1 {
                self.fx.spawn(Particle {
                    pos,
                    vel: Vec2::new(rr(&mut self.rng, -0.6, 0.6), rr(&mut self.rng, -1.5, -0.4)),
                    life: 0.5,
                    max_life: 0.5,
                    size: 0.25,
                    grow: 0.6,
                    drag: 1.0,
                    color: [3.0, 1.1, 0.25, 1.0],
                    kind: PKind::Glow,
                });
            }
            return;
        }
        if victim.is_vehicle() {
            // Metal doesn't bleed.
            for _ in 0..2 {
                self.fx.spawn(Particle {
                    pos: pos - dir * victim.stats().radius * 0.6,
                    vel: -dir * rr(&mut self.rng, 1.0, 5.0) + Vec2::new(rr(&mut self.rng, -3.0, 3.0), rr(&mut self.rng, -3.0, 3.0)),
                    life: 0.16,
                    max_life: 0.16,
                    size: 0.09,
                    grow: 0.0,
                    drag: 5.0,
                    color: [3.0, 2.2, 1.0, 1.0],
                    kind: PKind::Spark,
                });
            }
            return;
        }
        let n = if killed { 2 } else { 2 + (self.rng.u8(..) % 2) as usize };
        for _ in 0..n {
            let spread = Vec2::new(rr(&mut self.rng, -1.5, 1.5), rr(&mut self.rng, -1.5, 1.5));
            self.fx.spawn(Particle {
                pos,
                vel: dir * rr(&mut self.rng, 2.0, 6.0) + spread,
                life: 0.35,
                max_life: 0.35,
                size: rr(&mut self.rng, 0.1, 0.2),
                grow: 0.0,
                drag: 5.0,
                color: blood(team, 0.55, 0.9),
                kind: PKind::Blood,
            });
        }
        if self.rng.f32() < 0.28 {
            let off = dir * rr(&mut self.rng, 0.3, 1.3);
            self.fx.decal(Decal {
                pos: pos + off,
                size: rr(&mut self.rng, 0.4, 0.9),
                rot: self.rng.f32() * 6.28,
                color: blood(team, 0.40, 0.75),
                kind: 0,
                seed: self.rng.f32(),
            });
        }
    }

    /// Flags don't die: whoever brings one down raises it in their own color.
    fn damage_flag(&mut self, t: usize, dmg: f32, from_team: u8) {
        let u = &mut self.units[t];
        if u.team == from_team || u.hp <= 0.0 {
            return;
        }
        u.hp -= dmg;
        u.hit = 1.0;
        let standing = u.hp > 0.0;
        if self.by_player {
            self.score.hit(self.clock, false);
        }
        if standing {
            return;
        }
        let u = &mut self.units[t];
        u.hp = u.kind.stats().hp;
        u.team = from_team;
        u.flash = 1.0;
        let pos = u.pos;
        let c = TEAM_COLORS[from_team as usize];
        for size in [2.5, 4.5] {
            self.fx.spawn(Particle {
                pos,
                vel: Vec2::ZERO,
                life: 0.6,
                max_life: 0.6,
                size,
                grow: 9.0,
                drag: 0.0,
                color: [c[0] * 1.6, c[1] * 1.6, c[2] * 1.6, 0.9],
                kind: PKind::Ring,
            });
        }
    }

    fn update_tracers(&mut self, dt: f32) {
        let mut trs = std::mem::take(&mut self.tracers);
        let mut i = 0;
        while i < trs.len() {
            trs[i].t += dt;
            if trs[i].style == 1 && self.rng.f32() < 0.6 * self.grain {
                let tr = trs[i];
                let k = (tr.t / tr.dur).min(1.0);
                self.fx.spawn(Particle {
                    pos: tr.from.lerp(tr.to, k),
                    vel: Vec2::new(rr(&mut self.rng, -0.3, 0.3), rr(&mut self.rng, -0.3, 0.3)),
                    life: 0.9,
                    max_life: 0.9,
                    size: 0.22,
                    grow: 0.8,
                    drag: 1.0,
                    color: [0.75, 0.73, 0.70, 0.35],
                    kind: PKind::Smoke,
                });
            }
            if trs[i].live {
                self.meet(&mut trs[i], dt);
            }
            if trs[i].t >= trs[i].dur {
                let tr = trs.swap_remove(i);
                self.by_player = tr.own;
                let dir = (tr.to - tr.from).normalize_or_zero();
                if tr.lethal {
                    self.rail_impact(&tr, dir);
                }
                if tr.style < 3 && !tr.scout {
                    self.under_fire(tr.to, NEAR_MISS, tr.team);
                    if tr.splash <= 0.0 {
                        self.scare(tr.to, MISS_REACH, !(1u8 << tr.team), MISS_FEAR, MISS_MOST);
                    }
                }
                if tr.style >= 3 {
                    // Lightning (speedster trail / thrown bolt): purely visual.
                } else if tr.splash > 0.0 {
                    self.explode(tr.to, tr.splash, tr.dmg, tr.team, tr.pierce, tr.target);
                } else if tr.target != NONE {
                    let t = tr.target as usize;
                    if t < self.units.len() && self.units[t].hp > 0.0 {
                        let dmg = if tr.lethal { LETHAL } else { tr.dmg };
                        self.damage_unit(t, dmg, tr.team, dir, Hit::Ranged);
                    }
                } else if tr.wall != NONE {
                    let t = super::Tile::from_u8(self.walls.tile[tr.wall as usize]);
                    self.apply(Ev::Wall { cell: tr.wall, dmg: tr.dmg * t.bullet_mult(), pos: tr.to });
                    self.fx.spawn(Particle {
                        pos: tr.to,
                        vel: -dir * 2.0,
                        life: 0.08,
                        max_life: 0.08,
                        size: 0.3,
                        grow: 0.0,
                        drag: 0.0,
                        color: [3.0, 2.0, 1.0, 1.0],
                        kind: PKind::Glow,
                    });
                } else {
                    // Ground impact: a small dust kick.
                    if self.rng.f32() < 0.35 {
                        self.fx.spawn(Particle {
                            pos: tr.to,
                            vel: Vec2::new(rr(&mut self.rng, -0.5, 0.5), rr(&mut self.rng, -0.5, 0.5)),
                            life: 0.45,
                            max_life: 0.45,
                            size: 0.15,
                            grow: 1.0,
                            drag: 2.0,
                            color: [0.55, 0.47, 0.35, 0.45],
                            kind: PKind::Smoke,
                        });
                    }
                    if self.rng.f32() < 0.06 {
                        self.fx.decal(Decal {
                            pos: tr.to,
                            size: rr(&mut self.rng, 0.25, 0.5),
                            rot: self.rng.f32() * 6.28,
                            color: [0.16, 0.13, 0.10, 0.35],
                            kind: 2,
                            seed: self.rng.f32(),
                        });
                    }
                }
                self.by_player = false;
            } else {
                i += 1;
            }
        }
        self.tracers = trs;
    }

    /// A shot or blast from `team` came down at `at`: troops there who didn't
    /// know where that team is do now, and pass it on.
    fn under_fire(&mut self, at: Vec2, radius: f32, team: u8) {
        let unaware = |t: usize| t != team as usize && self.ignorant[t] & (1 << team) != 0;
        if !(0..MAX_TEAMS).any(unaware) {
            return;
        }
        let ((x0, y0), (x1, y1)) = (Walls::cell_of(at - radius), Walls::cell_of(at + radius));
        for y in y0.max(0)..=y1.min(self.walls.w as i32 - 1) {
            for x in x0.max(0)..=x1.min(self.walls.w as i32 - 1) {
                for &j in self.cgrid.cell(y as usize * self.walls.w + x as usize) {
                    let Some(u) = self.units.get_mut(j as usize) else { continue };
                    if u.team != team && u.pos.distance_squared(at) < radius * radius {
                        learn(u, 1 << team);
                    }
                }
            }
        }
    }

    /// Shell impact: damages enemy troops and defenses in a radius.
    /// `direct`: the unit the shot hit squarely (takes full damage), or NONE.
    fn explode(&mut self, at: Vec2, radius: f32, dmg: f32, team: u8, pierce: f32, direct: u32) {
        self.sound(at, SoundKind::Explosion);
        self.blast(at, radius, dmg, team, pierce, direct, Hit::Ranged);
    }

    /// An explosion's damage and visuals without its sound.
    #[allow(clippy::too_many_arguments)]
    fn blast(&mut self, at: Vec2, radius: f32, dmg: f32, team: u8, pierce: f32, direct: u32, hit: Hit) {
        self.under_fire(at, radius + NEAR_MISS, team);
        self.scare(at, radius + NEAR_MISS * 1.5, !(1u8 << team), BLAST_FEAR, MOST);
        // Troops: the collision grid still indexes this tick's units.
        let r2 = radius * radius;
        let (cx, cy) = Walls::cell_of(at);
        let reach = (radius / CELL).ceil() as i32 + 1;
        let mut hits: Vec<(usize, f32, Vec2)> = Vec::new();
        let direct = direct as usize;
        if direct < self.units.len() && self.units[direct].hp > 0.0 && self.units[direct].team != team {
            let u = &self.units[direct];
            let armor = u.kind.stats().armor * (1.0 - pierce);
            hits.push((direct, dmg * (1.0 - armor), (u.pos - at).normalize_or_zero()));
        }
        for yy in (cy - reach)..=(cy + reach) {
            for xx in (cx - reach)..=(cx + reach) {
                if !self.walls.in_bounds(xx, yy) {
                    continue;
                }
                for &j in self.cgrid.cell(yy as usize * self.walls.w + xx as usize) {
                    let j = j as usize;
                    if j >= self.units.len() {
                        continue;
                    }
                    let u = &self.units[j];
                    if u.team == team || u.hp <= 0.0 || j == direct {
                        continue;
                    }
                    let d2 = u.pos.distance_squared(at);
                    if d2 < r2 {
                        let fall = 1.0 - d2 / r2;
                        let armor = u.kind.stats().armor * 0.6 * (1.0 - pierce);
                        hits.push((j, dmg * fall * (1.0 - armor), (u.pos - at).normalize_or_zero()));
                    }
                }
            }
        }
        for (j, d, dir) in hits {
            self.damage_unit(j, d, team, dir, hit);
        }
        // Defenses near the blast.
        let wr = radius * 0.6;
        let wreach = (wr / CELL).ceil() as i32;
        for yy in (cy - wreach)..=(cy + wreach) {
            for xx in (cx - wreach)..=(cx + wreach) {
                if !self.walls.in_bounds(xx, yy) {
                    continue;
                }
                let idx = yy as usize * self.walls.w + xx as usize;
                if self.walls.tile[idx] == 0 {
                    continue;
                }
                let center = Vec2::new((xx as f32 + 0.5) * CELL, (yy as f32 + 0.5) * CELL);
                let d = center.distance(at);
                if d < wr + CELL * 0.5 {
                    let fall = (1.0 - d / (wr + CELL)).max(0.2);
                    let destroyed = self.walls.damage(idx, dmg * 1.6 * fall);
                    if destroyed {
                        self.fx.decal(Decal {
                            pos: center,
                            size: CELL * 1.3,
                            rot: self.rng.f32() * 6.28,
                            color: [0.20, 0.19, 0.17, 0.6],
                            kind: 2,
                            seed: self.rng.f32(),
                        });
                    }
                }
            }
        }
        if hit == Hit::Bolt {
            self.bolt_fx(at, radius, team);
        } else {
            self.blast_fx(at, radius, hit == Hit::Vest);
        }
    }

    /// `clean`: hardly any smoke and no soot, so a wave of bombers leaves its
    /// blood on the ground to see rather than a black field.
    fn blast_fx(&mut self, at: Vec2, radius: f32, clean: bool) {
        self.fx.spawn(Particle {
            pos: at,
            vel: Vec2::ZERO,
            life: 0.22,
            max_life: 0.22,
            size: radius * 1.1,
            grow: radius * 2.5,
            drag: 0.0,
            color: [6.0, 3.2, 1.2, 1.0],
            kind: PKind::Glow,
        });
        self.fx.spawn(Particle {
            pos: at,
            vel: Vec2::ZERO,
            life: 0.35,
            max_life: 0.35,
            size: radius * 0.5,
            grow: radius * 7.0,
            drag: 0.0,
            color: [1.6, 1.2, 0.8, 0.8],
            kind: PKind::Ring,
        });
        for _ in 0..14 {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let sp = rr(&mut self.rng, 6.0, 22.0);
            self.fx.spawn(Particle {
                pos: at,
                vel: Vec2::from_angle(a) * sp,
                life: rr(&mut self.rng, 0.2, 0.45),
                max_life: 0.45,
                size: 0.14,
                grow: 0.0,
                drag: 3.5,
                color: [4.0, 2.4, 0.9, 1.0],
                kind: PKind::Spark,
            });
        }
        for _ in 0..if clean { 2 } else { 10 } {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let sp = rr(&mut self.rng, 0.5, 3.5);
            let life = rr(&mut self.rng, 1.6, 3.0);
            self.fx.spawn(Particle {
                pos: at + Vec2::from_angle(a) * rr(&mut self.rng, 0.0, radius * 0.4),
                vel: Vec2::from_angle(a) * sp,
                life,
                max_life: life,
                size: radius * 0.35,
                grow: radius * 0.45,
                drag: 1.2,
                color: [0.30, 0.28, 0.26, 0.55],
                kind: PKind::Smoke,
            });
        }
        if clean {
            return;
        }
        self.fx.decal(Decal {
            pos: at,
            size: radius * 1.3,
            rot: self.rng.f32() * 6.28,
            color: [0.08, 0.07, 0.06, 0.7],
            kind: 2,
            seed: self.rng.f32(),
        });
    }

    fn process_deaths(&mut self) {
        if !self.units.iter().any(|u| u.hp <= 0.0) {
            return;
        }
        for k in 0..self.units.len() {
            let u = self.units[k];
            if u.hp > 0.0 || u.flags & F_ERASED != 0 {
                continue;
            }
            // A carrier is lost with whoever is in it (below), not as a troop.
            self.losses[u.team as usize] += (u.kind != Kind::Carrier) as u32;
            if u.kind == Kind::Barracks {
                self.blast_fx(u.pos, 5.0, false);
                self.sound(u.pos, SoundKind::Explosion);
                for k in 0..3 {
                    let off = Vec2::from_angle(k as f32 * 2.1 + self.rng.f32()) * 1.6;
                    self.fx.decal(Decal {
                        pos: u.pos + off,
                        size: 5.5,
                        rot: self.rng.f32() * 6.28,
                        color: [0.16, 0.15, 0.13, 0.85],
                        kind: 2,
                        seed: self.rng.f32(),
                    });
                }
                continue;
            }
            if u.kind == Kind::Carrier {
                self.losses[u.team as usize] += u.load();
            }
            if u.kind.is_vehicle() {
                self.blast_fx(u.pos, u.kind.stats().radius * 2.2, false);
                self.sound(u.pos, SoundKind::Explosion);
                self.fx.decal(Decal {
                    pos: u.pos,
                    size: u.kind.stats().radius * 2.1,
                    rot: u.dir.y.atan2(u.dir.x),
                    color: [0.05, 0.05, 0.05, 0.9],
                    kind: 2,
                    seed: self.rng.f32(),
                });
                continue;
            }
            self.sound(u.pos, SoundKind::Splat);
            // Friends around see it, and the place is one to keep away from.
            self.scare(u.pos, DEATH_REACH, 1 << u.team, DEATH_FEAR, MOST);
            self.mark_danger(u.pos, u.team);
            if u.kind == Kind::General {
                self.general_fell(u.pos, u.team);
            }
            let tc = TEAM_COLORS[u.team as usize];
            let s = u.kind.stats();
            self.fx.decal(Decal {
                pos: u.pos,
                size: rr(&mut self.rng, 1.4, 2.4),
                rot: self.rng.f32() * 6.28,
                color: blood(u.team, 0.38, 0.8),
                kind: 0,
                seed: self.rng.f32(),
            });
            self.fx.decal(Decal {
                pos: u.pos,
                size: s.radius * 2.8,
                rot: u.dir.y.atan2(u.dir.x) + rr(&mut self.rng, -0.6, 0.6),
                color: [tc[0] * 0.3 + 0.025, tc[1] * 0.3 + 0.022, tc[2] * 0.3 + 0.02, 1.0],
                kind: 1,
                seed: self.rng.f32(),
            });
        }
        self.compact();
    }

    /// Remove dead units and remap every stored index.
    fn compact(&mut self) {
        let n = self.units.len();
        self.remap.clear();
        self.remap.resize(n, NONE);
        let mut w = 0usize;
        for r in 0..n {
            if self.units[r].hp > 0.0 {
                self.remap[r] = w as u32;
                self.units[w] = self.units[r];
                w += 1;
            }
        }
        self.units.truncate(w);
        let remap = &self.remap;
        self.units.par_iter_mut().for_each(|u| {
            if u.target != NONE {
                u.target = remap.get(u.target as usize).copied().unwrap_or(NONE);
            }
            if u.flag != NONE {
                u.flag = remap.get(u.flag as usize).copied().unwrap_or(NONE);
            }
            if u.home != NONE {
                u.home = remap.get(u.home as usize).copied().unwrap_or(NONE);
            }
            if u.ride != NONE {
                u.ride = remap.get(u.ride as usize).copied().unwrap_or(NONE);
            }
            if u.lead != NONE {
                u.lead = remap.get(u.lead as usize).copied().unwrap_or(NONE);
            }
            // Medics keep the unit they shadow in task_cell (see medic_follow).
            if u.kind == Kind::Medic && u.task_cell != NONE {
                u.task_cell = remap.get(u.task_cell as usize).copied().unwrap_or(NONE);
            }
        });
        for tr in &mut self.tracers {
            if tr.target != NONE {
                tr.target = remap.get(tr.target as usize).copied().unwrap_or(NONE);
            }
        }
        if self.follow != NONE {
            self.follow = remap.get(self.follow as usize).copied().unwrap_or(NONE);
        }
        // Gone with their carrier.
        let units = &self.units;
        self.riders.retain_mut(|r| {
            r.carrier = remap.get(r.carrier as usize).copied().unwrap_or(NONE);
            if r.unit.home != NONE {
                r.unit.home = remap.get(r.unit.home as usize).copied().unwrap_or(NONE);
            }
            units.get(r.carrier as usize).is_some_and(|c| c.kind == Kind::Carrier)
        });
        if !self.selected.is_empty() {
            let picked = std::mem::take(&mut self.selected);
            self.selected = picked.into_iter().filter_map(|i| remap.get(i as usize).copied()).filter(|&i| i != NONE).collect();
        }
        self.recount();
    }
}

/// Engineer brain: score every job it could do right now and pick the best.
/// Returns the unit to target (an enemy to shoot or a machine to repair).
fn engineer_plan(i: usize, c: &Ctx, n: &mut Unit, enemy: u32, known: u8) -> u32 {
    let u = &c.units[i];
    let s = u.kind.stats();
    let team = u.team as usize;
    let enemies = known;
    // Guards keep everything around their post in repair, and put back what
    // was brought down. They leave fights to the others.
    let guard = u.flag != NONE;
    // Somewhere to work on `p` from that it can walk straight to.
    let handy = |p: Vec2, reach: f32| {
        let d = p.distance(u.pos);
        d <= reach || squads::walkable(c.walls, u.pos, p.lerp(u.pos, reach / d))
    };
    let mut best = 0.0f32;
    let mut task = TASK_NONE;
    let mut cell = 0u32;
    let mut target = NONE;

    // Self-defense beats everything when an enemy is close.
    if enemy != NONE && c.units[enemy as usize].team != u.team {
        let d = c.units[enemy as usize].pos.distance(u.pos);
        if d <= s.range + 2.0 {
            best = if d < 12.0 { 4.0 } else if guard { 1.0 } else { 2.2 };
        }
    }

    // A damaged tank or nest: worth more the more it's hurt and if it's fighting.
    let (j, _) = c.tgrid.nearest(c.units, u.pos, 35.0, 1 << team, true, |j, _| {
        let o = &c.units[j as usize];
        o.kind.is_machine() && o.hp < o.kind.stats().hp * 0.95 && handy(o.pos, s.radius + o.kind.stats().radius + 0.9)
    });
    if j != NONE {
        let o = &c.units[j as usize];
        let missing = 1.0 - o.hp / o.kind.stats().hp;
        let d = o.pos.distance(u.pos);
        let mut score = 1.0 + 3.0 * missing - d / 35.0;
        if o.flags & F_ENGAGED != 0 {
            score += 0.5;
        }
        if u.task == TASK_REPAIR_UNIT && u.target == j {
            score += STICK_TO_JOB;
        }
        if score > best {
            best = score;
            task = TASK_REPAIR_UNIT;
            target = j;
        }
    }

    // Damaged walls / sandbags / wire close by.
    let (cx, cy) = Walls::cell_of(u.pos);
    let far = if guard { 36.0 } else { 12.0 };
    let cells = (far / CELL) as i32;
    for yy in (cy - cells)..=(cy + cells) {
        for xx in (cx - cells)..=(cx + cells) {
            if !c.walls.in_bounds(xx, yy) {
                continue;
            }
            let idx = yy as usize * c.walls.w + xx as usize;
            let gone = c.walls.tile[idx] == 0;
            if gone && (!guard || c.walls.fell[idx] == 0) {
                continue;
            }
            let frac = c.walls.hp_frac(idx);
            if frac >= 0.9 {
                continue;
            }
            let p = cell_center(idx, c.walls.w);
            let d = p.distance(u.pos);
            if d > far || (gone && !c.cgrid.cell(idx).is_empty()) {
                continue;
            }
            let mut score = 0.6 + 2.0 * (1.0 - frac) - d / if guard { 24.0 } else { 12.0 };
            // Several of them share out the work.
            score += ((idx as u32).wrapping_mul(0x9E37_79B1) ^ (u.seed as u32).wrapping_mul(0x85EB_CA6B)).wrapping_mul(0xC2B2_AE35) as f32 / u32::MAX as f32 * 0.3;
            // And keep to the one they're on: walking to it, the others came
            // nearer, scored higher, and they turned for those, to and fro.
            if matches!(u.task, TASK_REPAIR_CELL | TASK_REBUILD) && u.task_cell == idx as u32 {
                score += STICK_TO_JOB;
            }
            if score > best && handy(p, if guard { THICK_WALL - 0.1 } else { 2.3 }) {
                best = score;
                task = if gone { TASK_REBUILD } else { TASK_REPAIR_CELL };
                cell = idx as u32;
                target = NONE;
            }
        }
    }

    // Fortify: walls in front of mortar nests (they don't need to see), sandbags
    // in front of MG nests (they shoot over them). Early on, dig in yourself.
    if enemies != 0 {
        if let Some(ep) = nearest_enemy_army(c.centroids, enemies, u.pos) {
            let (jn, _) = c.tgrid.nearest(c.units, u.pos, 25.0, 1 << team, false, |j, _| matches!(c.units[j as usize].kind, Kind::MgNest | Kind::MortarNest));
            if jn != NONE {
                let o = &c.units[jn as usize];
                if let Some(d) = (ep - o.pos).try_normalize() {
                    let (job, score) = if o.kind == Kind::MortarNest { (TASK_BUILD_WALL, 1.8) } else { (TASK_BUILD_SANDBAG, 1.6) };
                    if score > best {
                        if let Some(idx) = free_build_cell(c, o.pos + d * (o.kind.stats().radius + 1.8), d, 2) {
                            best = score;
                            task = job;
                            cell = idx;
                            target = NONE;
                        }
                    }
                }
            }
            // While the army waits for the rest of it. (Not just early on:
            // an army of engineers on the move stopped, built, walked on,
            // and stopped again, all of them, and left the sandbags in its
            // own way.)
            if c.command()[team].gathering() && best < 1.2 {
                if let Some(d) = (ep - u.pos).try_normalize() {
                    if !c.walls.sandbag_cover(u.pos, d) {
                        if let Some(idx) = free_build_cell(c, u.pos + d * 2.2, d, 1) {
                            task = TASK_BUILD_SANDBAG;
                            cell = idx;
                            target = NONE;
                        }
                    }
                }
            }
        }
    }

    n.task = task;
    n.task_cell = cell;
    if task == TASK_NONE {
        enemy
    } else {
        target
    }
}

/// First empty, unoccupied cell along a short line across `dir` at `center`.
fn free_build_cell(c: &Ctx, center: Vec2, dir: Vec2, half: i32) -> Option<u32> {
    let side = Vec2::new(-dir.y, dir.x);
    for k in [0i32, -1, 1, -2, 2] {
        if k.abs() > half {
            continue;
        }
        let (x, y) = Walls::cell_of(center + side * (k as f32 * CELL));
        if !c.walls.in_bounds(x, y) {
            continue;
        }
        let idx = y as usize * c.walls.w + x as usize;
        if c.walls.tile[idx] == 0 && c.cgrid.cell(idx).is_empty() {
            return Some(idx as u32);
        }
    }
    None
}

/// What an engineer's current job counts for over another of the same worth.
const STICK_TO_JOB: f32 = 0.5;

/// Carry out the engineer's current job for this tick.
fn engineer_work(c: &Ctx, u: &Unit, n: &mut Unit, desired: &mut Vec2, face: &mut Option<Vec2>, ev: &mut Vec<Ev>) {
    let s = u.kind.stats();
    let dt = c.dt;
    if n.task == TASK_REPAIR_UNIT {
        if n.target == NONE {
            n.task = TASK_NONE;
            return;
        }
        let o = &c.units[n.target as usize];
        let delta = o.pos - u.pos;
        let d = delta.length().max(1e-4);
        let reach = s.radius + o.kind.stats().radius + 0.9;
        if d > reach {
            *desired = delta / d * s.speed;
        } else {
            *face = Some(delta / d);
            n.flags |= F_HEALING;
            n.flash = 1.0;
            ev.push(Ev::Repair { target: n.target, amount: s.repair * 0.5 * dt });
        }
        return;
    }
    let idx = n.task_cell as usize;
    let t = c.walls.tile[idx];
    let full = t != 0 && c.walls.hp_frac(idx) >= 0.999;
    if full || (n.task == TASK_REPAIR_CELL && t == 0) || (n.task == TASK_REBUILD && t == 0 && c.walls.fell[idx] == 0) {
        n.task = TASK_NONE;
        n.retarget = 0.0;
        return;
    }
    let delta = cell_center(idx, c.walls.w) - u.pos;
    let d = delta.length().max(1e-4);
    if d > if u.flag != NONE { THICK_WALL } else { 2.4 } {
        *desired = delta / d * s.speed;
    } else {
        *face = Some(delta / d);
        n.flags |= F_HEALING;
        n.flash = 1.0;
        if t == 0 {
            let tile = match n.task {
                TASK_REBUILD => c.walls.fell[idx],
                TASK_BUILD_WALL => 1,
                _ => 2,
            };
            ev.push(Ev::Build { cell: n.task_cell, tile });
        } else {
            ev.push(Ev::RepairCell { cell: n.task_cell, amount: s.repair * dt });
        }
    }
}

#[inline]
fn cell_center(c: usize, w: usize) -> Vec2 {
    Vec2::new(((c % w) as f32 + 0.5) * CELL, ((c / w) as f32 + 0.5) * CELL)
}

/// Shardbearer lunge: with a target 4-18 m out, bound at it and arrive
/// swinging. Movement itself happens in think (walls still block, and get cut).
fn shard_lunge(c: &Ctx, u: &Unit, n: &mut Unit) {
    n.special -= c.dt;
    let tgt = n.target;
    let Some(tu) = c.units.get(tgt as usize).filter(|t| tgt != NONE && t.team != u.team && t.hp > 0.0) else {
        n.task = TASK_NONE;
        return;
    };
    let s = u.kind.stats();
    let d = tu.pos.distance(u.pos);
    let reach = s.range + s.radius + tu.kind.stats().radius;
    if n.task == TASK_LUNGE {
        if d <= reach {
            n.task = TASK_NONE;
            n.cooldown = n.cooldown.min(0.0);
        }
    } else if n.special <= 0.0 && (LUNGE_MIN..=LUNGE_MAX).contains(&d) {
        n.task = TASK_LUNGE;
        n.special = LUNGE_COOLDOWN;
    }
}

/// The speedster. Too fast for flow fields, collisions or walls: he runs
/// straight at the nearest enemy (vibrating through walls), punches, and moves
/// on the moment it drops. With a charge ready he throws lightning at targets
/// 25-120 m out, or lands an infinite mass punch on a vehicle / emplacement.
fn think_flash(i: usize, c: &Ctx, ev: &mut Vec<Ev>) -> Unit {
    let u = &c.units[i];
    let mut n = *u;
    let s = u.kind.stats();
    let dt = c.dt;
    let enemies = c.present & !(1u8 << u.team);
    n.cooldown -= dt;
    n.special -= dt;
    n.retarget -= dt;
    n.flash = (n.flash - dt * 7.0).max(0.0);
    n.hit = (n.hit - dt * 5.0).max(0.0);
    n.alert = (n.alert - dt * 1.2).max(0.0);
    n.flags &= !(F_ENGAGED | F_HEALING | F_HOLD);
    n.vel = Vec2::ZERO;
    if n.hp > 0.0 {
        n.hp = (n.hp + s.regen * dt).min(s.hp);
    }

    let mut tgt = n.target;
    if tgt != NONE {
        let ok = c.units.get(tgt as usize).is_some_and(|t| t.hp > 0.0 && t.team != u.team);
        if !ok {
            tgt = NONE;
        }
    }
    let post = guard_post(c, u, &mut n);
    // Next target the instant the last one drops; re-check for a closer one now and then.
    if (tgt == NONE && n.idle == 0.0 || n.retarget <= 0.0) && enemies != 0 {
        n.retarget = 0.15;
        hear(i, c, &mut n);
        lastseen::hear_news(i, c, &mut n);
        let known = n.known();
        let mut checks = 0;
        // On guard there's no point looking past the ground he looks after.
        let sight = post.map_or(s.acquire, |flag| s.acquire.min(watch_reach(c, u, flag)));
        let scout = Some(enemy_scout(i, c)).filter(|j| *j != NONE && may_engage(c, u, post, *j)).unwrap_or(NONE);
        let (j, _) = if scout != NONE { (scout, 0.0) } else { c.tgrid.nearest(c.units, u.pos, sight, enemies, false, |j, _| {
            let o = &c.units[j as usize];
            if !may_engage(c, u, post, j) {
                return false;
            }
            if known & (1 << o.team) != 0 {
                return true;
            }
            checks += 1;
            checks <= 5 && c.walls.los(u.pos, o.pos)
        }) };
        if j != NONE {
            n.retarget = 0.5;
            tgt = j;
            if c.units[j as usize].kind != Kind::Scout {
                learn(&mut n, 1 << c.units[j as usize].team);
            }
        } else if post.is_some() {
            tgt = NONE;
        }
    }
    n.target = tgt;
    n.idle = if tgt == NONE { n.idle + dt } else { 0.0 };

    let lim = s.radius;
    let clamp = |p: Vec2| p.clamp(Vec2::splat(lim), Vec2::splat(c.walls.size() - lim));
    let mut run = |n: &mut Unit, dirv: Vec2, dist: f32| {
        let step = (s.speed * dt).min(dist);
        if step > 0.0 {
            let to = clamp(u.pos + dirv * step);
            n.pos = to;
            n.vel = dirv * (step / dt);
            if step > 0.6 {
                ev.push(Ev::Streak { from: u.pos, to, team: u.team });
            }
        }
        step
    };

    if let (NONE, Some(flag)) = (tgt, post) {
        // Up to the flag first if it has yet to find a spot there.
        let (to, near) = if u.slot == NO_POST { (flag, 10.0) } else { (u.slot, 0.5) };
        let d = to.distance(u.pos);
        if d > near {
            run(&mut n, (to - u.pos) / d, if u.slot == NO_POST { d - 9.0 } else { d });
        }
        return n;
    }
    if tgt == NONE {
        // Nobody within reach: head for the nearest enemy army.
        if let Some(cp) = nearest_enemy_army(c.centroids, n.known() & c.foes[u.team as usize], u.pos) {
            let delta = cp - u.pos;
            let d = delta.length();
            if d > 8.0 {
                n.dir = delta / d;
                run(&mut n, delta / d, d - 8.0);
            }
        }
        return n;
    }

    let tu = &c.units[tgt as usize];
    let delta = tu.pos - u.pos;
    let d = delta.length().max(1e-4);
    let dirv = delta / d;
    n.dir = dirv;
    if !tu.kind.is_machine() && n.special <= 0.0 && (LIGHTNING_MIN..=LIGHTNING_RANGE).contains(&d) {
        ev.push(Ev::Lightning { shooter: i as u32, target: tgt, at: tu.pos });
        n.special = LIGHTNING_COOLDOWN;
        n.flash = 1.0;
        return n;
    }
    let reach = s.range + s.radius + tu.kind.stats().radius;
    let step = run(&mut n, dirv, (d - reach * 0.7).max(0.0));
    if d - step <= reach && n.cooldown <= 0.0 {
        let mass = tu.kind.is_machine() && n.special <= 0.0;
        ev.push(Ev::Punch { shooter: i as u32, target: tgt, mass });
        n.cooldown = s.cooldown;
        if mass {
            n.special = IMP_COOLDOWN;
        }
        n.flash = 1.0;
        n.flags |= F_ENGAGED;
    }
    n
}

/// A medic with nobody to heal shadows a friendly fighter (`n.task_cell`) from
/// a few metres behind it, instead of walking into the fight on its own and
/// dying before anyone needs it. None if it has nobody to follow.
fn medic_follow(c: &Ctx, u: &Unit, n: &Unit, way: Option<usize>, enemies: u8) -> Option<Vec2> {
    let a = n.task_cell;
    let au = c.units.get(a as usize)?;
    if a == NONE || au.team != u.team || au.hp <= 0.0 {
        return None;
    }
    let way = way?;
    let fwd = c
        .flow
        .dir_on(way, au.pos, c.walls, au.vel)
        .or_else(|| nearest_enemy_army(c.centroids, enemies, au.pos).and_then(|p| (p - au.pos).try_normalize()))
        .unwrap_or(Vec2::ZERO);
    // Behind the block its man is in, level with him, rather than in
    // among the ranks shoving everyone from their places.
    let spot = match c.squads.get(au.squad as usize).filter(|q| au.squad != NONE && !q.broken && q.facing != Vec2::ZERO) {
        Some(q) => {
            let across = q.facing.perp();
            let depth = q.half.x * q.facing.x.abs() + q.half.y * q.facing.y.abs();
            q.pos + across * (au.pos - q.pos).dot(across) - q.facing * (depth + MEDIC_TRAIL)
        }
        None => au.pos - fwd * MEDIC_TRAIL,
    };
    let to = spot - u.pos;
    let d = to.length();
    if d < 1.0 {
        return Some(Vec2::ZERO);
    }
    if !squads::walkable(c.walls, u.pos, spot) {
        // A wall in between: take the route the fighter took, or wait for it
        // if it's the one still coming.
        let behind = c.flow.dist_at(way, u.pos) > c.flow.dist_at(way, au.pos);
        let dir = c.flow.dir(way, u.pos, c.walls).filter(|_| behind);
        return Some(dir.unwrap_or(Vec2::ZERO) * u.kind.stats().speed);
    }
    // Ease in near the spot so medics don't jitter around it.
    let speed = u.kind.stats().speed * (d / 4.0).min(1.0);
    Some(to / d * speed)
}

pub fn nearest_enemy_army(centroids: &[Option<Vec2>; MAX_TEAMS], enemies: u8, p: Vec2) -> Option<Vec2> {
    let mut best = None;
    let mut bd = f32::MAX;
    for t in 0..MAX_TEAMS {
        if enemies & (1 << t) != 0 {
            if let Some(cp) = centroids[t] {
                let d = cp.distance_squared(p);
                if d < bd {
                    bd = d;
                    best = Some(cp);
                }
            }
        }
    }
    best
}

#[inline]
fn rr(rng: &mut fastrand::Rng, a: f32, b: f32) -> f32 {
    a + (b - a) * rng.f32()
}

/// `p`, or the nearest spot to it that's not in a barracks.
fn outside_buildings(i: usize, c: &Ctx, p: Vec2, radius: f32) -> Vec2 {
    let b = c.bmap[c.cgrid.cell_index(p)];
    if b == NONE || b as usize == i {
        return p;
    }
    let bu = &c.units[b as usize];
    let rr = bu.kind.stats().radius + radius;
    let dv = p - bu.pos;
    if dv.length_squared() < rr * rr { bu.pos + dv.try_normalize().unwrap_or(bu.dir) * rr } else { p }
}

/// The sector a point is in (clamped to the map).
fn sector_of(p: Vec2, sectors: usize) -> usize {
    let x = ((p.x / SECTOR).max(0.0) as usize).min(sectors - 1);
    let y = ((p.y / SECTOR).max(0.0) as usize).min(sectors - 1);
    y * sectors + x
}

fn sector_center(k: usize, sectors: usize) -> Vec2 {
    Vec2::new(((k % sectors) as f32 + 0.5) * SECTOR, ((k / sectors) as f32 + 0.5) * SECTOR)
}

/// Find out where some enemy teams are. Troops that didn't know react to it.
fn learn(n: &mut Unit, teams: u8) {
    let new = teams & !n.known();
    if new != 0 {
        n.alert = 1.0;
        n.alert_team = new.trailing_zeros() as u8;
    }
    n.intel |= teams;
}

/// Pick up news from scouts shouting it and from troops close by who already
/// heard, after they've had a moment to take it in.
fn hear(i: usize, c: &Ctx, n: &mut Unit) {
    let u = &c.units[i];
    let team = u.team as usize;
    let missing = c.learned[team] & !n.intel;
    let earshot = YELL + u.kind.stats().radius;
    if c.ignorant[team] == 0 || missing == 0 || c.tgrid.news_near(u.pos, earshot, team) & missing == 0 {
        return;
    }
    let mut news = 0;
    c.tgrid.nearest(c.units, u.pos, earshot, 1 << team, false, |j, d2| {
        let o = &c.units[j as usize];
        let carries = if o.kind == Kind::Scout { YELL } else { PASS_ON } + u.kind.stats().radius;
        if j as usize != i && d2 < carries * carries && o.speaks() && !o.last_seen {
            news |= o.intel & missing;
        }
        news == missing
    });
    if news != 0 {
        learn(n, news);
    }
}

/// The flag this troop is defending. Once it's taken they get the next nearest
/// one, or fight like anyone else if there's none left.
fn guard_post(c: &Ctx, u: &Unit, n: &mut Unit) -> Option<Vec2> {
    if u.flag == NONE {
        return None;
    }
    let f = c.units.get(u.flag as usize).filter(|f| f.kind == Kind::Flag);
    match f {
        Some(f) if f.team == u.team => Some(f.pos),
        _ => {
            n.flag = NONE;
            None
        }
    }
}

/// Guards (`post`: their flag) leave enemies alone that are neither in range
/// nor a threat to the flag. Anyone else takes on whoever they like.
fn may_engage(c: &Ctx, u: &Unit, post: Option<Vec2>, j: u32) -> bool {
    let Some(flag) = post else { return true };
    let o = &c.units[j as usize];
    let d2 = o.pos.distance_squared(flag);
    let reach = u.kind.stats().range + 1.0;
    on_watch(u, flag, o.pos)
        || (o.target == u.flag && d2 < GUARD_ANSWER * GUARD_ANSWER)
        || o.pos.distance_squared(u.pos) < reach * reach
        || (d2 < GUARD_RADIUS * GUARD_RADIUS && c.units.get(o.target as usize).is_some_and(|f| f.team == u.team && needs_help(u, f.pos)))
}

/// A friend at `p` close enough to this guard, or to where it stands watch,
/// that it goes to the friend's help. (Standing by while friends a stone's
/// throw away were cut down looked like nobody was minding them.)
fn needs_help(u: &Unit, p: Vec2) -> bool {
    p.distance_squared(u.pos) < GUARD_HELP * GUARD_HELP || (u.slot != NO_POST && p.distance_squared(u.slot) < GUARD_HELP * GUARD_HELP)
}

/// Is the place this guard looks after under attack, and is it one to go and
/// do something about that? Not far from it: they don't chase anyone home.
fn answers_alarm(c: &Ctx, u: &Unit) -> bool {
    let Some(f) = c.units.get(u.flag as usize).filter(|f| f.invaders & u.known() != 0) else { return false };
    let near = |p: Vec2, r: f32| p.distance_squared(u.pos) < r * r;
    let stays = u.slot.distance_squared(f.pos) < LAST_GUARD * LAST_GUARD && u.seed % LAST_GUARDS == 0;
    !stays && (near(f.pos, GUARD_RADIUS) || near(u.slot, GUARD_NEAR))
}

/// How far from a guard anyone it `may_engage` can be.
fn watch_reach(c: &Ctx, u: &Unit, flag: Vec2) -> f32 {
    let under_attack = c.attackers.get(u.flag as usize).is_some_and(|n| *n > 0);
    let spot = if u.slot == NO_POST { 0.0 } else { u.slot.distance(u.pos) + GUARD_NEAR };
    // Far enough to see whoever shoots at a friend it would help.
    let help = GUARD_HELP + u.kind.stats().range.max(40.0);
    (flag.distance(u.pos) + if under_attack { GUARD_ANSWER } else { GUARD_ZONE }).max(spot).max(u.kind.stats().range + 1.0).max(help)
}

/// Troops closer than this to a friend in front (meters between them) fall in
/// behind at its pace, though never slower than this share of their own.
const YIELD_GAP: f32 = 0.25;
const EDGE: f32 = 0.75;
/// Room tanks leave each other: they're longer than they are wide.
const TANK_GAP: f32 = 0.5;

/// Standing its ground, as opposed to on its way somewhere.
fn stands(u: &Unit) -> bool {
    u.vel.length_squared() < 0.2
}

const PLACED: f32 = 6.0;
/// How hard it is to push out of the way. Whoever is on the move makes way for
/// whoever isn't, and for formations; nobody shifts a tank.
pub(super) fn firmness(u: &Unit) -> f32 {
    let r = u.kind.stats().radius;
    let footing = if u.kind.is_static() {
        100.0
    } else if stands(u) {
        // Ones with a place to return to let people squeeze by.
        if u.squad != NONE || u.flag != NONE { PLACED } else { 80.0 }
    } else if u.squad != NONE {
        3.0
    } else {
        1.0
    };
    r.powi(4) * footing
}

/// Is `p` somewhere this guard looks after: around the flag or its own spot?
fn on_watch(u: &Unit, flag: Vec2, p: Vec2) -> bool {
    flag.distance_squared(p) < GUARD_ZONE * GUARD_ZONE || u.slot.distance_squared(p) < GUARD_NEAR * GUARD_NEAR
}

/// Velocity that takes a guard back to where it stands watch, or toward its
/// flag if it has yet to find a spot there.
fn to_post(c: &Ctx, u: &Unit) -> Vec2 {
    let speed = u.kind.stats().speed;
    let way = TO_FLAG + u.team as usize;
    if u.slot == NO_POST {
        let flag = c.units.get(u.flag as usize).map_or(u.pos, |f| f.pos);
        if flag.distance_squared(u.pos) < 36.0 || c.flow.ready & (1 << way) == 0 {
            return Vec2::ZERO;
        }
        return c.flow.dir(way, u.pos, c.walls).map_or(Vec2::ZERO, |v| v * speed);
    }
    let to = u.slot - u.pos;
    let d = to.length();
    // Once there, no fussing over a nudge from someone walking by.
    if d < 0.4 || (d < 1.2 && u.vel.length_squared() < 0.1) || (u.kind.is_truck() && trucks::parks(u, d)) {
        return Vec2::ZERO;
    }
    let around = if d < 2.0 || u.flags & F_CLEAR != 0 || c.flow.ready & (1 << way) == 0 { None } else { c.flow.dir(way, u.pos, c.walls) };
    around.map_or(to / d * speed * (d / 2.0).min(1.0), |v| v * speed)
}

/// Scouts are shot when they come within range but not chased, unless there's
/// nobody else left to fight. Flash is quick enough to run them down.
fn worth_it(c: &Ctx, u: &Unit, j: u32, d2: f32) -> bool {
    let kind = c.units[j as usize].kind;
    let reach = u.kind.stats().range + u.kind.stats().radius + kind.stats().radius;
    kind != Kind::Scout || d2 <= reach * reach || c.hunting & (1 << u.team) != 0 || u.kind == Kind::Flash
}

/// The nearest enemy scout in plain sight: everyone's first target.
fn enemy_scout(i: usize, c: &Ctx) -> u32 {
    let u = &c.units[i];
    let s = u.kind.stats();
    let sight = if u.kind.is_static() { s.range } else { s.acquire };
    let (mut best, mut bd) = (NONE, sight * sight);
    for &j in c.scouts {
        let o = &c.units[j as usize];
        let d2 = o.pos.distance_squared(u.pos);
        if o.team != u.team && d2 < bd && d2 >= s.min_range * s.min_range && worth_it(c, u, j, d2) && c.walls.los(u.pos, o.pos) {
            best = j;
            bd = d2;
        }
    }
    best
}

/// A scout's look around through the binoculars. Returns the nearest enemy in
/// sight, and turns back with the news if the army hasn't heard it.
fn scout_look(c: &Ctx, n: &mut Unit, enemies: u8, ev: &mut Vec<Ev>) -> u32 {
    let sight = n.kind.stats().acquire;
    let at = n.pos;
    let spot = |teams: u8, army: bool| {
        let mut checks = 0;
        c.tgrid
            .nearest(c.units, at, sight, teams, false, |j, _| {
                if army && c.units[j as usize].kind == Kind::Scout {
                    return false;
                }
                checks += 1;
                checks <= 12 && c.walls.los(at, c.units[j as usize].pos)
            })
            .0
    };
    let fresh = enemies & !n.intel;
    let new = if fresh != 0 { spot(fresh, true) } else { NONE };
    let near = if enemies != 0 { spot(enemies, false) } else { NONE };
    if new != NONE {
        learn(n, 1 << c.units[new as usize].team);
    }
    if n.last_seen {
        // Takes note of where, and goes back to tell.
        let army = if fresh == 0 { spot(enemies, true) } else { new };
        if let Some(o) = c.units.get(army as usize) {
            ev.push(Ev::Sighted { team: n.team, enemy: o.team, pos: o.pos, by: n.seed });
        }
        // Back with news, and among its own until they've all heard it.
        let spreading = n.heard > 0 && n.heard == c.news[n.team as usize] && c.unheard & (1 << n.team) != 0;
        if lastseen::untold_by(c, n) || spreading {
            n.task = TASK_REPORT;
        } else if n.task == TASK_REPORT {
            n.task = TASK_NONE;
            n.special = 0.0;
        }
        return near;
    }
    if n.intel & c.ignorant[n.team as usize] != 0 {
        n.task = TASK_REPORT;
    } else if n.task == TASK_REPORT {
        n.task = TASK_NONE;
        n.special = 0.0;
    }
    near
}

/// Where a scout runs: to its own troops while there's news to tell, otherwise
/// from one unscouted part of the map to the next, well clear of the enemy.
fn scout_move(i: usize, c: &Ctx, n: &mut Unit) -> Vec2 {
    let u = &c.units[i];
    let team = u.team as usize;
    let speed = u.kind.stats().speed;
    if n.task == TASK_REPORT {
        n.alert = 1.0;
        let way = TO_REPORT + team;
        if c.flow.ready & (1 << way) == 0 {
            return Vec2::ZERO;
        }
        if c.flow.dist_at(way, u.pos) == UNREACHABLE {
            // Walled off from them: get within shouting distance.
            let home = c.centroids[team].unwrap_or(u.pos);
            return (home - u.pos).normalize_or_zero() * speed;
        }
        return c.flow.dir(way, u.pos, c.walls).map_or(Vec2::ZERO, |d| d * speed);
    }

    let roam = speed * 0.85;
    // (Their scouts are no worry: scouts pass each other by, shooting.)
    let threat = c.units.get(n.target as usize).filter(|t| n.target != NONE && t.team != u.team && t.kind != Kind::Scout).map(|t| t.pos - u.pos);
    // Which way the enemy about it mostly is (nothing much when it's on all
    // sides): from the one it has its eye on alone, it would run from one
    // into the next and back.
    let danger = threat.filter(|t| t.length() < SCOUT_KEEP_OFF).map(|t| {
        let enemies = c.present & !(1u8 << team);
        let (mut sum, mut all) = (t.normalize_or_zero(), 1.0);
        for (r, w, turn) in [(30.0, 1.0, 0.0), (55.0, 0.6, 0.5), (80.0, 0.35, 0.0)] {
            for k in 0..12 {
                let d = Vec2::from_angle(std::f32::consts::TAU * (k as f32 + turn) / 12.0);
                if c.tgrid.teams_at(u.pos + d * r) & enemies != 0 {
                    sum += d * w;
                    all += w;
                }
            }
        }
        // As long as 1 when they're all one way, 0 when all round.
        sum / all
    });
    n.special -= c.dt;
    let heading = n.slot - u.pos;
    let into_enemy = danger.is_some_and(|d| d.dot(heading.normalize_or_zero()) > SCOUT_INTO);
    let last_seen = |x: i32, y: i32| c.scouted[team * c.sectors * c.sectors + y as usize * c.sectors + x as usize];
    let seen_already = n.task != TASK_DETOUR && c.time - last_seen((n.slot.x / SECTOR) as i32, (n.slot.y / SECTOR) as i32) < 5.0;
    // More of them than places to split up to: they go about in packs.
    let quota = (c.sectors * c.sectors / 9).max(1) as f32;
    let crowd = (quota / c.scout_count[team].max(1) as f32).min(1.0);
    let claims = &c.scout_claims[team * c.sectors * c.sectors..(team + 1) * c.sectors * c.sectors];
    let (here, going) = (sector_of(u.pos, c.sectors), sector_of(n.slot, c.sectors));
    // Others there or making for it, not counting this one.
    let others = |k: usize| claims[k].saturating_sub((k == here) as u16 + (k == going && going != here) as u16);
    // A fresh pick holds a while, and is given up only for one plainly
    // better: picked again every tick (a pack of them crowding the few good
    // places, or enemies on every side) they'd only spin on the spot.
    let picked_at = |o: &Unit| if o.task_cell == NONE { -1 } else { o.task_cell as i64 };
    let picked = picked_at(&n) as f32 * 0.25;
    let due = n.special <= 0.0 || heading.length() < 8.0;
    // Going the same place as another: the one that picked it later gives
    // way (and that's no new pick, so it can't go on and on).
    let doubled = crowd >= 1.0
        && c.scouts.iter().any(|&j| {
            let o = &c.units[j as usize];
            j as usize != i && o.team == u.team && o.slot.distance(n.slot) < SECTOR * 2.0 && (picked_at(o), j as usize) < (picked_at(&n), i)
        });
    // Seen by another meanwhile: somewhere else (but in a pack the ones in
    // front always see it first).
    let stale = seen_already && crowd >= 1.0 && c.time - picked >= SCOUT_COMMIT;
    let fled = into_enemy && c.time - picked >= SCOUT_COMMIT * 0.5;
    if due || fled || doubled || stale {
        // Where there's most ground not scouted lately, not too far, and away
        // from the enemy.
        let score = |p: Vec2| {
            let to = p - u.pos;
            let (kx, ky) = (((p.x / SECTOR) as i32).clamp(0, c.sectors as i32 - 1), ((p.y / SECTOR) as i32).clamp(0, c.sectors as i32 - 1));
            let mut fresh = 0.0;
            for y in (ky - 2).max(0)..=(ky + 2).min(c.sectors as i32 - 1) {
                for x in (kx - 2).max(0)..=(kx + 2).min(c.sectors as i32 - 1) {
                    fresh += (c.time - last_seen(x, y)).min(120.0);
                }
            }
            // Outward from its own army rather than back through it.
            let out = c.centroids[team].map_or(0.0, |h| h.distance(p).min(500.0)) * 0.2;
            let mut score = fresh / 25.0 + out - to.length() * 0.12;
            if super::terrain::outside(c.arena, p) {
                score -= 1000.0;
            }
            if let Some(d) = danger {
                let toward = d.dot(to.normalize_or_zero());
                score -= toward.max(0.0) * 400.0 + if toward > SCOUT_INTO { 1000.0 } else { 0.0 };
            }
            if c.time - last_seen(kx, ky) < 5.0 {
                score -= 150.0;
            }
            // Split up: never where another of its scouts is or is going.
            let mut busy = 0.0;
            for y in (ky - 2).max(0)..=(ky + 2).min(c.sectors as i32 - 1) {
                for x in (kx - 2).max(0)..=(kx + 2).min(c.sectors as i32 - 1) {
                    let k = y as usize * c.sectors + x as usize;
                    let off = (sector_center(k, c.sectors) - p).length();
                    busy += others(k) as f32 * (1.0 - off / (SECTOR * 3.0)).max(0.0);
                }
            }
            score - busy * crowd * 400.0
        };
        let mut rng = fastrand::Rng::with_seed(((u.seed as u64) << 32) ^ (c.time * 60.0) as u64 ^ ((i as u64) << 48));
        let mut best = if due { f32::MIN } else { score(n.slot) + SCOUT_BETTER };
        let mut to = n.slot;
        for _ in 0..24 {
            let k = rng.usize(..c.sectors * c.sectors);
            let p = sector_center(k, c.sectors) + Vec2::new(rng.f32() - 0.5, rng.f32() - 0.5) * SECTOR * 0.8;
            let mut v = score(p) + rng.f32() * 25.0;
            if p.distance(u.pos) < SECTOR * 0.5 {
                v -= 100.0;
            }
            if v > best {
                best = v;
                to = p;
            }
        }
        if to != n.slot || due {
            n.slot = to;
            n.task = TASK_NONE;
            n.special = n.slot.distance(u.pos) / roam + 3.0;
        }
        if due || fled || stale {
            n.task_cell = (c.time * 4.0) as u32;
        }
    }
    let mut dir = (n.slot - u.pos).normalize_or_zero();
    if n.task != TASK_DETOUR && !squads::walkable(c.walls, u.pos, u.pos + dir * 5.0) {
        // A wall in the way: take a route that leads out to fresh ground.
        n.task = TASK_DETOUR;
        n.special = 10.0;
    }
    if n.task == TASK_DETOUR {
        let way = TO_EXPLORE + team;
        dir = if c.flow.ready & (1 << way) != 0 { c.flow.dir(way, u.pos, c.walls).unwrap_or(dir) } else { Vec2::ZERO };
    }
    if let (Some(t), Some(d)) = (threat, danger) {
        // Shies off the enemy in the way, the more the closer and the more
        // ahead (not at a line it'd keep crossing, nor from one it's leaving
        // behind).
        let ahead = d.length().min(1.0) * (d.normalize_or_zero().dot(dir) + 0.25).clamp(0.0, 1.0);
        let shy = ((SCOUT_KEEP_OFF - t.length()) / (SCOUT_KEEP_OFF * 0.4)).clamp(0.0, 1.0) * 1.5 * ahead;
        if shy > 0.0 {
            dir = (dir - d.normalize_or_zero() * shy).normalize_or_zero();
        }
    }
    dir * roam
}

/// The field to where a scout last saw the enemy, for a troop that knows of
/// no enemy itself.
fn sight_way(c: &Ctx, u: &Unit, known: u8) -> Option<usize> {
    let w = TO_SIGHT + u.team as usize;
    let ok = known == 0 && !u.omni && u.kind != Kind::Scout && u.heard >= c.sight_from[u.team as usize] && c.flow.ready & (1 << w) != 0;
    ok.then_some(w)
}

/// Velocity that keeps a troop in its place in a marching block.
fn keep_slot(c: &Ctx, u: &Unit, q: &Squad) -> Vec2 {
    let speed = u.kind.stats().speed;
    let slot = q.pos + u.slot;
    let to = slot - u.pos;
    if u.kind.is_truck() && q.vel.length_squared() < 0.25 && trucks::parks(u, to.length()) {
        return Vec2::ZERO;
    }
    // The block standing and this one about in its place: no fussing over
    // a nudge from the next man (all pulling at once, a packed block
    // jostled on the spot).
    if q.vel.length_squared() < 0.04 && to.length_squared() < 0.6 * 0.6 && u.vel.length_squared() < 0.25 {
        return Vec2::ZERO;
    }
    let direct = (q.vel + to * 2.5).clamp_length_max(speed);
    if to.length_squared() < 1.0 || squads::walkable(c.walls, u.pos, slot) {
        return direct;
    }
    // Something solid in between: take the same route the block does, waiting
    // on the far side for the rest of it.
    let Some(way) = q.way else { return Vec2::ZERO };
    let fd = c.flow.dist_at(way, u.pos);
    if fd == UNREACHABLE || fd.saturating_add(4) < q.fd {
        return Vec2::ZERO;
    }
    c.flow.dir(way, u.pos, c.walls).map_or(Vec2::ZERO, |d| d * speed)
}

/// Move a step, `desired` being the velocity it wants: around and past everyone
/// else (`marching`: without waiting for whoever is ahead), and never through
/// buildings or walls. Returns the wall cell it ran into, if any.
/// Sidestepping: only troops walking at least this fast, and only this many
/// of the ones coming their way.
const DODGE_PACE: f32 = 1.0;
const DODGE_LOOKS: u32 = 4;

fn travel(i: usize, c: &Ctx, n: &mut Unit, mut desired: Vec2, marching: bool, ev: &mut Vec<Ev>) -> Option<usize> {
    let u = &c.units[i];
    let s = u.kind.stats();
    let dt = c.dt;
    let lunging = n.task == TASK_LUNGE;
    let is_tank = u.kind == Kind::Tank;
    let drives = u.kind.is_vehicle();
    // Tanks and plate-wearers trample wire.
    let tramples = is_tank || matches!(u.kind, Kind::Shardbearer | Kind::Zeus);

    // ---- separation from neighbours (allies and enemies)
    let (cx, cy) = Walls::cell_of(u.pos);
    let mut push = Vec2::ZERO;
    // Something in the way that won't budge (a nest, a flag, a friend standing
    // there, a tank): offset from it.
    let mut post_ahead: Option<Vec2> = None;
    // How fast the friends right in front are getting along.
    let heading = desired.try_normalize();
    let queues = heading.filter(|_| !marching);
    let gap = if queues.is_some() { YIELD_GAP } else { 0.0 };
    let mut pace = f32::MAX;
    let (near, most) = if drives { (2, 400) } else { (1, 100) };
    let footing = firmness(u);
    let mut checked = 0;
    // Shooters in a firefight keep a little room from each other (not in a
    // block: its ranks are as close as they are, and every man pushing the
    // next out of his place had them all shuffling on the spot).
    let pad = if u.flags & (F_ENGAGED | F_HOLD) == F_ENGAGED && u.flag == NONE && u.squad == NONE && !s.melee && !drives { 1.0 } else { 0.0 };
    // Sidestepping troops coming the other way, before bumping into them.
    // Only walkers on their own (blocks steer their members), and only the
    // first few coming nearly head on: a crowd shuffling about has plenty
    // of troops moving every which way, and no need to plan around them.
    let mut dodge = Vec2::ZERO;
    let speed2 = u.vel.length_squared();
    let mut looks = if heading.is_some() && n.squad == NONE && speed2 > DODGE_PACE * DODGE_PACE { DODGE_LOOKS } else { 0 };
    let look2 = (s.radius * 2.0 + 3.5).powi(2);
    // Nobody further than this matters (to the cell, as wide as its widest body).
    let reach = s.radius + gap + pad + if drives { TANK_GAP } else { 0.0 };
    'outer: for yy in (cy - near)..=(cy + near) {
        for xx in (cx - near)..=(cx + near) {
            if !c.walls.in_bounds(xx, yy) {
                continue;
            }
            let cell = yy as usize * c.walls.w + xx as usize;
            if xx != cx || yy != cy {
                let lo = Vec2::new(xx as f32, yy as f32) * CELL;
                let off = (lo - u.pos).max(u.pos - lo - CELL).max(Vec2::ZERO).length_squared();
                let r = reach + c.cgrid.widest[cell] as f32 * 0.1;
                if off >= r * r && (looks == 0 || off >= look2) {
                    continue;
                }
            }
            for o in c.cgrid.bodies(cell) {
                let j = o.index;
                // The player is never pushed back by anyone who can be moved:
                // they're shoved aside instead (pilot::barge).
                if j as usize == i || (i as u32 == c.driven && o.bits & Body::FIXED == 0) {
                    continue;
                }
                checked += 1;
                if checked > most {
                    break 'outer;
                }
                let vehicle = o.bits & Body::VEHICLE != 0;
                let mut min = s.radius + o.radius;
                // (Nobody backs off from the player, who pushes on contact.)
                if drives && vehicle && j != c.driven && i as u32 != c.driven {
                    min += TANK_GAP;
                }
                let dv = u.pos - o.pos;
                let d2 = dv.length_squared();
                if d2 >= (min + gap + pad) * (min + gap + pad) {
                    // Within about 45° of straight at each other.
                    let facing = |f: f32| f < 0.0 && f * f > 0.5 * speed2 * o.vel.length_squared();
                    if looks > 0 && d2 < look2 && facing(o.vel.dot(u.vel)) {
                        looks -= 1;
                        let rel = u.vel - o.vel;
                        let rr = rel.length_squared();
                        let t = if rr > 0.01 { -dv.dot(rel) / rr } else { -1.0 };
                        if t > 0.0 && t < 1.2 {
                            let miss = dv + rel * t;
                            let m = miss.length();
                            if m < min {
                                let away = miss.try_normalize().unwrap_or_else(|| rel.perp().normalize_or_zero());
                                dodge += away * (min - m) / (t + 0.3);
                            }
                        }
                    }
                    continue;
                }
                if pad > 0.0 && o.team == u.team && d2 >= min * min && d2 < (min + pad) * (min + pad) {
                    let l = d2.sqrt();
                    push += dv / l * (min + pad - l) * 0.3;
                }
                if let Some(dir) = queues.filter(|_| o.team == u.team) {
                    let front = -dv.dot(dir);
                    if front > 0.0 && front * front > 0.5 * d2 {
                        if o.stands() {
                            post_ahead = Some(dv);
                        } else {
                            pace = pace.min(o.vel.dot(dir).max(0.0));
                        }
                    }
                }
                if d2 < min * min {
                    if o.bits & Body::FIXED != 0 && dv.dot(desired) < 0.0 {
                        post_ahead = Some(dv);
                    }
                    let other = o.firm;
                    // Tanks do nudge each other along, or the first to stop in
                    // a breach would keep the rest out.
                    let w = if drives && vehicle { 1.0 } else { other / (footing + other) * 2.0 };
                    if d2 > 1e-10 {
                        let l = d2.sqrt();
                        push += dv / l * (min - l) * w;
                    } else {
                        let a = (i as f32) * 2.399;
                        push += Vec2::new(a.cos(), a.sin()) * 0.05;
                    }
                }
            }
        }
    }
    if dodge != Vec2::ZERO && i as u32 != c.driven {
        desired += dodge.clamp_length_max(s.speed * 0.6);
    }
    // Wait behind friends instead of walking into their backs, but keep
    // edging forward: whoever isn't moving at all is there to stay.
    if !lunging {
        desired = desired.clamp_length_max(pace.max(s.speed * EDGE));
    }

    // ---- integrate velocity
    let under = c.walls.at(u.pos);
    let mult = if under == 3 && tramples { 1.0 } else { super::walls::pace(under) };
    if lunging {
        // A plate-powered bound: full speed at once.
        n.vel = desired;
    } else {
        // Trucks take a moment to get going, and brake harder than that.
        let a = match u.kind.is_truck() {
            true if desired.length_squared() < n.vel.length_squared() => c.ease.brake,
            true => c.ease.drive,
            false => c.ease.walk,
        };
        n.vel = n.vel.lerp(desired * mult, a);
    }
    let mut p = u.pos + n.vel * dt;

    // Blocked by the crowd ahead: slide sideways around it instead of shoving
    // straight into the backs in front. Fronts widen into lines rather than
    // the whole army funnelling into one long column. The player picks their
    // own way around.
    if let Some(dd) = heading.filter(|_| i as u32 != c.driven) {
        let back = push.dot(dd);
        if back < 0.0 {
            let perp = Vec2::new(-dd.y, dd.x);
            let lat = push.dot(perp);
            let sign = if lat.abs() > 0.02 { lat.signum() } else if u.seed & 1 == 0 { 1.0 } else { -1.0 };
            push += perp * sign * (-back) * 1.6;
        }
    }
    // Cap the shove per step: a dense crowd summing dozens of overlaps could
    // throw a unit a long way at once (jitter, columns, popping through cover).
    let shove = push * 0.45 * c.grain;
    let max_shove = s.radius * 0.35 * c.grain;
    p += if shove.length_squared() > max_shove * max_shove { shove.normalize() * max_shove } else { shove };
    // Step around it, on whichever side is closer.
    if let (Some(dv), Some(dir)) = (post_ahead, heading) {
        let side = dir.perp_dot(dv);
        let sign = if side.abs() > 1e-3 { side.signum() } else if u.seed & 1 == 0 { 1.0 } else { -1.0 };
        p += dir.perp() * sign * s.speed * 0.8 * dt;
    }

    // ---- buildings: solid, never pushed
    p = outside_buildings(i, c, p, s.radius);

    // ---- walls
    let (p2, hit) = c.walls.collide(u.pos, p, if u.kind.is_truck() { trucks::WIDTH } else { s.radius });
    p = p2;
    // In slow motion not every step, or the dust would pile up.
    let grinds = (c.tick as f32 * c.grain).fract() < c.grain;
    if is_tank && desired != Vec2::ZERO && grinds {
        // Tanks grind through whatever they drive into and flatten wire.
        let ahead = p + trucks::hull_dir(n) * s.radius;
        for (q, mult) in [(p, 3.0), (ahead, 3.0)] {
            let (wx, wy) = Walls::cell_of(q);
            if c.walls.in_bounds(wx, wy) {
                let cell = wy as usize * c.walls.w + wx as usize;
                if c.walls.tile[cell] == 3 {
                    ev.push(Ev::Wall { cell: cell as u32, dmg: s.wall_damage * mult * dt / c.grain, pos: q });
                }
            }
        }
        if let Some(cell) = hit {
            ev.push(Ev::Wall { cell: cell as u32, dmg: s.wall_damage * dt / c.grain, pos: (cell_center(cell, c.walls.w) + p) * 0.5 });
        }
    }
    n.pos = p;
    hit
}

/// One unit's decision + movement for this tick. Pure function of the
/// previous world state.
fn think(i: usize, c: &Ctx, ev: &mut Vec<Ev>) -> Unit {
    if i as u32 == c.driven {
        // Up to the player, see pilot::think.
        return c.units[i];
    }
    match c.units[i].kind {
        Kind::Flash => return think_flash(i, c, ev),
        Kind::Zeus => return zeus::think(i, c, ev),
        Kind::Carrier => return carrier::think(i, c, ev),
        _ => {}
    }
    let u = &c.units[i];
    let mut n = *u;
    let s = u.kind.stats();
    let dt = c.dt;
    let team = u.team as usize;
    let enemies = c.present & !(1u8 << team);
    let foes = c.foes[team];
    let is_medic = u.kind == Kind::Medic;
    let is_engineer = u.kind == Kind::Engineer;
    let is_scout = u.kind == Kind::Scout;
    // Support troops hang back behind the front instead of charging.
    let is_support = is_medic || is_engineer;

    n.cooldown -= dt;
    n.retarget -= dt;
    // A captured flag takes its time going up the pole.
    n.flash = (n.flash - dt * if u.kind == Kind::Flag { 1.2 } else { 7.0 }).max(0.0);
    n.hit = (n.hit - dt * 5.0).max(0.0);
    n.alert = (n.alert - dt * 1.2).max(0.0);
    n.flags &= !(F_ENGAGED | F_HEALING | F_CONTACT);
    // ---- nerve
    settle(c, u, &mut n);

    // ---- place in a marching block
    let mut squad = None;
    if n.squad != NONE {
        let q = &c.squads[n.squad as usize];
        if q.broken || (q.pos + u.slot).distance_squared(u.pos) > squads::STRAGGLE.powi(2) {
            n.squad = NONE;
        } else {
            squad = Some(q);
        }
    }

    // ---- guarding a flag
    let post = guard_post(c, u, &mut n);

    // ---- validate current target
    let mut tgt = n.target;
    if tgt != NONE {
        let ok = (tgt as usize) < c.units.len() && {
            let tu = &c.units[tgt as usize];
            tu.hp > 0.0
                && if tu.team == u.team {
                    (is_medic && tgt as usize != i && tu.hp < tu.kind.stats().hp && !tu.kind.is_machine() && tu.kind != Kind::Flash)
                        || (is_engineer && n.task == TASK_REPAIR_UNIT && tu.kind.is_machine() && tu.hp < tu.kind.stats().hp)
                } else {
                    true
                }
        };
        if !ok {
            tgt = NONE;
            // Look for the next one now: a shooter whose man just fell would
            // otherwise walk on for a moment, then stop again, and again.
            n.retarget = 0.0;
            if n.task == TASK_REPAIR_UNIT {
                n.task = TASK_NONE;
            }
        }
    }

    // ---- periodic target acquisition
    if n.retarget <= 0.0 {
        n.retarget = 0.22 + (u.seed % 64) as f32 * 0.0025;
        hear(i, c, &mut n);
        lastseen::hear_news(i, c, &mut n);
        n.flags &= !F_CLEAR;
        if post.is_some() && u.slot != NO_POST && squads::walkable(c.walls, u.pos, u.slot) {
            n.flags |= F_CLEAR;
        }
        let known = n.known() & foes;
        let way = c.flow.way(team, known, foes, u.pos);
        let mut found = NONE;
        if is_scout {
            found = scout_look(c, &mut n, enemies, ev);
        }
        if is_medic {
            // Near and badly hurt first. Each medic leans toward different
            // patients so they don't all crowd around the same one.
            let cur = n.target;
            let triage = |j: u32, d2: f32| -> f32 {
                let o = &c.units[j as usize];
                let lean = (j.wrapping_mul(0x9E37_79B1) ^ (u.seed as u32).wrapping_mul(0x85EB_CA6B)) >> 24;
                let switch = if j == cur { 0.0 } else { 2.0 };
                (d2.sqrt() + 12.0 * o.hp / o.kind.stats().hp + lean as f32 / 64.0 + switch).powi(2)
            };
            let patient = |j: u32| {
                let o = &c.units[j as usize];
                j as usize != i
                    && o.hp < o.kind.stats().hp * 0.97
                    && !o.kind.is_machine()
                    && o.kind != Kind::Flash
                    && post.is_none_or(|f| on_watch(u, f, o.pos))
                    // Nobody on the far side of a wall, unless within reach.
                    && (o.pos.distance_squared(u.pos) < HEAL_REACH * HEAL_REACH || squads::walkable(c.walls, u.pos, o.pos))
            };
            let (mut j, _) = c.tgrid.best_by(c.units, u.pos, 50.0, 1 << team, true, triage, |j, _| patient(j));
            // The General first: the army can't do without him.
            for &g in &c.brain.generals {
                let o = &c.units[g as usize];
                if o.team == u.team && o.pos.distance_squared(u.pos) < 50.0 * 50.0 && patient(g) {
                    j = g;
                    break;
                }
            }
            found = j;
            // Nobody to patch up: pick a friendly fighter to stay behind, and
            // keep to it while it's alive and near. (Looking again every
            // second, it went from one to the next of a few much the same,
            // to and fro between them.)
            let settled = c.units.get(u.task_cell as usize).is_some_and(|o| {
                o.team == u.team && o.hp > 0.0 && o.kind.is_fighter() && o.pos.distance_squared(u.pos) < 24.0 * 24.0
            });
            if j != NONE {
                n.task_cell = NONE;
            } else if !settled {
                // One on the front line if there is any close by, so the medic
                // is already there when someone gets hit.
                let fighter = |j: u32, _: f32| {
                    let o = &c.units[j as usize];
                    j as usize != i && o.kind.is_fighter()
                };
                let front = |j: u32, d2: f32| (d2.sqrt() + way.map_or(0, |w| c.flow.dist_at(w, c.units[j as usize].pos)) as f32).powi(2);
                let (mut a, _) = c.tgrid.best_by(c.units, u.pos, 24.0, 1 << team, false, front, fighter);
                if a == NONE {
                    a = c.tgrid.nearest(c.units, u.pos, 60.0, 1 << team, false, fighter).0;
                }
                n.task_cell = a;
            }
        }
        if !is_scout && !is_engineer && (!is_medic || found == NONE) {
            // Hunting a scout says nothing about where its army is.
            let j = enemy_scout(i, c);
            if j != NONE && may_engage(c, u, post, j) {
                found = j;
                n.flags |= F_LOS;
            }
        }
        let sight = post.map_or(s.acquire, |flag| s.acquire.max(GUARD_ANSWER).min(watch_reach(c, u, flag)));
        // (Nobody about at all: no need to look.)
        if found == NONE && enemies != 0 && !is_scout && (sight > SURE_SIGHT || c.brain.any_in_sight(u.pos, enemies)) {
            let need_los = !s.melee && !s.indirect;
            let min2 = s.min_range * s.min_range;
            // Rocket soldiers look for armor first, then settle for anything.
            let passes: &[bool] = if u.kind == Kind::Rocket { &[true, false] } else { &[false] };
            // Spread out over the enemy line: prefer enemies straight ahead
            // (toward their army) over ones off to the side, and ones few
            // others are already after. Plain nearest-first sends a whole
            // army's flanks converging on the same few men, a wedge.
            let ahead = nearest_enemy_army(c.centroids, known, u.pos).and_then(|cp| (cp - u.pos).try_normalize());
            // Bombers each pick their own clump of enemies.
            let is_bomber = u.kind == Kind::Bomber;
            let (lat_k, crowd_k, lat_from) = if is_bomber {
                (0.3, 2.5, 0.0)
            } else if s.melee { (0.6, 1.3, 0.0) } else { (0.5, 0.25, s.range) };
            let cur = n.target;
            let cost = |j: u32, d2: f32| -> f32 {
                let o = &c.units[j as usize];
                let d = d2.sqrt();
                let mut eff = d;
                // Everyone goes for a flag, however many are on it already.
                if o.kind == Kind::Flag {
                    return d2;
                }
                if let Some(a) = ahead {
                    // Ranged troops only care once nothing is in range anyway.
                    if d > lat_from {
                        let delta = o.pos - u.pos;
                        eff += lat_k * (a.x * delta.y - a.y * delta.x).abs();
                    }
                }
                let mut others = c.attackers.get(j as usize).copied().unwrap_or(0) as f32;
                if j == cur {
                    others -= 1.0;
                } else if !s.melee {
                    // Another much the same isn't worth turning to (between
                    // two, it turned from one to the other and back). Blades
                    // go for whoever is nearest.
                    eff += SWITCH_TARGET;
                }
                eff += crowd_k * others.clamp(0.0, 8.0);
                if is_bomber {
                    let packed = c.tgrid.crowd(o.pos, o.team as usize) as f32;
                    eff += 1.5 * (8.0 - packed).max(0.0);
                }
                eff *= tactics::dislike(c, u, o);
                eff * eff
            };
            let mut j = NONE;
            let mut jc = f32::INFINITY;
            for &armored_only in passes {
                let mut checks = 0;
                let (jj, cc) = c.tgrid.best_by(c.units, u.pos, sight, enemies, false, cost, |j, d2| {
                    if d2 < min2 || !may_engage(c, u, post, j) || !worth_it(c, u, j, d2) {
                        return Verdict::No;
                    }
                    if armored_only && c.units[j as usize].kind.stats().armor < 0.3 {
                        return Verdict::No;
                    }
                    // Without intel they only go for what they can see.
                    let told = known & (1 << c.units[j as usize].team) != 0;
                    if (!need_los && told) || d2 < 9.0 {
                        return Verdict::Yes;
                    }
                    if checks >= 5 {
                        // Others may be known to a troop that doesn't need to see.
                        return if need_los || known == 0 { Verdict::GiveUp } else { Verdict::No };
                    }
                    checks += 1;
                    c.walls.los(u.pos, c.units[j as usize].pos).into()
                });
                if jj != NONE {
                    (j, jc) = (jj, cc);
                    break;
                }
            }
            // The one it's after, if still the best: the search gives up after
            // a few looks, often before getting to it among many much the
            // same, and it turned from one to another and back.
            if let Some(o) = c.units.get(cur as usize).filter(|o| !s.melee && cur != NONE && j != cur && o.team != u.team && o.hp > 0.0) {
                let d2 = o.pos.distance_squared(u.pos);
                let armor_first = u.kind == Kind::Rocket && o.kind.stats().armor < 0.3 && c.units.get(j as usize).is_some_and(|b| b.kind.stats().armor >= 0.3);
                let told = known & (1 << o.team) != 0;
                if !armor_first
                    && d2 < sight * sight
                    && d2 >= min2
                    && cost(cur, d2) < jc
                    && may_engage(c, u, post, cur)
                    && worth_it(c, u, cur, d2)
                    && ((!need_los && told) || d2 < 9.0 || c.walls.los(u.pos, o.pos))
                {
                    (j, jc) = (cur, cost(cur, d2));
                }
            }
            // Their General above all, and whoever is after ours.
            top_targets(c, u, sight, enemies, |g, d2, gc| {
                let told = known & (1 << c.units[g as usize].team) != 0;
                if gc < jc
                    && d2 >= min2
                    && may_engage(c, u, post, g)
                    && worth_it(c, u, g, d2)
                    && ((!need_los && told) || d2 < 9.0 || c.walls.los(u.pos, c.units[g as usize].pos))
                {
                    (j, jc) = (g, gc);
                }
            });
            found = j;
            if j != NONE {
                let los = !s.melee || c.walls.los(u.pos, c.units[j as usize].pos);
                if los {
                    n.flags |= F_LOS;
                    if c.units[j as usize].kind != Kind::Scout {
                        learn(&mut n, 1 << c.units[j as usize].team);
                        // A flanker in sight of the enemy has found its fight:
                        // going on round, it lost sight of them, turned back
                        // to them, and round again, back and forth.
                        if n.role == ROLE_FLANK {
                            n.role = ROLE_FLANKED;
                        }
                    }
                } else {
                    n.flags &= !F_LOS;
                }
            }
        }
        tgt = found;

        // Ranged troops behind sandbags facing the enemy dig in and hold.
        let holder = !s.melee && !is_support && !u.kind.is_vehicle() && !u.kind.is_static();
        let mut hold = false;
        if holder && known != 0 && n.idle < HOLD_PATIENCE {
            let toward = if tgt != NONE && c.units[tgt as usize].team != u.team {
                Some(c.units[tgt as usize].pos)
            } else {
                nearest_enemy_army(c.centroids, known, u.pos)
            };
            if let Some(tp) = toward {
                if let Some(d) = (tp - u.pos).try_normalize() {
                    hold = c.walls.sandbag_cover(u.pos, d);
                }
            }
        }
        if hold {
            n.flags |= F_HOLD;
        } else {
            n.flags &= !F_HOLD;
        }

        if is_engineer {
            let known = n.known() & foes;
            tgt = engineer_plan(i, c, &mut n, tgt, known);
        }

        // Cover or a medic.
        let foe = c.units.get(tgt as usize).filter(|o| o.team != u.team);
        let toward = foe.map(|o| o.pos).or_else(|| nearest_enemy_army(c.centroids, known, u.pos));
        look_around(i, c, &mut n, toward);
        tactics::find_workshop(c, u, &mut n);
    }
    n.target = tgt;
    // Where a machine gun saw its target last.
    if tactics::suppresses(u.kind) && tgt != NONE && c.units[tgt as usize].team != u.team && n.flags & F_LOS != 0 {
        n.aim = c.units[tgt as usize].pos;
    }
    if u.kind == Kind::Shardbearer && squad.is_none() {
        shard_lunge(c, u, &mut n);
    }
    let lunging = n.task == TASK_LUNGE;
    let has_enemy_target = tgt != NONE && c.units[tgt as usize].team != u.team;
    if has_enemy_target {
        n.idle = 0.0;
        if squad.is_some() {
            let tu = &c.units[tgt as usize];
            let d = tu.pos.distance(u.pos) - tu.kind.stats().radius;
            if d < 3.0 || (d < squads::contact_range(u.kind) && n.flags & F_LOS != 0) {
                n.flags |= F_CONTACT;
            }
        }
    } else {
        n.idle += dt;
    }
    let holding = n.flags & F_HOLD != 0;
    // On the way to get into a carrier.
    let to_ride = if u.ride != NONE { carrier::to_ride(i, c, &mut n, tgt, ev) } else { None };

    // ---- decide desired velocity
    let mut desired = Vec2::ZERO;
    let mut face: Option<Vec2> = None;
    let mut fire_at = NONE;
    // In a siege, bombers blow open the walls that keep them out.
    let sapper = u.kind == Kind::Bomber && c.command()[team].siege;
    let mut sapping = false;
    // Everything from here on goes by what this troop knows.
    let known = n.known() & foes;
    let way = c.flow.way(team, known, foes, u.pos);
    let route = |p: Vec2| way.and_then(|w| c.flow.dir_on(w, p, c.walls, u.vel));
    let fd = way.map_or(UNREACHABLE, |w| c.flow.dist_at(w, u.pos));
    // Knowing nothing better: where a scout last saw the enemy.
    let sight = sight_way(c, u, known);
    // Where a support troop with nothing to do goes: after the fighters, or
    // back to its post.
    let fall_in = |n: &Unit| if post.is_some() { Some(to_post(c, u)) } else if is_medic { medic_follow(c, u, n, way, known) } else { None };

    // A guard with the enemy close by, or at the flag, goes to meet them.
    let to_arms = post.filter(|_| !is_support && !u.kind.is_static() && fd != UNREACHABLE).and_then(|flag| {
        let close = fd <= SALLY && s.range < PRESS_IN && u.slot != NO_POST;
        let rally = fd <= RALLY && way.is_some_and(|w| c.flow.dist_at(w, flag) as f32 <= FLAG_REACH * 1.5);
        let alarm = fd <= ALL_HANDS && answers_alarm(c, u);
        if close || rally || alarm { route(u.pos).map(|v| v * s.speed) } else { None }
    });

    if is_scout {
        if enemies != 0 {
            desired = scout_move(i, c, &mut n);
        }
        if has_enemy_target {
            let delta = c.units[tgt as usize].pos - u.pos;
            if delta.length() <= s.range {
                face = delta.try_normalize();
                n.flags |= F_ENGAGED;
                fire_at = tgt;
            }
        }
    } else if is_engineer && n.task != TASK_NONE {
        engineer_work(c, u, &mut n, &mut desired, &mut face, ev);
    } else if let Some(v) = to_ride {
        desired = v;
    } else if let (Some(q), true) = (squad, tgt == NONE || has_enemy_target) {
        // In formation: keep the slot, shooting at whatever comes in range.
        desired = keep_slot(c, u, q);
        if has_enemy_target {
            let tu = &c.units[tgt as usize];
            let delta = tu.pos - u.pos;
            let d = delta.length().max(1e-4);
            let reach = s.range + s.radius + tu.kind.stats().radius;
            if d <= reach && d >= s.min_range && (s.melee || s.indirect || n.flags & F_LOS != 0) {
                face = Some(delta / d);
                n.flags |= F_ENGAGED;
                fire_at = tgt;
            }
        }
        if face.is_none() && q.vel.length_squared() < 0.25 && desired.length_squared() < 0.25 {
            face = Some(q.facing);
        }
    } else if tgt != NONE {
        let tu = &c.units[tgt as usize];
        let delta = tu.pos - u.pos;
        let d = delta.length().max(1e-4);
        let dirv = delta / d;
        if tu.team == u.team {
            // Medic tending a wounded ally.
            let reach = HEAL_REACH + s.radius + tu.kind.stats().radius;
            if d <= reach {
                face = Some(dirv);
                desired = if fd < 6 && d < reach * 0.8 {
                    // Enemies getting through: give ground, keeping in reach.
                    route(u.pos).map_or(Vec2::ZERO, |f| -f * s.speed * 0.7)
                } else if d > reach * 0.65 {
                    // Close up so a patient on the move doesn't walk off.
                    dirv * s.speed
                } else {
                    tu.vel.clamp_length_max(s.speed)
                };
                n.flags |= F_HEALING;
                n.flash = 1.0;
                ev.push(Ev::Heal { target: tgt, amount: s.heal * dt });
            } else {
                desired = dirv * s.speed;
            }
        } else {
            let reach = s.range + s.radius + tu.kind.stats().radius;
            let can_hit = d <= reach && d >= s.min_range && (s.melee || s.indirect || n.flags & F_LOS != 0);
            if can_hit {
                face = Some(dirv);
                n.flags |= F_ENGAGED;
                if s.melee {
                    // Pressing in, round to its own side of the target.
                    let round = surround(c, u, tu, dirv, d);
                    let ok = round != dirv && squads::walkable(c.walls, u.pos, u.pos + round * 1.5);
                    desired = if ok { round * s.speed * 0.6 } else { dirv * 0.8 };
                } else if is_medic {
                    // Medics stay with their fighters while defending
                    // themselves, and back off from anyone who gets close.
                    desired = if d < 5.0 {
                        -dirv * s.speed * 0.7
                    } else {
                        fall_in(&n).unwrap_or(Vec2::ZERO)
                    };
                } else if post.is_some_and(|f| on_watch(u, f, tu.pos))
                    && !holding
                    && s.range < PRESS_IN
                    && !tu.kind.stats().melee
                    && d > s.range * PRESS_TO
                    && squads::walkable(c.walls, u.pos, tu.pos)
                {
                    desired = dirv * s.speed;
                } else if matches!(u.kind, Kind::Shotgunner | Kind::Flamer)
                    && post.is_none()
                    && !holding
                    && d > s.range * SHOTGUN_TO
                    && squads::walkable(c.walls, u.pos, tu.pos)
                {
                    // The closer, the more pellets find their mark.
                    desired = dirv * s.speed * 0.7;
                } else if u.kind == Kind::Sniper
                    && post.is_none()
                    && !holding
                    && d < s.range * KITE
                    && squads::walkable(c.walls, u.pos, u.pos - dirv * 3.0)
                {
                    // Too close for a long rifle: back off, still firing.
                    desired = -dirv * s.speed * 0.8;
                } else if let Some(v) = if post.is_none() && !holding { tactics::press(c, u, &n, dirv, d) } else { None } {
                    desired = v;
                }
                fire_at = tgt;
            } else if holding {
                // Dug in: let the enemy come into range instead of leaving cover.
                face = Some(dirv);
            } else if let Some(v) = if is_support { fall_in(&n) } else { None } {
                desired = v;
                face = Some(dirv);
            } else if post.is_some() && !squads::walkable(c.walls, u.pos, tu.pos) {
                // Walls in between. Someone in sight but out of range: up to
                // the wall, to shoot over it from cover. Otherwise around it
                // if they're close, or stay behind it.
                let man_wall = !s.melee
                    && n.flags & F_LOS != 0
                    && u.slot.distance_squared(u.pos) < MAN_WALLS * MAN_WALLS;
                desired = if !man_wall {
                    to_arms.unwrap_or_else(|| to_post(c, u))
                } else if squads::walkable(c.walls, u.pos, u.pos + dirv * (s.radius + 1.0)) {
                    dirv * s.speed
                } else {
                    Vec2::ZERO
                };
                face = Some(dirv);
            } else if is_support {
                // Medics and engineers don't chase; hold behind the line.
                if fd != UNREACHABLE && fd > 26 {
                    if let Some(dir) = route(u.pos) {
                        desired = dir * s.speed;
                    }
                }
            } else {
                // Walk straight at a visible target unless a wall or sandbags
                // are right in the way (sandbags don't block sight, so without
                // this whole armies pile into them); then follow the route
                // around. Shardbearers don't path around walls; they cut through.
                let ahead = u.pos + dirv * (s.radius + 1.2);
                let blocked = !u.kind.breaks_walls()
                    && (blocks_move(c.walls.at(ahead))
                        || (u.kind != Kind::Bomber && !squads::walkable(c.walls, u.pos, u.pos + dirv * d.min(BARRED))));
                let dir = if ((n.flags & F_LOS != 0 || d < 4.0) && !blocked) || u.kind == Kind::Shardbearer {
                    // Blades come at it from all around, not in a queue.
                    let round = if s.melee { surround(c, u, tu, dirv, d) } else { dirv };
                    if round != dirv && squads::walkable(c.walls, u.pos, u.pos + round * 3.0) { round } else { dirv }
                } else {
                    route(u.pos).unwrap_or(dirv)
                };
                desired = dir * if lunging { LUNGE_SPEED } else { s.speed };
                if fd == UNREACHABLE && blocked {
                    if sapper {
                        sapping = true;
                    } else {
                        // Sealed in with no route out: wait, facing the enemy
                        // (troops never hack their way out). Those who can't
                        // shoot over the wall don't stand at it to be shot.
                        let shoots = !s.melee && n.flags & F_LOS != 0;
                        desired = if shoots { Vec2::ZERO } else { tactics::stand_off(c, u, dirv) * s.speed };
                        face = Some(dirv);
                    }
                }
            }
        }
    } else if post.is_some() {
        desired = to_arms.unwrap_or_else(|| to_post(c, u));
    } else if let Some(v) = if is_medic && known != 0 { fall_in(&n) } else { None } {
        desired = v;
    } else if known != 0 && holding {
        // Dug in with no target yet: stay put, watch the enemy's direction.
        if let Some(cp) = nearest_enemy_army(c.centroids, known, u.pos) {
            face = (cp - u.pos).try_normalize();
        }
    } else if known != 0 && way.is_some() {
        if fd == UNREACHABLE || breaks_through(c, u, fd, known) {
            // No route at all: close up toward the nearest enemy army and wait
            // for a way in. Tanks and Shardbearers go through the wall in the
            // way, and through any wall it's a long way round; in a siege,
            // bombers blow it open.
            let mut best: Option<Vec2> = None;
            let mut bd = f32::MAX;
            for t in 0..MAX_TEAMS {
                if known & (1 << t) != 0 {
                    if let Some(cp) = c.centroids[t] {
                        let dd = cp.distance_squared(u.pos);
                        if dd < bd {
                            bd = dd;
                            best = Some(cp);
                        }
                    }
                }
            }
            if let Some(cp) = best {
                let dirv = (cp - u.pos).normalize_or_zero();
                if u.kind.breaks_walls() || sapper {
                    desired = dirv * s.speed;
                    sapping = sapper;
                } else {
                    // Back from the wall, and out of the enemy's fire as far
                    // as its side knows where that reaches.
                    face = Some(dirv);
                    desired = tactics::stand_off(c, u, dirv) * s.speed;
                }
            }
        } else if !(is_support && fd <= 26) {
            if waits(c, u, fd) || ahead_of_infantry(c, u, fd) || tactics::in_reserve(c, u, fd) {
                // The rest of the army isn't up yet, or this is the reserve.
                face = route(u.pos);
            } else if let Some(v) = flanking(c, u, &mut n) {
                desired = v * s.speed;
            } else if let Some(dir) = route(u.pos) {
                desired = lane(c, u, dir, fd) * s.speed;
            }
        }
    } else if let Some(dir) = sight.and_then(|w| c.flow.dir(w, u.pos, c.walls)) {
        desired = dir * s.speed;
    }

    // ---- falling back with the army, to an engineer, or keeping up fire
    if squad.is_none() && to_ride.is_none() && post.is_none() {
        if let Some(v) = tactics::falling_back(c, u, fd, || route(u.pos)) {
            desired = v;
        } else if let Some(v) = tactics::to_workshop(c, u, &n, || route(u.pos)) {
            desired = v;
        }
    }
    let mut suppress_at = None;
    if fire_at == NONE && !has_enemy_target {
        suppress_at = tactics::suppress(u, &mut n);
        if let Some(at) = suppress_at {
            face = (at - u.pos).try_normalize();
        }
    }

    // ---- the General, his guards, and troops who've had enough
    if u.kind == Kind::General {
        desired = general_move(c, u, tgt, route(u.pos), fd);
    } else if let Some(v) = guard_move(c, u).filter(|_| squad.is_none() && to_ride.is_none()) {
        desired = v;
    } else if let Some((v, shoots)) = if squad.is_none() && to_ride.is_none() { shaken(c, u, &mut n, way, fd) } else { None } {
        desired = v;
        if !shoots {
            (fire_at, suppress_at, face) = (NONE, None, None);
        }
    }
    desired *= pace(&n);

    if u.kind.is_truck() {
        if squad.is_none() && post.is_none() && has_enemy_target {
            desired = trucks::drive(i, c, &mut n, desired, tgt, &mut fire_at);
        }
        desired = trucks::steer(&mut n, desired, dt);
        face = face.or(Some(trucks::hull_dir(&n)));
    }

    // The wall a tank is up against, if it has nobody to shoot at; and a
    // bomber at the wall it came to blow open.
    let mut breach = None;
    let mut blow = false;
    if u.kind.is_static() {
        n.vel = Vec2::ZERO;
    } else if let Some(cell) = {
        let hit = travel(i, c, &mut n, desired, squad.is_some(), ev);
        running(c, u, &mut n, desired);
        hit
    } {
        let into = (cell_center(cell, c.walls.w) - n.pos).normalize_or_zero();
        if desired == Vec2::ZERO {
            // Just leaning on it.
        } else if u.kind == Kind::Tank {
            if fire_at == NONE && n.dir.dot(into) > 0.6 {
                breach = Some(cell as u32);
            }
        } else if sapping {
            blow = true;
        } else if u.kind == Kind::Shardbearer && n.cooldown <= 0.0 {
            // Shardbearers just cut through whatever wall is in the way.
            ev.push(Ev::Wall { cell: cell as u32, dmg: s.wall_damage, pos: (cell_center(cell, c.walls.w) + n.pos) * 0.5 });
            n.cooldown = 0.9;
            n.flash = 1.0;
            face = Some(into);
        }
    }

    // ---- facing
    // The enemy it has its eye on, just out of reach (as it comes in and
    // out of reach, it would turn to it and away and back).
    let eye_on = || has_enemy_target.then(|| (c.units[tgt as usize].pos - u.pos).try_normalize()).flatten();
    let want = face.or_else(|| {
        if let Some(q) = squad.filter(|q| q.facing != Vec2::ZERO) {
            // In a block: standing, shuffling into place, still facing its
            // front (or its man), not every way it's nudged; on the march,
            // the way the block goes.
            if q.vel.length_squared() < 0.25 {
                eye_on().or(Some(q.facing))
            } else {
                q.vel.try_normalize()
            }
        } else if n.vel.length_squared() < 1.0 && eye_on().is_some() {
            eye_on()
        } else if let Some(a) = c.units.get(n.task_cell as usize).filter(|a| u.kind == Kind::Medic && n.task_cell != NONE && a.team == u.team && a.pos.distance_squared(u.pos) < 15.0 * 15.0) {
            // A medic keeping behind its man looks the way he does, not
            // every way it steps to keep there.
            a.dir.try_normalize()
        } else if n.vel.length() > (s.speed * 0.4).min(1.5).max(0.5) {
            // (Not every way a slow drift through a crowd takes it.)
            Some(n.vel.normalize())
        } else {
            None
        }
    });
    if let Some(w) = want {
        if w != Vec2::ZERO {
            let turn = c.ease.turn;
            n.dir = n.dir.lerp(w, turn).try_normalize().unwrap_or(w);
        }
    }
    if u.kind == Kind::Tank {
        n.hull = n.dir.to_angle();
    }

    // ---- shoot
    if u.kind == Kind::Bomber {
        // Contact sets off the vest, and so does being stuck within the blast.
        let close = has_enemy_target && c.units[tgt as usize].pos.distance(u.pos) < s.splash * 0.65;
        n.special = if close { n.special + dt } else { 0.0 };
        if fire_at != NONE || n.special >= BOMBER_STALL || blow {
            n.task = TASK_DETONATE;
        }
        return n;
    }
    if let (Some(cell), true) = (breach, n.cooldown <= 0.0) {
        ev.push(Ev::Shell { shooter: i as u32, cell });
        n.flash = 1.0;
        n.cooldown = s.cooldown;
    }
    let aim = if fire_at != NONE { Some(c.units[fire_at as usize].pos) } else { suppress_at };
    if let (Some(at), true) = (aim, n.cooldown <= 0.0) {
        let tdir = (at - u.pos).normalize_or_zero();
        if n.dir.dot(tdir) > 0.75 {
            ev.push(if fire_at != NONE { Ev::Fire { shooter: i as u32, target: fire_at } } else { Ev::Shoot { shooter: i as u32, at } });
            n.flash = 1.0;
            let jitter = 0.85 + (u.seed % 31) as f32 * 0.01;
            if s.burst > 1 {
                if n.burst_left <= 1 {
                    n.burst_left = s.burst;
                    n.cooldown = s.cooldown * jitter;
                } else {
                    n.burst_left -= 1;
                    n.cooldown = s.burst_interval;
                }
            } else {
                n.cooldown = s.cooldown * jitter;
            }
        }
    }

    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Tile;

    fn run(w: &mut World, secs: f32) {
        let dt = 1.0 / 60.0;
        for _ in 0..(secs / dt) as usize {
            w.step(dt);
        }
    }

    /// A walled yard with no way in, some medics inside and `kind` outside.
    fn sealed_fort(kind: Kind, n: usize) -> World {
        let mut w = World::new();
        for (p, q) in [((400.0, 400.0), (480.0, 400.0)), ((480.0, 400.0), (480.0, 480.0)), ((480.0, 480.0), (400.0, 480.0)), ((400.0, 480.0), (400.0, 400.0))] {
            w.walls.paint_line(Vec2::new(p.0, p.1), Vec2::new(q.0, q.1), 1.0, Tile::Wall);
        }
        for k in 0..20 {
            w.spawn(Kind::Medic, 0, Vec2::new(425.0 + k as f32 * 1.5, 440.0), Vec2::X);
        }
        for k in 0..n {
            w.spawn(kind, 2, Vec2::new(420.0 + (k % 6) as f32 * 6.0, 520.0 + (k / 6) as f32 * 3.0), -Vec2::Y);
        }
        w
    }

    #[test]
    fn a_map_bigger_than_the_least_holds_a_battle_and_goes_back_after() {
        let mut w = World::new();
        let s = crate::sim::terrain::Settings { size: 3000.0, trees: 0.0, rivers: 0, lakes: 0, ..Default::default() };
        w.apply_terrain(Some(s));
        assert!(w.size() >= 3000.0 && w.walls.w == crate::sim::map_cells(3000.0));
        let m = w.size() * 0.5;
        for k in 0..60 {
            let y = m - 30.0 + k as f32;
            assert!(w.spawn(Kind::Infantry, 0, Vec2::new(m - 1400.0, y), Vec2::X));
            assert!(w.spawn(Kind::Infantry, 1, Vec2::new(m + 1400.0, y), -Vec2::X));
        }
        let gap = |w: &World| w.centroids[1].unwrap().x - w.centroids[0].unwrap().x;
        w.recount();
        let start = gap(&w);
        for _ in 0..600 {
            w.step(1.0 / 60.0);
        }
        assert!(gap(&w) < start - 30.0, "armies close in from {start} to {}", gap(&w));
        // Undone to a smaller map, and cleared back to the least one.
        let big = w.snapshot();
        w.clear_all();
        assert_eq!((w.size(), w.walls.w), (MAP_SIZE, NAV_W));
        w.restore(&big);
        assert_eq!(w.walls.w, crate::sim::map_cells(3000.0));
        for _ in 0..30 {
            w.step(1.0 / 60.0);
        }
        w.apply_terrain(None);
        assert_eq!(w.size(), MAP_SIZE);
        assert!(w.units.is_empty());
    }

    #[test]
    fn a_troop_keeps_to_one_of_two_enemies_much_the_same_way_off() {
        // Enemies coming on side by side: it turned from one to the other
        // and back as each in turn came a step nearer, spinning on the spot.
        let mut w = World::new();
        for k in 0..6 {
            w.spawn(Kind::Sniper, 0, Vec2::new(470.0 + k as f32 * 12.0, 500.0), -Vec2::Y);
        }
        for k in 0..30 {
            w.spawn(Kind::Heavy, 1, Vec2::new(430.0 + (k % 15) as f32 * 10.0, 370.0 + (k / 15) as f32 * 3.0), Vec2::Y);
        }
        // (Told apart by seed: indices change as the dead are cleared away.)
        for (k, u) in w.units.iter_mut().enumerate() {
            u.seed = k as u16;
        }
        let mut last = vec![None::<u16>; 6];
        let mut switches = 0;
        for _ in 0..(8.0 * 60.0) as usize {
            w.step(1.0 / 60.0);
            let alive: Vec<u16> = w.units.iter().filter(|u| u.hp > 0.0).map(|u| u.seed).collect();
            let now: Vec<Option<u16>> = w.units.iter().filter(|u| u.kind == Kind::Sniper).map(|u| w.units.get(u.target as usize).map(|o| o.seed)).collect();
            for (l, &t) in last.iter_mut().zip(&now) {
                if let (Some(a), Some(b)) = (*l, t) {
                    if a != b && alive.contains(&a) {
                        switches += 1;
                    }
                }
                if t.is_some() {
                    *l = t;
                }
            }
        }
        assert!(switches <= 6, "turned from one to another {switches} times");
    }

    #[test]
    fn tanks_and_shardbearers_break_into_a_sealed_fort() {
        let standing = |w: &World| w.walls.tile.iter().filter(|t| **t != 0).count();
        // (Tanks find out it's shut all round only as they see it.)
        for (kind, n, secs) in [(Kind::Tank, 6, 110.0), (Kind::Shardbearer, 2, 40.0)] {
            let mut w = sealed_fort(kind, n);
            run(&mut w, secs);
            assert_eq!(w.team_total(0), 0, "{kind:?}");
        }
        // Placed as a formation, too.
        let mut w = sealed_fort(Kind::Tank, 0);
        block_army(&mut w, Kind::Tank, 2, Vec2::new(415.0, 520.0), Vec2::new(465.0, 540.0), 3);
        run(&mut w, 85.0);
        assert_eq!(w.team_total(0), 0, "formation");
        // Infantry still don't hack their way in.
        let mut w = sealed_fort(Kind::Infantry, 60);
        let before = standing(&w);
        run(&mut w, 40.0);
        assert_eq!((standing(&w), w.team_total(0)), (before, 20));
        assert!(w.walls.hp.iter().zip(&w.walls.tile).all(|(h, t)| *t == 0 || *h >= 4000.0));
    }

    #[test]
    fn half_wall_is_fired_over_and_holds() {
        let mut w = World::new();
        let cell = |x: i32, y: i32| Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL);
        let mut cells = Vec::new();
        for y in 140..=170 {
            w.walls.set_cell(150, y, Tile::HalfWall);
            cells.push(y as usize * NAV_W + 150);
        }
        for k in 0..60 {
            w.spawn(Kind::Infantry, 0, cell(148, 142) + Vec2::new(-((k % 3) as f32) * 1.2, (k / 3) as f32 * 2.5), Vec2::X);
        }
        for k in 0..60 {
            w.spawn(Kind::Infantry, 1, cell(165, 142) + Vec2::new((k % 3) as f32 * 1.2, (k / 3) as f32 * 2.5), -Vec2::X);
        }
        run(&mut w, 25.0);
        let red = w.units.iter().filter(|u| u.team == 0).count();
        let blue = w.units.iter().filter(|u| u.team == 1).count();
        assert!(blue < 50, "troops behind a half wall should shoot over it (blue left {blue})");
        assert!(red > 0, "cover should keep some alive (blue left {blue})");
        let intact = cells.iter().all(|&i| w.walls.tile[i] == Tile::HalfWall as u8);
        let worst = cells.iter().map(|&i| w.walls.hp_frac(i)).fold(1.0f32, f32::min);
        assert!(intact && worst > 0.8, "rifle fire shouldn't wreck a half wall (worst {worst})");
    }

    #[test]
    fn barracks_fills_and_turns_out_troops_until_destroyed() {
        let mut w = World::new();
        let at = Vec2::new(300.0, 300.0);
        assert!(w.place(Kind::Barracks, 0, at, Vec2::X));
        let b = w.units.len() - 1;
        assert_eq!(w.units[b].garrison, EMPTY_GARRISON);
        // Dropping a blue swordsman inside fills it (and makes it blue) instead of placing him.
        let rev = w.rev;
        assert!(!w.place(Kind::Swordsman, 1, at + Vec2::new(1.0, 0.5), Vec2::X));
        assert_eq!(w.units.len(), 1);
        assert_eq!((w.units[b].garrison, w.units[b].team), (Kind::Swordsman as u8, 1));
        assert!(w.rev > rev);
        // An enemy far away so the battle is on.
        w.spawn(Kind::Infantry, 0, Vec2::new(900.0, 900.0), -Vec2::X);
        run(&mut w, 3.05);
        let made = w.units.iter().filter(|u| u.kind == Kind::Swordsman && u.team == 1).count();
        assert!((3..=4).contains(&made), "one recruit a second (got {made})");
        // Recruits never stand inside the building.
        for u in w.units.iter().filter(|u| u.kind == Kind::Swordsman) {
            assert!(u.pos.distance(at) >= 3.2, "recruit inside the barracks at {}", u.pos.distance(at));
        }
        // Knock it down: production stops.
        let bi = w.units.iter().position(|u| u.kind == Kind::Barracks).unwrap();
        w.units[bi].hp = 0.0;
        run(&mut w, 0.1);
        let n = w.units.iter().filter(|u| u.kind == Kind::Swordsman).count();
        run(&mut w, 3.0);
        assert_eq!(w.units.iter().filter(|u| u.kind == Kind::Swordsman).count(), n);
        assert!(w.units.iter().all(|u| u.kind != Kind::Barracks));
    }

    /// Ten riflemen who never shoot, in a clump around `at`.
    fn passive_squad(w: &mut World, team: u8, at: Vec2) {
        for k in 0..10 {
            w.spawn(Kind::Infantry, team, at + Vec2::new((k % 2) as f32 * 1.2, (k / 2) as f32 * 1.2 - 2.4), -Vec2::X);
            w.units.last_mut().unwrap().cooldown = 1e9;
        }
    }

    #[test]
    fn bomber_runs_in_and_takes_a_squad_along() {
        let mut w = World::new();
        w.spawn(Kind::Bomber, 0, Vec2::new(200.0, 200.0), Vec2::X);
        // A friend standing in the blast is unharmed.
        w.spawn(Kind::Medic, 0, Vec2::new(228.0, 200.0), Vec2::X);
        passive_squad(&mut w, 1, Vec2::new(230.0, 200.0));
        run(&mut w, 2.0);
        assert!(w.units.iter().any(|u| u.kind == Kind::Bomber), "should still be running");
        run(&mut w, 4.0);
        assert!(w.units.iter().all(|u| u.kind != Kind::Bomber), "should have blown up");
        let left = w.units.iter().filter(|u| u.team == 1).count();
        // (Shooters in a firefight keep a little room, so not all of them.)
        assert!(left <= 4, "one bomber should wreck a tight squad ({left} of 10 left)");
        assert_eq!(w.kills[0] as usize, 10 - left);
        assert_eq!((w.losses[0], w.losses[1] as usize, w.kills[1]), (1, 10 - left, 0));
        assert!(w.units.iter().any(|u| u.kind == Kind::Medic), "own side is spared");
        assert!(w.fx.new_decals.iter().all(|d| d.kind != 2), "bombers leave blood, not soot");
    }

    #[test]
    fn shot_bombers_go_off_and_chain_into_enemy_bombers() {
        let mut w = World::new();
        w.spawn(Kind::Bomber, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Bomber, 1, Vec2::new(302.5, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 0, Vec2::new(305.5, 300.0), Vec2::X);
        w.recount();
        w.cgrid.build(&w.units, false);
        w.units[0].hp = 0.0;
        w.run_bombers();
        w.process_deaths();
        // Red's vest kills the blue bomber, whose vest kills the red rifleman.
        assert_eq!(w.units.len(), 0);
        assert_eq!((w.losses[0], w.losses[1]), (2, 1));
    }

    #[test]
    fn bomber_held_up_by_a_half_wall_blows_there() {
        let mut w = World::new();
        for y in 0..NAV_W as i32 {
            w.walls.set_cell(120, y, Tile::HalfWall);
        }
        w.spawn(Kind::Bomber, 0, Vec2::new(225.0, 200.0), Vec2::X);
        passive_squad(&mut w, 1, Vec2::new(242.7, 200.0));
        run(&mut w, 8.0);
        assert!(w.units.iter().all(|u| u.kind != Kind::Bomber), "should go off at the wall");
        assert!(w.kills[0] >= 3, "the blast should reach over the wall ({} killed)", w.kills[0]);
    }

    #[test]
    fn empty_barracks_turns_out_nothing() {
        let mut w = World::new();
        w.place(Kind::Barracks, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        run(&mut w, 3.0);
        assert_eq!(w.units.len(), 2);
    }

    #[test]
    fn melee_spreads_over_the_enemy_line() {
        // A deep red block charges a single wide blue line. Nearest-first
        // targeting sends most of the block at the few blue men nearest its
        // middle; spread targeting covers the line.
        let mut w = World::new();
        for k in 0..60 {
            w.spawn(Kind::Swordsman, 0, Vec2::new(200.0 + (k / 10) as f32 * 1.2, 290.0 + (k % 10) as f32 * 1.2), Vec2::X);
        }
        for k in 0..30 {
            w.spawn(Kind::Swordsman, 1, Vec2::new(225.0, 276.0 + k as f32 * 1.4), -Vec2::X);
        }
        for u in w.units.iter_mut().filter(|u| u.team == 1) {
            u.cooldown = 1e9; // blue just stands there
        }
        run(&mut w, 1.0);
        let mut hits = vec![0u32; w.units.len()];
        for u in w.units.iter().filter(|u| u.team == 0 && u.target != NONE) {
            hits[u.target as usize] += 1;
        }
        let worst = *hits.iter().max().unwrap();
        let distinct = hits.iter().filter(|&&h| h > 0).count();
        // (A few from all sides of a man is fine: they surround him.)
        assert!(worst <= 7 && distinct >= 12, "targets bunched: max {worst} on one, {distinct} distinct");
    }

    #[test]
    fn follow_survives_compaction() {
        let mut w = World::new();
        for k in 0..10 {
            w.spawn(Kind::Infantry, 0, Vec2::new(100.0 + k as f32 * 3.0, 100.0), Vec2::X);
        }
        w.follow = 7;
        let pos = w.units[7].pos;
        w.units[2].hp = 0.0;
        w.units[5].hp = 0.0;
        w.process_deaths();
        assert_eq!(w.units[w.follow as usize].pos, pos);
        w.units[w.follow as usize].hp = 0.0;
        w.process_deaths();
        assert_eq!(w.follow, NONE);
    }

    #[test]
    fn formation_fills_the_drag_with_equal_blocks() {
        use crate::scenarios::{place_formation, preview_count, preview_positions, FormationPreview};
        for (size, block) in [(Vec2::new(40.0, 25.0), 8), (Vec2::new(63.0, 7.0), 5), (Vec2::new(3.0, 2.0), 10), (Vec2::new(90.0, 90.0), 12)] {
            let a = Vec2::new(200.0, 200.0);
            // Dragged up and to the left: the corners' order doesn't matter.
            let pv = FormationPreview { kind: Kind::Infantry, team: 0, a: a + size, b: a, spacing: 1.3, block, facing: Vec2::X };
            let mut pts = Vec::new();
            preview_positions(&pv, |p| pts.push(p));
            assert_eq!(pts.len(), preview_count(&pv));
            assert!(pts.iter().all(|p| p.cmpge(a - 0.01).all() && p.cmple(a + size + 0.01).all()), "stays inside the drag");
            // Along the top row: runs of equal length with clear lanes between.
            let row: Vec<f32> = pts.iter().filter(|p| (p.y - pts[0].y).abs() < 1e-3).map(|p| p.x).collect();
            let mut runs = vec![1];
            for w in row.windows(2) {
                if w[1] - w[0] > 1.3 * 2.0 {
                    runs.push(1);
                } else {
                    *runs.last_mut().unwrap() += 1;
                }
            }
            assert!(runs.iter().all(|r| *r == runs[0]), "uneven blocks {runs:?}");
            if size.x > 35.0 {
                assert!(runs.len() >= 3, "{runs:?}");
                assert!((row.last().unwrap() - (a.x + size.x)).abs() < 0.01, "reaches the far edge");
            }
            let mut w = World::new();
            assert_eq!(place_formation(&mut w, &pv), pts.len());
        }
    }

    #[test]
    fn flash_clears_a_squad_through_a_wall() {
        let mut w = World::new();
        assert!(w.spawn(Kind::Flash, 0, Vec2::new(200.0, 300.0), Vec2::X));
        w.walls.paint_line(Vec2::new(260.0, 270.0), Vec2::new(260.0, 330.0), 1.0, crate::sim::Tile::Wall);
        for k in 0..30 {
            let p = Vec2::new(275.0 + (k % 5) as f32 * 2.0, 290.0 + (k / 5) as f32 * 2.0);
            assert!(w.spawn(Kind::Infantry, 1, p, -Vec2::X));
        }
        run(&mut w, 10.0);
        let infantry = w.units.iter().filter(|u| u.team == 1).count();
        assert_eq!(infantry, 0, "Flash should clear the squad");
        assert!(w.units.iter().any(|u| u.kind == Kind::Flash), "Flash should survive rifle fire");
    }

    #[test]
    fn flash_infinite_mass_punch_kills_a_tank() {
        let mut w = World::new();
        assert!(w.spawn(Kind::Flash, 0, Vec2::new(200.0, 300.0), Vec2::X));
        assert!(w.spawn(Kind::Tank, 1, Vec2::new(400.0, 300.0), -Vec2::X));
        run(&mut w, 1.0);
        assert!(!w.units.iter().any(|u| u.kind == Kind::Tank), "tank should be destroyed in one strike");
    }

    #[test]
    fn railgun_slugs_kill_whatever_they_hit_in_one() {
        for shooter in [Kind::Railgunner, Kind::SuperRailgunner] {
            for target in [Kind::Tank, Kind::SuperRailgunner, Kind::Shardbearer, Kind::Heavy] {
                let mut w = World::new();
                assert!(w.spawn(shooter, 0, Vec2::new(200.0, 300.0), Vec2::X));
                assert!(w.spawn(target, 1, Vec2::new(230.0, 300.0), -Vec2::X));
                // The target may shoot back with a railgun of its own.
                w.units[0].hp = f32::INFINITY;
                let full = target.stats().hp;
                let dt = 1.0 / 60.0;
                let mut dead = false;
                for _ in 0..(20.0 / dt) as usize {
                    w.step(dt);
                    match w.units.iter().find(|u| u.team == 1) {
                        Some(t) => assert!(t.hp >= full, "{shooter:?} left a {target:?} hurt at {} hp", t.hp),
                        None => {
                            dead = true;
                            break;
                        }
                    }
                }
                assert!(dead, "{shooter:?} never killed the {target:?}");
            }
        }
    }

    #[test]
    fn super_railgunner_is_a_special_with_three_tanks_of_hull() {
        assert_eq!(Kind::SuperRailgunner.stats().hp, 3.0 * Kind::Tank.stats().hp);
        assert!(Kind::SuperRailgunner.is_special() && !Kind::Railgunner.is_special());
        assert_eq!(Kind::Railgunner.stats().hp, Kind::Infantry.stats().hp);
        assert_eq!(Kind::Railgunner.stats().range, Kind::Infantry.stats().range);
    }

    #[test]
    fn shardbearer_cleaves_and_cuts_walls() {
        let mut w = World::new();
        assert!(w.spawn(Kind::Shardbearer, 0, Vec2::new(200.0, 300.0), Vec2::X));
        // Enemies sealed inside a stone box: the only way in is to cut.
        let (a, b) = (Vec2::new(214.0, 290.0), Vec2::new(230.0, 310.0));
        for (p, q) in [(a, Vec2::new(b.x, a.y)), (Vec2::new(b.x, a.y), b), (b, Vec2::new(a.x, b.y)), (Vec2::new(a.x, b.y), a)] {
            w.walls.paint_line(p, q, 1.0, crate::sim::Tile::Wall);
        }
        for k in 0..8 {
            assert!(w.spawn(Kind::Infantry, 1, Vec2::new(220.0 + (k % 4) as f32 * 1.2, 299.0 + (k / 4) as f32 * 1.2), -Vec2::X));
        }
        run(&mut w, 20.0);
        assert_eq!(w.units.iter().filter(|u| u.team == 1).count(), 0, "squad behind stone should be cut down");
        assert!(w.units.iter().any(|u| u.kind == Kind::Shardbearer));
    }

    #[test]
    fn shardblade_kills_people_in_one_strike() {
        let mut w = World::new();
        assert!(w.spawn(Kind::Shardbearer, 0, Vec2::new(200.0, 300.0), Vec2::X));
        // Heavies have 240 hp and armor; a blade that severs the soul doesn't care.
        assert!(w.spawn(Kind::Heavy, 1, Vec2::new(201.9, 300.0), -Vec2::X));
        w.units[1].cooldown = 99.0;
        let mut swings = 0;
        for _ in 0..240 {
            w.step(1.0 / 60.0);
            if w.units.len() == 1 {
                break;
            }
            swings += 1;
        }
        assert_eq!(w.units.len(), 1, "heavy should be dead");
        // Within ~2 swings (0.7 s apart, 90% accurate).
        assert!(swings < 100, "took {swings} steps");
        assert!(w.fx.new_decals.iter().any(|d| d.kind == 0), "every death leaves blood");
    }

    #[test]
    fn shardbearer_lunges_at_nearby_target() {
        let mut w = World::new();
        assert!(w.spawn(Kind::Shardbearer, 0, Vec2::new(200.0, 300.0), Vec2::X));
        assert!(w.spawn(Kind::Infantry, 1, Vec2::new(214.0, 300.0), -Vec2::X));
        w.units[1].cooldown = 99.0;
        run(&mut w, 0.5);
        let sb = w.units.iter().find(|u| u.kind == Kind::Shardbearer).unwrap();
        // Walking at 8.5 m/s he'd be ~4 m along; the lunge closes most of the gap.
        assert!(sb.pos.x > 208.0 || w.units.len() == 1, "shardbearer x {}", sb.pos.x);
    }

    #[test]
    fn crowd_cannot_squeeze_through_sandbags() {
        let mut w = World::new();
        // A sandbag line, and a dense army pressed against it whose enemy is
        // visible (sandbags don't block sight) just out of rifle range.
        let wall_y = 300.0;
        w.walls.paint_line(Vec2::new(150.0, wall_y), Vec2::new(450.0, wall_y), 1.0, crate::sim::Tile::Sandbag);
        let mut n = 0;
        for k in 0..3000 {
            let p = Vec2::new(250.0 + (k % 100) as f32 * 1.0, wall_y - 2.5 - (k / 100) as f32 * 1.0);
            if w.spawn(Kind::Infantry, 0, p, Vec2::Y) {
                n += 1;
            }
        }
        assert!(n > 2500);
        // Enemies beyond the line; out of range at first, so the army presses in.
        for k in 0..20 {
            assert!(w.spawn(Kind::Tank, 1, Vec2::new(260.0 + k as f32 * 4.0, wall_y + 30.0), -Vec2::Y));
        }
        for u in w.units.iter_mut().filter(|u| u.team == 1) {
            u.cooldown = 1e9;
        }
        let mut crossed = 0;
        for _ in 0..(8.0 * 60.0) as usize {
            for u in w.units.iter_mut().filter(|u| u.team == 1) {
                u.cooldown = 1e9;
                u.hp = 1e9;
            }
            w.step(1.0 / 60.0);
            crossed = crossed.max(
                w.units.iter().filter(|u| u.team == 0 && u.pos.y > wall_y + 1.0 && u.pos.x > 160.0 && u.pos.x < 440.0).count(),
            );
        }
        assert_eq!(crossed, 0, "{crossed} troops were pushed through intact sandbags");
    }

    #[test]
    fn diagonal_sandbag_joints_hold() {
        let mut w = World::new();
        // A diamond of sandbags: every cell touches its neighbours only at a
        // corner (what an angled line or a stepped join produces).
        let (cx, cy, r) = (150i32, 150i32, 12i32);
        let mut cells = Vec::new();
        for dx in -r..=r {
            let dy = r - dx.abs();
            for y in [cy - dy, cy + dy] {
                w.walls.set_cell(cx + dx, y, crate::sim::Tile::Sandbag);
                cells.push(y as usize * NAV_W + (cx + dx) as usize);
            }
        }
        // Unbreakable, so any escape is a collision leak.
        for &c in &cells {
            w.walls.hp[c] = 1e12;
        }
        let center = Vec2::new((cx as f32 + 0.5) * CELL, (cy as f32 + 0.5) * CELL);
        for k in 0..300 {
            let p = center + Vec2::new((k % 15) as f32 * 0.9 - 6.3, (k / 15) as f32 * 0.9 - 9.0);
            w.spawn(Kind::Sniper, 0, p, Vec2::X);
        }
        for k in 0..10 {
            assert!(w.spawn(Kind::Tank, 1, center + Vec2::new(70.0, k as f32 * 4.0 - 20.0), -Vec2::X));
        }
        let inside = |p: Vec2| {
            let d = (p - center) / CELL;
            d.x.abs() + d.y.abs() < r as f32 + 0.5
        };
        let mut escaped = 0;
        for _ in 0..(15.0 * 60.0) as usize {
            for u in w.units.iter_mut().filter(|u| u.team == 1) {
                u.cooldown = 1e9;
                u.hp = 1e9;
            }
            w.step(1.0 / 60.0);
            escaped = escaped.max(w.units.iter().filter(|u| u.team == 0 && !inside(u.pos)).count());
        }
        assert_eq!(escaped, 0, "{escaped} snipers slipped through diagonal sandbag joints");
    }

    #[test]
    fn shooters_hold_a_sealed_sandbag_fort() {
        let mut w = World::new();
        // A wide closed sandbag square with snipers and medics inside.
        let (x0, y0, x1, y1) = (120i32, 140i32, 180i32, 156i32);
        let mut cells = Vec::new();
        for x in x0..=x1 {
            for y in [y0, y1] {
                w.walls.set_cell(x, y, crate::sim::Tile::Sandbag);
                cells.push(y as usize * NAV_W + x as usize);
            }
        }
        for y in y0..=y1 {
            for x in [x0, x1] {
                w.walls.set_cell(x, y, crate::sim::Tile::Sandbag);
                cells.push(y as usize * NAV_W + x as usize);
            }
        }
        let cell = |x: i32, y: i32| Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL);
        // Snipers at the east end, medics at the far west end (~90 m apart).
        for k in 0..120 {
            w.spawn(Kind::Sniper, 0, cell(165, 145) + Vec2::new((k % 20) as f32 * 1.0, (k / 20) as f32 * 1.0), Vec2::X);
        }
        for k in 0..12 {
            w.spawn(Kind::Medic, 0, cell(123, 146) + Vec2::new((k % 4) as f32 * 1.0, (k / 4) as f32 * 1.0), Vec2::X);
        }
        // Enemy out of sight range: the snipers have nobody to shoot yet.
        for k in 0..5 {
            assert!(w.spawn(Kind::Tank, 1, cell(180, 148) + Vec2::new(180.0, k as f32 * 5.0), -Vec2::X));
        }
        let wounded = w.units.iter().position(|u| u.kind == Kind::Sniper).unwrap();
        w.units[wounded].hp = 20.0;
        run(&mut w, 20.0);
        let untouched = cells.iter().all(|&i| w.walls.tile[i] == 2 && w.walls.hp[i] >= 380.0);
        assert!(untouched, "shooters should hold the fort, not hack at it");
        // The medics have ~90 m to cover while the snipers settle at the wall.
        run(&mut w, 20.0);
        let low = w.units.iter().filter(|u| u.kind == Kind::Sniper).map(|u| u.hp).fold(f32::MAX, f32::min);
        assert!(low > 60.0, "medics should cross the fort to heal (lowest sniper hp {low})");
    }

    #[test]
    fn idle_medic_stays_behind_its_army() {
        let mut w = World::new();
        // Slow heavies advancing, a faster medic among them, enemy far east.
        for k in 0..4 {
            assert!(w.spawn(Kind::Heavy, 0, Vec2::new(300.0, 296.0 + k as f32 * 3.0), Vec2::X));
        }
        assert!(w.spawn(Kind::Medic, 0, Vec2::new(302.0, 300.0), Vec2::X));
        assert!(w.spawn(Kind::Infantry, 1, Vec2::new(520.0, 300.0), -Vec2::X));
        run(&mut w, 8.0);
        let medic = w.units.iter().find(|u| u.kind == Kind::Medic).unwrap();
        let front = w.units.iter().filter(|u| u.kind == Kind::Heavy).map(|u| u.pos.x).fold(f32::MIN, f32::max);
        assert!(medic.pos.x < front - 2.0, "medic x {} should trail the heavies (front {})", medic.pos.x, front);
    }

    #[test]
    fn converting_switches_team_inside_box_only() {
        let mut w = World::new();
        assert!(w.spawn(Kind::Infantry, 1, Vec2::new(100.0, 100.0), Vec2::X));
        assert!(w.spawn(Kind::Tank, 2, Vec2::new(105.0, 102.0), Vec2::X));
        assert!(w.spawn(Kind::Infantry, 1, Vec2::new(200.0, 200.0), Vec2::X));
        w.select_rect(Vec2::new(90.0, 90.0), Vec2::new(110.0, 110.0));
        let n = w.edit(edit::Change::Team(4));
        assert_eq!(n, 2);
        assert_eq!(w.units[0].team, 4);
        assert_eq!(w.units[1].team, 4);
        assert_eq!(w.units[2].team, 1);
        assert_eq!(w.counts[4][Kind::Tank as usize], 1);
        assert_eq!(w.present, (1 << 1) | (1 << 4));
    }

    #[test]
    fn engineer_repairs_damaged_nest() {
        let mut w = World::new();
        assert!(w.spawn(Kind::MgNest, 0, Vec2::new(300.0, 300.0), Vec2::X));
        assert!(w.spawn(Kind::Engineer, 0, Vec2::new(292.0, 300.0), Vec2::X));
        // An enemy far out of range so the battle is "on".
        assert!(w.spawn(Kind::Infantry, 1, Vec2::new(700.0, 300.0), -Vec2::X));
        w.units[0].hp = 500.0;
        run(&mut w, 6.0);
        let nest = w.units.iter().find(|u| u.kind == Kind::MgNest).unwrap();
        assert!(nest.hp > 600.0, "nest hp {}", nest.hp);
    }

    #[test]
    fn defending_engineers_patch_up_the_walls_and_close_breaches() {
        let mut w = World::new();
        let t = crate::sim::Tile::Wall;
        w.walls.paint_line(Vec2::new(320.0, 280.0), Vec2::new(320.0, 320.0), 1.0, t);
        flag_at(&mut w, 0, 300.0, 300.0);
        defenders(&mut w, Kind::Engineer, 0, Vec2::new(296.0, 296.0), 4);
        w.spawn(Kind::MgNest, 1, Vec2::new(700.0, 300.0), -Vec2::X);
        let whole: Vec<u8> = w.walls.tile.clone();
        let cells: Vec<usize> = (0..whole.len()).filter(|&i| whole[i] == t as u8).collect();
        for (k, &c) in cells.iter().enumerate() {
            let hp = w.walls.hp[c];
            w.walls.damage(c, hp * if k % 5 == 0 { 2.0 } else { 0.6 });
        }
        assert_ne!(w.walls.tile, whole);
        run(&mut w, 90.0);
        assert!(cells.iter().all(|&c| w.walls.tile[c] == t as u8 && w.walls.hp_frac(c) > 0.85), "all back up");
        run(&mut w, 15.0);
        let home = |u: &Unit| u.pos.distance(Vec2::new(300.0, 300.0)) < 12.0;
        assert!(w.units.iter().filter(|u| u.kind == Kind::Engineer).all(home), "and back at their posts");
    }

    #[test]
    fn engineer_walls_off_mortar_nest() {
        let mut w = World::new();
        assert!(w.spawn(Kind::MortarNest, 0, Vec2::new(300.0, 300.0), Vec2::X));
        assert!(w.spawn(Kind::Engineer, 0, Vec2::new(295.0, 304.0), Vec2::X));
        assert!(w.spawn(Kind::Infantry, 1, Vec2::new(700.0, 300.0), -Vec2::X));
        run(&mut w, 15.0);
        let walls = w.walls.tile.iter().filter(|&&t| t == Tile::Wall as u8).count();
        assert!(walls >= 2, "walls built: {walls}");
        // Built in front of the nest (toward the enemy, +x).
        let (cx, _) = Walls::cell_of(Vec2::new(300.0, 300.0));
        let ahead = (0..NAV_W * NAV_W).filter(|&i| w.walls.tile[i] == 1 && (i % NAV_W) as i32 > cx).count();
        assert_eq!(ahead, walls);
    }

    fn block_army(w: &mut World, kind: Kind, team: u8, a: Vec2, b: Vec2, block: u32) -> usize {
        use crate::scenarios::{place_formation, FormationPreview};
        let facing = if team == 0 { Vec2::X } else { -Vec2::X };
        place_formation(w, &FormationPreview { kind, team, a, b, spacing: 1.4, block, facing })
    }

    /// Average distance of block members from their places.
    fn disorder(w: &World) -> f32 {
        let mut sum = 0.0;
        let mut n = 0;
        for u in w.units.iter().filter(|u| u.squad != NONE) {
            sum += u.pos.distance(w.squads[u.squad as usize].pos + u.slot);
            n += 1;
        }
        sum / n as f32
    }

    #[test]
    fn formation_holds_on_the_march_and_around_a_wall() {
        let mut w = World::new();
        // The way ahead of the middle blocks is walled off.
        w.walls.paint_line(Vec2::new(340.0, 490.0), Vec2::new(340.0, 530.0), 1.0, Tile::Wall);
        let n = block_army(&mut w, Kind::Infantry, 0, Vec2::new(280.0, 460.0), Vec2::new(310.0, 560.0), 8);
        w.spawn(Kind::Infantry, 1, Vec2::new(600.0, 510.0), -Vec2::X);
        run(&mut w, 4.0);
        assert!(disorder(&w) < 0.5, "in step: {}", disorder(&w));
        run(&mut w, 50.0);
        assert!(w.squads.iter().all(|q| !q.broken && q.pos.x > 345.0), "all past the wall, unbroken");
        // (A few at the edge of a block may go round the other end and fall out.)
        let kept = w.units.iter().filter(|u| u.squad != NONE).count();
        assert!(kept * 100 >= n * 99, "{kept} of {n} kept their places");
        assert!(disorder(&w) < 0.6, "reformed after the wall: {}", disorder(&w));
    }

    #[test]
    fn formation_breaks_to_charge_and_when_decimated() {
        let mut w = World::new();
        block_army(&mut w, Kind::Swordsman, 0, Vec2::new(300.0, 500.0), Vec2::new(310.0, 510.0), 8);
        passive_squad(&mut w, 1, Vec2::new(350.0, 505.0));
        run(&mut w, 2.0);
        assert!(!w.squads[0].broken, "still far off");
        run(&mut w, 8.0);
        assert!(w.squads[0].broken, "charged");

        let mut w = World::new();
        block_army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 500.0), Vec2::new(310.0, 510.0), 8);
        w.spawn(Kind::Infantry, 1, Vec2::new(600.0, 510.0), -Vec2::X);
        run(&mut w, 0.1);
        let keep = w.units.len() / 5;
        for u in w.units.iter_mut().filter(|u| u.team == 0).skip(keep) {
            u.hp = 0.0;
        }
        run(&mut w, 0.1);
        assert!(w.squads[0].broken);
    }

    #[test]
    fn medic_heals_from_behind_the_front_line() {
        let mut w = World::new();
        for k in 0..5 {
            w.spawn(Kind::Heavy, 0, Vec2::new(300.0, 296.0 + k as f32 * 2.0), Vec2::X);
        }
        w.spawn(Kind::Medic, 0, Vec2::new(288.0, 300.0), Vec2::X);
        w.units[2].hp = 100.0;
        w.spawn(Kind::Infantry, 1, Vec2::new(700.0, 300.0), -Vec2::X);
        run(&mut w, 8.0);
        assert!(w.units[2].hp > 150.0, "healed: {}", w.units[2].hp);
        let gap = w.units[2].pos.x - w.units[5].pos.x;
        assert!((2.0..8.0).contains(&gap), "close behind, {gap} m");
    }

    #[test]
    fn medic_goes_around_a_wall_to_its_fighters() {
        let mut w = World::new();
        w.walls.paint_line(Vec2::new(300.0, 240.0), Vec2::new(300.0, 300.0), 1.0, crate::sim::Tile::Wall);
        // Fighters that stay put on the far side.
        w.spawn(Kind::Flag, 0, Vec2::new(308.0, 270.0), Vec2::X);
        w.place_defend = true;
        for k in 0..4 {
            assert!(w.place(Kind::Heavy, 0, Vec2::new(306.0, 264.0 + k as f32 * 4.0), Vec2::X));
        }
        w.place_defend = false;
        assert!(w.spawn(Kind::Medic, 0, Vec2::new(294.0, 270.0), Vec2::X));
        w.spawn(Kind::MgNest, 1, Vec2::new(700.0, 270.0), -Vec2::X);
        run(&mut w, 40.0);
        let medic = w.units.iter().find(|u| u.kind == Kind::Medic).unwrap();
        assert!(medic.pos.x > 301.0, "still behind the wall at {}", medic.pos);
    }

    fn no_intel_grid(w: &mut World, team: u8, at: Vec2, n: usize) {
        w.place_intel = false;
        for k in 0..n * n {
            assert!(w.spawn(Kind::Infantry, team, at + Vec2::new((k % n) as f32, (k / n) as f32) * 2.0, Vec2::X));
        }
        w.place_intel = true;
    }

    #[test]
    fn without_intel_troops_stay_put_until_they_see_someone() {
        let mut w = World::new();
        no_intel_grid(&mut w, 0, Vec2::new(300.0, 300.0), 8);
        w.spawn(Kind::MgNest, 1, Vec2::new(500.0, 307.0), -Vec2::X);
        let before: Vec<Vec2> = w.units.iter().map(|u| u.pos).collect();
        run(&mut w, 10.0);
        assert!(w.units.iter().zip(&before).all(|(u, p)| u.pos.distance(*p) < 0.2), "nobody moves");

        // Someone walks into view of the right-hand edge: word gets around.
        w.spawn(Kind::Barracks, 2, Vec2::new(355.0, 307.0), -Vec2::X);
        run(&mut w, 6.0);
        assert!(w.units.iter().filter(|u| u.team == 0).all(|u| u.intel == 1 << 2), "all know of team 2, and only team 2");
    }

    #[test]
    fn scout_finds_the_enemy_and_alerts_a_big_army() {
        let mut w = World::new();
        // Walled in on the enemy's side; the scout has to go around.
        w.walls.paint_line(Vec2::new(440.0, 420.0), Vec2::new(440.0, 600.0), 1.0, Tile::Wall);
        no_intel_grid(&mut w, 0, Vec2::new(340.0, 470.0), 40);
        w.spawn(Kind::Scout, 0, Vec2::new(430.0, 500.0), Vec2::X);
        assert!(!w.units.last().unwrap().omni, "scouts never start with intel");
        w.spawn(Kind::Barracks, 1, Vec2::new(800.0, 500.0), -Vec2::X);
        let army = |w: &World| {
            let a: Vec<&Unit> = w.units.iter().filter(|u| u.kind == Kind::Infantry).collect();
            let told = a.iter().filter(|u| u.intel == 2).count();
            (told, a.len(), a.iter().map(|u| u.pos.x).sum::<f32>() / a.len() as f32)
        };
        let x0 = army(&w).2;
        let (mut spotted, mut first, mut all) = (0.0, 0.0, 0.0);
        while w.time < 240.0 && all == 0.0 {
            run(&mut w, 0.25);
            let scout = w.units.iter().find(|u| u.kind == Kind::Scout).expect("scout lives");
            if spotted == 0.0 && scout.intel != 0 {
                spotted = w.time;
                assert!(scout.alert > 0.0 && scout.alert_team == 1);
            }
            let (told, n, x) = army(&w);
            if told == 0 {
                assert!((x - x0).abs() < 0.5, "waits for news");
            } else if first == 0.0 {
                first = w.time;
            }
            if told == n {
                all = w.time;
            }
        }
        println!("spotted {spotted:.1}s, first told {first:.1}s, all told {all:.1}s");
        assert!(spotted > 0.0 && first > spotted && all > first, "spotted {spotted}, first {first}, all {all}");
        assert!(all - first < 20.0);
        run(&mut w, 10.0);
        assert!(army(&w).2 > x0 + 10.0, "on the attack");
    }

    #[test]
    fn intel_on_one_enemy_leads_to_that_enemy() {
        let mut w = World::new();
        no_intel_grid(&mut w, 0, Vec2::new(500.0, 500.0), 5);
        for u in &mut w.units {
            u.intel = 1 << 2;
        }
        // Team 1 is closer, but nobody knows about it.
        w.spawn(Kind::Barracks, 1, Vec2::new(400.0, 505.0), Vec2::X);
        w.spawn(Kind::Barracks, 2, Vec2::new(700.0, 505.0), -Vec2::X);
        run(&mut w, 10.0);
        assert!(w.units.iter().filter(|u| u.team == 0).all(|u| u.pos.x > 525.0));
    }

    #[test]
    fn troops_under_fire_from_out_of_sight_go_after_the_shooters() {
        for (kind, away) in [(Kind::MgNest, 62.0), (Kind::MortarNest, 120.0), (Kind::Zeus, 80.0)] {
            let mut w = World::new();
            w.place_intel = false;
            block_army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 480.0), Vec2::new(325.0, 520.0), 8);
            // Too far from the others to hear about it.
            w.spawn(Kind::Infantry, 0, Vec2::new(200.0, 800.0), Vec2::X);
            w.place_intel = true;
            let x = 325.0 + away;
            w.spawn(kind, 1, Vec2::new(x, 500.0), -Vec2::X);
            let start: Vec<Vec2> = w.squads.iter().map(|q| q.pos).collect();
            run(&mut w, 12.0);
            assert!(w.squads.iter().zip(&start).all(|(q, p)| q.broken || q.pos.x > p.x + 5.0), "{kind:?}: still standing there");
            let loner = w.units.iter().find(|u| u.team == 0 && u.pos.y > 700.0).unwrap();
            assert!(loner.intel == 0 && loner.pos.x < 201.0);
        }
        // A scout's pistol gives nothing away.
        let mut w = World::new();
        w.place_intel = false;
        w.spawn(Kind::Tank, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        w.step(1.0 / 60.0);
        w.spawn(Kind::Scout, 1, Vec2::new(312.0, 300.0), -Vec2::X);
        w.recount();
        w.fire(2, 0);
        assert_eq!(w.tracers.len(), 1);
        w.units.pop();
        run(&mut w, 0.5);
        assert!(w.tracers.is_empty() && w.units[0].intel == 0);
    }

    #[test]
    fn a_shotgun_hits_hard_up_close_and_spreads_out_further_off() {
        // What one blast does to the one aimed at, and to those next to them.
        let blast = |away: f32, wall: Option<Tile>| {
            let (mut aimed, mut others) = (0.0, 0.0);
            for _ in 0..40 {
                let mut w = World::new();
                w.spawn(Kind::Shotgunner, 0, Vec2::new(301.0, 301.0), Vec2::X);
                for k in [0.0, -1.0, 1.0, -2.0, 2.0] {
                    w.spawn(Kind::Infantry, 1, Vec2::new(301.0 + away, 301.0 + k), -Vec2::X);
                }
                // A friend in the line of fire is left alone.
                w.spawn(Kind::Infantry, 0, Vec2::new(303.0, 301.0), Vec2::X);
                w.recount();
                w.cgrid.build(&w.units, true);
                if let Some(t) = wall {
                    let (cx, cy) = Walls::cell_of(Vec2::new(301.0 + away - 2.0, 301.0));
                    for y in -4..=4 {
                        w.walls.set_cell(cx, cy + y, t);
                    }
                }
                w.fire(0, 1);
                assert_eq!(w.tracers.len(), PELLETS);
                for _ in 0..20 {
                    w.update_tracers(1.0 / 60.0);
                }
                assert!(w.tracers.is_empty() && w.units[6].hp == 100.0);
                aimed += (100.0 - w.units[1].hp) / 40.0;
                others += w.units[2..6].iter().map(|u| 100.0 - u.hp).sum::<f32>() / 40.0;
            }
            (aimed, others)
        };
        let (close, beside) = blast(2.0, None);
        assert!(close > 95.0 && beside < 10.0, "up close: {close} and {beside}");
        let (aimed, others) = blast(15.0, None);
        assert!(aimed < close * 0.5 && aimed > 15.0 && others > 20.0, "far: {aimed} and {others}");
        let (aimed, others) = blast(10.0, Some(Tile::Wall));
        assert_eq!((aimed, others), (0.0, 0.0), "through a wall");
        let (open, covered) = (blast(10.0, None).0, blast(10.0, Some(Tile::Sandbag)).0);
        assert!(covered < open * 0.75 && covered > 0.0, "cover: {open} to {covered}");
    }

    /// Even numbers in the open: good against infantry and blades, no match
    /// for armored machine gunners.
    #[test]
    fn shotgunners_beat_infantry_and_lose_to_heavies() {
        for (kind, wins) in [(Kind::Infantry, true), (Kind::Swordsman, true), (Kind::Heavy, false)] {
            let mut w = World::new();
            for k in 0..120 {
                let (x, y) = ((k / 20) as f32 * 1.6, (k % 20) as f32 * 1.8);
                w.spawn(Kind::Shotgunner, 0, Vec2::new(300.0 - x, 300.0 + y), Vec2::X);
                w.spawn(kind, 1, Vec2::new(370.0 + x, 300.0 + y), -Vec2::X);
            }
            run(&mut w, 45.0);
            let left = |t: u8| w.units.iter().filter(|u| u.team == t).count();
            assert!(left(wins as u8) == 0, "{kind:?}: {} shotgunners left, {} of them", left(0), left(1));
        }
    }

    #[test]
    fn the_dying_are_heard_where_they_fall() {
        let mut w = World::new();
        w.spawn(Kind::Sniper, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(390.0, 300.0), -Vec2::X);
        w.spawn(Kind::Tank, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        for k in [1, 2] {
            w.units[k].hp = 0.0;
        }
        w.process_deaths();
        let splats: Vec<Vec2> = w.sounds.iter().filter(|s| s.kind == SoundKind::Splat).map(|s| s.pos).collect();
        assert_eq!(splats, [Vec2::new(390.0, 300.0)], "people only, not tanks");
    }

    #[test]
    fn scouts_in_sight_are_shot_first() {
        let mut w = World::new();
        no_intel_grid(&mut w, 0, Vec2::new(300.0, 300.0), 4);
        // A nest close by, and a scout behind it further off.
        w.spawn(Kind::MgNest, 1, Vec2::new(325.0, 303.0), -Vec2::X);
        w.spawn(Kind::Scout, 1, Vec2::new(335.0, 303.0), -Vec2::X);
        run(&mut w, 0.5);
        let scout = w.units.iter().position(|u| u.kind == Kind::Scout).unwrap_or(usize::MAX) as u32;
        let hunters = w.units.iter().filter(|u| u.team == 0 && u.target == scout).count();
        assert!(scout == NONE || hunters >= 14, "{hunters} going for the scout");

        // Seeing only a scout doesn't give its army away.
        let mut w = World::new();
        no_intel_grid(&mut w, 0, Vec2::new(300.0, 300.0), 4);
        w.spawn(Kind::Scout, 1, Vec2::new(335.0, 303.0), -Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        run(&mut w, 1.0);
        assert!(w.units.iter().filter(|u| u.team == 0).all(|u| u.intel == 0));
    }

    #[test]
    fn armies_march_on_the_flag_instead_of_chasing_scouts() {
        for (kind, formation) in [(Kind::Infantry, false), (Kind::Swordsman, false), (Kind::Infantry, true), (Kind::Tank, false)] {
            let mut w = World::new();
            if formation {
                block_army(&mut w, kind, 0, Vec2::new(470.0, 480.0), Vec2::new(500.0, 520.0), 8);
            } else {
                for k in 0..100 {
                    w.spawn(kind, 0, Vec2::new(465.0 + (k % 10) as f32 * 4.0, 480.0 + (k / 10) as f32 * 4.0), Vec2::X);
                }
            }
            flag_at(&mut w, 1, 800.0, 500.0);
            // Much closer than the flag, on every other side.
            for at in [(380.0, 500.0), (480.0, 390.0), (480.0, 610.0), (330.0, 380.0)] {
                w.spawn(Kind::Scout, 1, Vec2::from(at), Vec2::X);
            }
            let from = w.middle_of(0);
            let secs = 25.0;
            run(&mut w, secs);
            let gained = w.middle_of(0).x - from.x;
            let due = kind.stats().speed * secs * 0.6;
            assert!(gained > due, "{kind:?}, formation {formation}: {gained} m toward the flag, not {due}");
            let strays = w.units.iter().filter(|u| u.team == 0 && u.pos.x < from.x).count();
            assert_eq!(strays, 0, "{kind:?}, formation {formation}");
        }
    }

    /// Troops without intel, so they stand where they are, with a crowd of
    /// `walkers` behind them whose way to the enemy leads right through.
    fn crowd_passing(standing: Kind, n: usize, spacing: f32, walkers: Kind) -> (World, Vec<Vec2>) {
        let mut w = World::new();
        w.place_intel = false;
        let side = (n as f32).sqrt().ceil() as usize;
        for k in 0..n {
            let at = Vec2::new((k / side) as f32, (k % side) as f32 - (side - 1) as f32 * 0.5) * spacing;
            w.spawn(standing, 0, Vec2::new(500.0, 500.0) + at, Vec2::X);
        }
        let spots = w.units.iter().map(|u| u.pos).collect();
        w.place_intel = true;
        for k in 0..400 {
            w.spawn(walkers, 0, Vec2::new(460.0 + (k / 20) as f32 * 1.2, 488.0 + (k % 20) as f32 * 1.2), Vec2::X);
        }
        w.spawn(Kind::Barracks, 1, Vec2::new(900.0, 500.0), -Vec2::X);
        (w, spots)
    }

    #[test]
    fn crowds_walk_around_troops_and_tanks_instead_of_shoving_them() {
        let mut ok = true;
        for (standing, n, spacing) in [(Kind::Tank, 4, 6.0), (Kind::Infantry, 64, 2.4), (Kind::Heavy, 36, 3.0)] {
            let (mut w, spots) = crowd_passing(standing, n, spacing, Kind::Infantry);
            run(&mut w, 35.0);
            let moved = spots.iter().zip(&w.units).map(|(p, u)| p.distance(u.pos)).sum::<f32>() / n as f32;
            let through = w.units[n..].iter().filter(|u| u.team == 0 && u.pos.x > 530.0).count();
            println!("{standing:?}: moved {moved} m, {through} got past");
            ok &= moved < 0.5 && through > 380;
        }
        // A tight formation in the way, too.
        let mut w = World::new();
        w.place_intel = false;
        block_army(&mut w, Kind::Infantry, 0, Vec2::new(495.0, 480.0), Vec2::new(512.0, 520.0), 12);
        w.place_intel = true;
        let spots: Vec<Vec2> = w.units.iter().map(|u| u.pos).collect();
        for k in 0..400 {
            w.spawn(Kind::Infantry, 0, Vec2::new(460.0 + (k / 20) as f32 * 1.2, 488.0 + (k % 20) as f32 * 1.2), Vec2::X);
        }
        w.spawn(Kind::Barracks, 1, Vec2::new(900.0, 500.0), -Vec2::X);
        let mut worst = 0.0f32;
        for _ in 0..45 {
            run(&mut w, 1.0);
            worst = worst.max(spots.iter().zip(&w.units).map(|(p, u)| p.distance(u.pos)).sum::<f32>() / spots.len() as f32);
        }
        let through = w.units[spots.len()..].iter().filter(|u| u.team == 0 && u.pos.x > 530.0).count();
        println!("formation of {}: moved {worst} m, {through} got past", spots.len());
        assert!(ok && worst < 0.5 && through > 380);
    }

    #[test]
    fn tanks_keep_clear_of_each_other() {
        let mut w = World::new();
        for k in 0..12 {
            w.spawn(Kind::Tank, 0, Vec2::new(480.0 + (k / 6) as f32 * 4.0, 470.0 + (k % 6) as f32 * 12.0), Vec2::X);
        }
        // Everyone through one gap.
        w.walls.paint_line(Vec2::new(520.0, 400.0), Vec2::new(520.0, 494.0), 1.0, Tile::Wall);
        w.walls.paint_line(Vec2::new(520.0, 506.0), Vec2::new(520.0, 600.0), 1.0, Tile::Wall);
        w.spawn(Kind::Barracks, 1, Vec2::new(900.0, 500.0), -Vec2::X);
        let (mut deep, mut n) = (0.0, 0);
        for _ in 0..2400 {
            run(&mut w, 1.0 / 59.0);
            for (i, a) in w.units.iter().enumerate().filter(|u| u.1.kind == Kind::Tank) {
                for b in w.units[i + 1..].iter().filter(|u| u.kind == Kind::Tank) {
                    let gap = a.pos.distance(b.pos) - 2.0 * Kind::Tank.stats().radius;
                    if gap < 0.0 {
                        deep -= gap;
                        n += 1;
                    }
                }
            }
        }
        let deep = deep / n.max(1) as f32;
        println!("{n} overlaps, {deep} m deep");
        assert!(deep < 0.3, "{deep} m");
        let past = w.units.iter().filter(|u| u.kind == Kind::Tank && u.pos.x > 530.0).count();
        println!("{past} got past");
        assert_eq!(past, 12);
    }

    #[test]
    fn scouts_are_hunted_down_once_theyre_all_thats_left() {
        let mut w = World::new();
        for k in 0..100 {
            w.spawn(Kind::Infantry, 0, Vec2::new(480.0 + (k % 10) as f32 * 3.0, 480.0 + (k / 10) as f32 * 3.0), Vec2::X);
        }
        w.spawn(Kind::Scout, 1, Vec2::new(800.0, 500.0), -Vec2::X);
        let from = w.middle_of(0);
        run(&mut w, 5.0);
        assert!(w.middle_of(0).distance(from) > 8.0);
    }

    #[test]
    fn formation_without_intel_waits_then_marches_as_one() {
        let mut w = World::new();
        w.place_intel = false;
        block_army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 480.0), Vec2::new(325.0, 520.0), 8);
        w.spawn(Kind::Barracks, 1, Vec2::new(600.0, 500.0), -Vec2::X);
        let start: Vec<Vec2> = w.squads.iter().map(|q| q.pos).collect();
        run(&mut w, 5.0);
        assert!(w.squads.iter().zip(&start).all(|(q, p)| q.pos.distance(*p) < 0.1));
        w.units[0].intel = 2;
        run(&mut w, 15.0);
        assert!(w.squads.iter().zip(&start).all(|(q, p)| !q.broken && q.pos.x > p.x + 15.0));
        assert!(disorder(&w) < 0.5, "{}", disorder(&w));
    }

    impl World {
        /// Middle of a team's troops.
        fn middle_of(&self, team: u8) -> Vec2 {
            let own: Vec<Vec2> = self.units.iter().filter(|u| u.team == team).map(|u| u.pos).collect();
            own.iter().sum::<Vec2>() / own.len() as f32
        }
    }

    fn flag_at(w: &mut World, team: u8, x: f32, y: f32) {
        assert!(w.place(Kind::Flag, team, Vec2::new(x, y), Vec2::X));
    }

    fn defenders(w: &mut World, kind: Kind, team: u8, at: Vec2, n: usize) {
        w.place_defend = true;
        for k in 0..n {
            assert!(w.place(kind, team, at + Vec2::new(0.0, k as f32 * 2.0), Vec2::X));
        }
        w.place_defend = false;
    }

    #[test]
    fn defenders_stay_by_their_flag_while_others_attack() {
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        defenders(&mut w, Kind::Swordsman, 0, Vec2::new(310.0, 291.0), 10);
        // Not told to defend, though right beside it.
        w.place(Kind::Infantry, 0, Vec2::new(305.0, 310.0), Vec2::X);
        w.place(Kind::Barracks, 1, Vec2::new(700.0, 300.0), -Vec2::X);
        run(&mut w, 15.0);
        for u in &w.units {
            match u.kind {
                Kind::Swordsman => assert!(u.pos.distance(Vec2::new(310.0, 300.0)) < 10.5 && u.vel.length() < 0.5, "left its post"),
                Kind::Infantry => assert!(u.pos.x > 325.0, "attacks"),
                _ => {}
            }
        }

        // They go out to meet someone who comes close, then return.
        passive_squad(&mut w, 1, Vec2::new(335.0, 300.0));
        run(&mut w, 0.1);
        let intruders = |w: &World| w.units.iter().filter(|u| u.team == 1 && u.pos.x < 600.0).count();
        assert!(intruders(&w) > 0);
        run(&mut w, 25.0);
        assert_eq!(intruders(&w), 0, "driven off");
        for u in w.units.iter().filter(|u| u.kind == Kind::Swordsman) {
            assert!(u.pos.distance(u.slot) < 1.5, "back at its post");
        }
    }

    #[test]
    fn defenders_go_to_the_help_of_friends_shot_down_nearby() {
        // Friends who aren't guards, 40 m out from the guards and the flag,
        // are shot by riflemen further out than the guards look after.
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        defenders(&mut w, Kind::Infantry, 0, Vec2::new(310.0, 291.0), 10);
        for k in 0..10 {
            assert!(w.spawn(Kind::Infantry, 0, Vec2::new(350.0, 291.0 + k as f32 * 2.0), Vec2::X));
            let u = w.units.last_mut().unwrap();
            (u.cooldown, u.hp) = (1e9, 1e6);
        }
        for k in 0..6 {
            assert!(w.spawn(Kind::Infantry, 1, Vec2::new(384.0, 292.0 + k as f32 * 3.0), -Vec2::X));
        }
        run(&mut w, 15.0);
        let helping = w.units.iter().filter(|u| u.team == 0 && u.flag != NONE && u.pos.x > 325.0).count();
        assert!(helping >= 5, "{helping} of 10 guards went to help");
        assert!(w.units.iter().filter(|u| u.team == 1).count() < 6, "nobody shot at the riflemen");
        // Once that's over, back to their places.
        for u in w.units.iter_mut().filter(|u| u.team == 1) {
            u.hp = 0.0;
        }
        run(&mut w, 30.0);
        let back = w.units.iter().filter(|u| u.team == 0 && u.flag != NONE && u.pos.distance(u.slot) < 2.0).count();
        assert!(back >= 8, "{back} back at their posts");
    }

    /// Walls drawn by hand, the guards on the far side of the yard and the
    /// enemy coming in at the gate.
    #[test]
    fn defenders_come_from_all_over_when_the_fort_is_invaded() {
        let mut w = World::new();
        let at = Vec2::splat(501.0);
        flag_at(&mut w, 0, at.x, at.y);
        for (a, b) in [
            ((-70.0, -70.0), (70.0, -70.0)),
            ((-70.0, 70.0), (70.0, 70.0)),
            ((-70.0, -70.0), (-70.0, 70.0)),
            ((70.0, -70.0), (70.0, -24.0)),
            ((70.0, -8.0), (70.0, 70.0)),
            // Between the yard and the guards.
            ((-40.0, 30.0), (-40.0, 70.0)),
        ] {
            w.walls.paint_line(at + Vec2::from(a), at + Vec2::from(b), 1.0, Tile::Wall);
        }
        w.place_defend = true;
        for k in 0..60 {
            assert!(w.place(Kind::Heavy, 0, at + Vec2::new(-62.0 + (k % 8) as f32 * 1.6, 48.0 + (k / 8) as f32 * 1.6), Vec2::X));
        }
        w.place_defend = false;
        w.spawn(Kind::Barracks, 1, Vec2::new(950.0, 501.0), -Vec2::X);
        let heavies = |w: &World| -> Vec<Unit> { w.units.iter().filter(|u| u.kind == Kind::Heavy).copied().collect() };
        // An army within sight of the walls isn't in yet.
        run(&mut w, 8.0);
        assert!(heavies(&w).iter().all(|u| u.pos.distance(u.slot) < 1.5), "still at their posts");
        for k in 0..16 {
            assert!(w.spawn(Kind::Infantry, 1, at + Vec2::new(40.0 + (k % 4) as f32 * 1.5, -16.0 + (k / 4) as f32 * 1.5), -Vec2::X));
        }
        run(&mut w, 8.0);
        let coming = heavies(&w).iter().filter(|u| u.pos.distance(u.slot) > 10.0).count();
        assert!(coming > 50, "{coming} on their way");
        run(&mut w, 45.0);
        assert_eq!(w.counts[1][Kind::Infantry as usize], 0, "driven out");
        run(&mut w, 60.0);
        let back = heavies(&w).iter().filter(|u| u.pos.distance(u.slot) < 3.0).count();
        assert!(back + 2 >= heavies(&w).len() && back > 40, "{back} of {} back", heavies(&w).len());
    }

    #[test]
    fn defenders_go_around_a_wall_to_meet_attackers() {
        for kind in [Kind::Swordsman, Kind::Infantry] {
            let mut w = World::new();
            flag_at(&mut w, 0, 300.0, 300.0);
            w.walls.paint_line(Vec2::new(316.0, 285.0), Vec2::new(316.0, 312.0), 1.0, crate::sim::Tile::Wall);
            defenders(&mut w, kind, 0, Vec2::new(308.0, 291.0), 10);
            passive_squad(&mut w, 1, Vec2::new(326.0, 300.0));
            w.spawn(Kind::Barracks, 1, Vec2::new(900.0, 300.0), -Vec2::X);
            let near = |w: &World| w.units.iter().filter(|u| u.team == 1 && u.pos.x < 600.0).count();
            run(&mut w, 0.5);
            assert!(near(&w) > 0);
            run(&mut w, 25.0);
            assert_eq!(near(&w), 0, "{kind:?} stayed behind the wall");
            run(&mut w, 15.0);
            assert!(w.units.iter().filter(|u| u.kind == kind && u.team == 0).all(|u| u.pos.distance(u.slot) < 2.0), "{kind:?} back at their posts");
        }
    }

    #[test]
    fn defenders_placed_around_their_flag_hold_their_places() {
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        flag_at(&mut w, 1, 900.0, 900.0);
        for at in [Vec2::new(380.0, 300.0), Vec2::new(240.0, 240.0)] {
            defenders(&mut w, Kind::Swordsman, 0, at, 5);
        }
        let before: Vec<Vec2> = w.units.iter().map(|u| u.pos).collect();
        run(&mut w, 10.0);
        assert!(w.units.iter().zip(&before).all(|(u, p)| u.pos.distance(*p) < 1.5));
    }

    #[test]
    fn defenders_go_to_the_nearest_flag_of_their_color() {
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        flag_at(&mut w, 0, 600.0, 300.0);
        flag_at(&mut w, 1, 420.0, 800.0);
        // A wall with no way through on the straight path.
        w.walls.paint_line(Vec2::new(340.0, 280.0), Vec2::new(340.0, 360.0), 1.0, Tile::Wall);
        defenders(&mut w, Kind::Swordsman, 0, Vec2::new(425.0, 310.0), 15);
        run(&mut w, 60.0);
        let posts: Vec<Vec2> = w.units.iter().filter(|u| u.kind == Kind::Swordsman).map(|u| u.pos).collect();
        for (i, p) in posts.iter().enumerate() {
            assert!(p.distance(Vec2::splat(300.0)) < 18.0, "{p}");
            assert!(posts[..i].iter().all(|q| q.distance(*p) > 2.5), "room between them");
        }
    }

    #[test]
    fn a_defending_formation_walks_to_the_flag_in_shape() {
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        flag_at(&mut w, 1, 900.0, 900.0);
        w.place_defend = true;
        block_army(&mut w, Kind::Infantry, 0, Vec2::new(420.0, 290.0), Vec2::new(440.0, 315.0), 6);
        w.place_defend = false;
        let before: Vec<Vec2> = w.units.iter().filter(|u| u.kind == Kind::Infantry).map(|u| u.pos).collect();
        run(&mut w, 50.0);
        let after: Vec<Vec2> = w.units.iter().filter(|u| u.kind == Kind::Infantry).map(|u| u.pos).collect();
        for (a, b) in after.iter().zip(&before) {
            assert!(((*a - after[0]) - (*b - before[0])).length() < 1.5, "kept its shape");
            assert!(a.distance(Vec2::splat(300.0)) < 35.0);
        }
    }

    #[test]
    fn a_flag_brought_down_changes_hands_at_full_health() {
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        w.place(Kind::Barracks, 0, Vec2::new(900.0, 300.0), Vec2::X);
        for k in 0..20 {
            w.place(Kind::Swordsman, 1, Vec2::new(330.0, 290.0 + k as f32), -Vec2::X);
        }
        run(&mut w, 2.0);
        let flag = |w: &World| *w.units.iter().find(|u| u.kind == Kind::Flag).unwrap();
        assert_eq!(flag(&w).team, 0);
        run(&mut w, 12.0);
        assert_eq!((flag(&w).team, flag(&w).hp), (1, Kind::Flag.stats().hp));
        // Not told to defend, they move on to the next enemy.
        run(&mut w, 15.0);
        assert!(w.units.iter().filter(|u| u.kind == Kind::Swordsman).all(|u| u.pos.x > 330.0));
    }

    #[test]
    fn defenders_who_lose_their_flag_take_the_next_or_win_it_back() {
        let lose = |w: &mut World| {
            let f = w.flags[0] as usize;
            w.damage_unit(f, 1e6, 1, Vec2::X, Hit::Ranged);
            assert_eq!(w.units[f].team, 1);
        };
        // The only one: they fight for it, and go back to defending it.
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        defenders(&mut w, Kind::Swordsman, 0, Vec2::new(290.0, 290.0), 10);
        w.place(Kind::Barracks, 1, Vec2::new(900.0, 300.0), Vec2::X);
        run(&mut w, 0.5);
        lose(&mut w);
        run(&mut w, 25.0);
        assert_eq!(w.units[w.flags[0] as usize].team, 0);
        assert!(w.units.iter().filter(|u| u.kind == Kind::Swordsman).all(|u| u.pos.distance(u.slot) < 1.5));

        // With another one left: off to that one.
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        flag_at(&mut w, 0, 300.0, 400.0);
        defenders(&mut w, Kind::Swordsman, 0, Vec2::new(290.0, 290.0), 5);
        run(&mut w, 0.5);
        lose(&mut w);
        run(&mut w, 40.0);
        assert!(w.units.iter().filter(|u| u.kind == Kind::Swordsman).all(|u| u.pos.distance(Vec2::new(300.0, 400.0)) < 20.0));
    }

    #[test]
    fn defending_works_mid_battle_and_for_recruits() {
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        w.place(Kind::Barracks, 1, Vec2::new(800.0, 300.0), -Vec2::X);
        // It's the troop dropped in that counts, not the barracks.
        w.place(Kind::Barracks, 0, Vec2::new(360.0, 300.0), Vec2::X);
        w.place_defend = true;
        w.place(Kind::Infantry, 0, Vec2::new(360.0, 300.0), Vec2::X);
        w.place_defend = false;
        run(&mut w, 5.0);
        defenders(&mut w, Kind::Swordsman, 0, Vec2::new(310.0, 300.0), 4);
        run(&mut w, 30.0);
        assert!(w.units.iter().filter(|u| u.kind == Kind::Swordsman).all(|u| u.pos.distance(Vec2::new(310.0, 303.0)) < 4.5));
        let near = w.units.iter().filter(|u| u.kind == Kind::Infantry && u.pos.distance(Vec2::splat(300.0)) < 20.0).count();
        assert!(near >= 12, "{near} recruits at the flag");
    }

    #[test]
    fn formations_storm_a_breach() {
        let mut w = World::new();
        crate::scenarios::siege_test(&mut w);
        run(&mut w, 60.0);
        let inside = w.units.iter().filter(|u| u.team == 2 && u.pos.x < 510.0).count();
        // Defenders hold the gap longer since they take cover and steady each
        // other, so the flood comes later and slower than it used to.
        assert!(inside > 600, "{inside} got in");
        assert!(w.team_total(0) < 10, "{} left", w.team_total(0));
        assert!(w.team_total(2) > 2100, "{} left", w.team_total(2));
    }

    #[test]
    fn barracks_keep_to_their_rate_and_limit() {
        let mut w = World::new();
        w.place_rate = 5.0;
        w.place_cap = 12;
        w.place(Kind::Barracks, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.place_rate = 0.5;
        w.place_cap = NONE;
        w.place(Kind::Barracks, 0, Vec2::new(300.0, 500.0), Vec2::X);
        w.place(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.place(Kind::Swordsman, 0, Vec2::new(300.0, 500.0), Vec2::X);
        w.place(Kind::Barracks, 1, Vec2::new(1000.0, 400.0), Vec2::X);
        let count = |w: &World, k: Kind| w.units.iter().filter(|u| u.kind == k).count();
        run(&mut w, 1.0);
        assert!((5..=6).contains(&count(&w, Kind::Infantry)), "{}", count(&w, Kind::Infantry));
        run(&mut w, 9.0);
        assert_eq!(count(&w, Kind::Infantry), 12, "stops at its limit");
        assert!((5..=6).contains(&count(&w, Kind::Swordsman)), "{}", count(&w, Kind::Swordsman));
        // Losses are made up for.
        for u in w.units.iter_mut().filter(|u| u.kind == Kind::Infantry).take(4) {
            u.hp = 0.0;
        }
        run(&mut w, 0.1);
        assert!(count(&w, Kind::Infantry) <= 9);
        run(&mut w, 2.0);
        assert_eq!(count(&w, Kind::Infantry), 12);
        // New settings for one that's already there.
        w.place_cap = 15;
        assert!(!w.place(Kind::Barracks, 0, Vec2::new(300.0, 300.0), Vec2::X));
        run(&mut w, 8.0);
        assert_eq!(count(&w, Kind::Infantry), 15);
    }

    #[test]
    fn barracks_settings_take_any_number() {
        let recruits = |rate: f32, cap: u32, secs: f32| {
            let mut w = World::new();
            (w.place_rate, w.place_cap) = (rate, cap);
            w.place(Kind::Barracks, 0, Vec2::new(300.0, 300.0), Vec2::X);
            w.place(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
            w.spawn(Kind::Barracks, 1, Vec2::new(1000.0, 1000.0), Vec2::X);
            run(&mut w, secs);
            w.units.iter().filter(|u| u.kind == Kind::Infantry).count()
        };
        assert!((1950..=2100).contains(&recruits(1000.0, NONE, 2.0)), "{}", recruits(1000.0, NONE, 2.0));
        assert_eq!(recruits(1e9, 7000, 0.5), 7000);
        assert_eq!(recruits(f32::INFINITY, 300, 0.5), 300);
        assert_eq!(recruits(0.01, NONE, 20.0), 1);
        assert_eq!(recruits(0.0, NONE, 5.0), 0);
        assert_eq!(recruits(5.0, 0, 5.0), 0);
    }

    #[test]
    fn a_crowd_of_defenders_spreads_out_instead_of_piling_up() {
        let mut w = World::new();
        crate::scenarios::guards_test(&mut w);
        let flag = w.units[w.flags[0] as usize].pos;
        run(&mut w, 100.0);
        let guards: Vec<&Unit> = w.units.iter().filter(|u| u.flag != NONE).collect();
        assert!(guards.len() > 1500);
        let settled = guards.iter().filter(|u| u.pos.distance(u.slot) < 1.5 && u.vel.length() < 0.3).count();
        assert!(settled + 3 >= guards.len(), "{settled} of {} settled", guards.len());
        let swarm = guards.iter().filter(|u| u.pos.distance(flag) < 10.0).count();
        assert!(swarm < 40, "{swarm} on top of the flag");
        let close = |u: &&&Unit| guards.iter().filter(|o| o.pos.distance_squared(u.pos) < 1.0).count() > 1;
        let packed = guards.iter().filter(close).count();
        assert!(packed * 20 < guards.len(), "{packed} shoulder to shoulder");
    }

    #[test]
    fn formations_defending_the_same_flag_dont_stand_in_each_other() {
        let mut w = World::new();
        flag_at(&mut w, 0, 300.0, 300.0);
        flag_at(&mut w, 1, 900.0, 900.0);
        w.place_defend = true;
        for x in [380.0, 420.0, 460.0] {
            block_army(&mut w, Kind::Infantry, 0, Vec2::new(x, 290.0), Vec2::new(x + 20.0, 315.0), 6);
        }
        w.place_defend = false;
        run(&mut w, 60.0);
        let at: Vec<Vec2> = w.units.iter().filter(|u| u.kind == Kind::Infantry).map(|u| u.pos).collect();
        for (i, p) in at.iter().enumerate() {
            assert!(p.distance(Vec2::splat(300.0)) < 110.0, "{p}");
            assert!(at[..i].iter().all(|q| q.distance(*p) > 0.8), "{p}");
        }
    }
}
