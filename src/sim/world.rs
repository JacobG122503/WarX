//! The battle world: units, defenses, combat resolution.

use super::flow::{FlowFields, UNREACHABLE};
use super::fx::{Decal, Fx, PKind, Particle, Tracer, MAX_TRACERS};
use super::grid::{CollisionGrid, TargetGrid};
use super::kinds::Kind;
use super::walls::{blocks_move, Walls};
use super::{CELL, MAX_TEAMS, MAX_UNITS, NAV_W, NONE, TEAM_COLORS};
use glam::Vec2;
use rayon::prelude::*;
use std::time::Instant;

pub const F_LOS: u8 = 1;
pub const F_BREACH: u8 = 2;
pub const F_HEALING: u8 = 4;
pub const F_ENGAGED: u8 = 8;
pub const F_ERASED: u8 = 16;

#[derive(Clone, Copy, Default)]
pub struct Unit {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Unit facing vector.
    pub dir: Vec2,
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
}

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
        Kind::Medic => (0.95, 0.28),
    }
}

enum Ev {
    Fire { shooter: u32, target: u32 },
    Heal { target: u32, amount: f32 },
    Wall { cell: u32, dmg: f32, pos: Vec2 },
}

#[derive(Clone)]
pub struct Snapshot {
    units: Vec<Unit>,
    walls: Walls,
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
    pub time: f32,
    pub tick: u64,
    flow_timer: f32,
    flow_walls_version: u64,
    rng: fastrand::Rng,
    remap: Vec<u32>,
    pub kills: [u32; MAX_TEAMS],
    pub losses: [u32; MAX_TEAMS],
    pub counts: [[u32; 5]; MAX_TEAMS],
    pub present: u8,
    pub centroids: [Option<Vec2>; MAX_TEAMS],
    pub last_step_ms: f32,
}

struct Ctx<'a> {
    units: &'a [Unit],
    walls: &'a Walls,
    cgrid: &'a CollisionGrid,
    tgrid: &'a TargetGrid,
    flow: &'a FlowFields,
    dt: f32,
    present: u8,
    centroids: &'a [Option<Vec2>; MAX_TEAMS],
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        Self {
            units: Vec::new(),
            next: Vec::new(),
            walls: Walls::new(),
            cgrid: CollisionGrid::new(),
            tgrid: TargetGrid::new(),
            flow: FlowFields::new(),
            fx: Fx::default(),
            tracers: Vec::new(),
            time: 0.0,
            tick: 0,
            flow_timer: 0.0,
            flow_walls_version: 0,
            rng: fastrand::Rng::with_seed(0x5EED),
            remap: Vec::new(),
            kills: [0; MAX_TEAMS],
            losses: [0; MAX_TEAMS],
            counts: [[0; 5]; MAX_TEAMS],
            present: 0,
            centroids: [None; MAX_TEAMS],
            last_step_ms: 0.0,
        }
    }

    // ------------------------------------------------------------------ editing

    pub fn spawn(&mut self, kind: Kind, team: u8, pos: Vec2, facing: Vec2) -> bool {
        if self.units.len() >= MAX_UNITS || team as usize >= MAX_TEAMS {
            return false;
        }
        let s = kind.stats();
        let lim = s.radius;
        if pos.x < lim || pos.y < lim || pos.x > super::MAP_SIZE - lim || pos.y > super::MAP_SIZE - lim {
            return false;
        }
        if blocks_move(self.walls.at(pos)) {
            return false;
        }
        let dir = facing.try_normalize().unwrap_or(Vec2::X);
        self.units.push(Unit {
            pos,
            vel: Vec2::ZERO,
            dir,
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
        });
        true
    }

    /// Remove units and defenses inside a circle.
    pub fn erase(&mut self, center: Vec2, radius: f32, units: bool, walls: bool) {
        if walls {
            self.walls.paint(center, radius, super::Tile::Empty);
        }
        if units {
            let r2 = radius * radius;
            let mut any = false;
            for u in &mut self.units {
                if u.pos.distance_squared(center) <= r2 {
                    u.hp = 0.0;
                    u.flags |= F_ERASED;
                    any = true;
                }
            }
            if any {
                self.compact();
            }
        }
    }

    pub fn clear_all(&mut self) {
        self.units.clear();
        self.walls.clear();
        self.reset_battle_state();
    }

    fn reset_battle_state(&mut self) {
        self.tracers.clear();
        self.fx.clear();
        self.kills = [0; MAX_TEAMS];
        self.losses = [0; MAX_TEAMS];
        self.time = 0.0;
        self.tick = 0;
        self.flow_timer = 0.0;
        self.recount();
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot { units: self.units.clone(), walls: self.walls.clone() }
    }

    pub fn restore(&mut self, s: &Snapshot) {
        let v = self.walls.version;
        self.units = s.units.clone();
        self.walls = s.walls.clone();
        self.walls.version = v + 1;
        self.reset_battle_state();
    }

    pub fn recount(&mut self) {
        self.counts = [[0; 5]; MAX_TEAMS];
        let mut sums = [Vec2::ZERO; MAX_TEAMS];
        for u in &self.units {
            self.counts[u.team as usize][u.kind as usize] += 1;
            sums[u.team as usize] += u.pos;
        }
        self.present = 0;
        for t in 0..MAX_TEAMS {
            let n: u32 = self.counts[t].iter().sum();
            if n > 0 {
                self.present |= 1 << t;
                self.centroids[t] = Some(sums[t] / n as f32);
            } else {
                self.centroids[t] = None;
            }
        }
    }

    pub fn team_total(&self, t: usize) -> u32 {
        self.counts[t].iter().sum()
    }

    // ------------------------------------------------------------------ simulation

    pub fn step(&mut self, dt: f32) {
        let t0 = Instant::now();
        self.tick += 1;
        self.time += dt;
        self.recount();
        self.cgrid.build(&self.units);
        self.tgrid.build(&self.units);

        self.flow_timer -= dt;
        let walls_changed = self.walls.version != self.flow_walls_version;
        if self.flow_timer <= 0.0 || (walls_changed && self.flow_timer < 0.25) {
            self.flow.compute(&self.walls, &self.cgrid.occ, self.present);
            self.flow_timer = 0.35;
            self.flow_walls_version = self.walls.version;
        }

        // Think + move, in parallel. Each unit writes only its own next state
        // and emits events that are applied serially afterwards.
        let n = self.units.len();
        self.next.resize(n, Unit::default());
        let events: Vec<Vec<Ev>> = {
            let ctx = Ctx {
                units: &self.units,
                walls: &self.walls,
                cgrid: &self.cgrid,
                tgrid: &self.tgrid,
                flow: &self.flow,
                dt,
                present: self.present,
                centroids: &self.centroids,
            };
            const CHUNK: usize = 512;
            self.next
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
                .collect()
        };
        std::mem::swap(&mut self.units, &mut self.next);

        for evs in events {
            for e in evs {
                self.apply(e);
            }
        }

        self.update_tracers(dt);
        self.fx.update(dt);
        self.process_deaths();
        self.last_step_ms = t0.elapsed().as_secs_f32() * 1000.0;
    }

    fn apply(&mut self, e: Ev) {
        match e {
            Ev::Fire { shooter, target } => self.fire(shooter as usize, target as usize),
            Ev::Heal { target, amount } => {
                let r = self.rng.f32();
                let u = &mut self.units[target as usize];
                let max = u.kind.stats().hp;
                if u.hp > 0.0 {
                    u.hp = (u.hp + amount).min(max);
                    let p = u.pos;
                    if r < 0.05 {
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
                    let cx = (cell as usize % NAV_W) as f32;
                    let cy = (cell as usize / NAV_W) as f32;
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


    fn fire(&mut self, s: usize, t: usize) {
        let su = self.units[s];
        let tu = self.units[t];
        if tu.hp <= 0.0 {
            return;
        }
        let st = su.kind.stats();
        let ts = tu.kind.stats();
        let delta = tu.pos - su.pos;
        let d = delta.length().max(1e-3);
        let dir = delta / d;

        if st.melee {
            if self.rng.f32() < st.accuracy {
                let dmg = st.damage * (1.0 - ts.armor * 0.5) * rr(&mut self.rng, 0.8, 1.2);
                self.damage_unit(t, dmg, su.team, dir);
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
        if tu.vel.length_squared() > 1.0 {
            p *= 0.8;
        }
        let cover = self.walls.cover(tu.pos, dir);
        let cover_mult = if cover.is_some() { 0.45 } else { 1.0 };
        let roll = self.rng.f32();
        let (fwd, right) = muzzle_offset(su.kind);
        let muzzle = su.pos + su.dir * fwd * st.radius + su.right() * right * st.radius;

        let (to, target, dmg, wall) = if roll < p * cover_mult {
            let dmg = st.damage * (1.0 - ts.armor) * rr(&mut self.rng, 0.85, 1.15);
            let jitter = Vec2::new(rr(&mut self.rng, -0.2, 0.2), rr(&mut self.rng, -0.2, 0.2));
            (tu.pos + jitter, t as u32, dmg, NONE)
        } else if let (Some(c), true) = (cover, roll < p) {
            let cx = (c % NAV_W) as f32;
            let cy = (c / NAV_W) as f32;
            let center = Vec2::new((cx + 0.5) * CELL, (cy + 0.5) * CELL);
            let to = center + Vec2::new(rr(&mut self.rng, -0.6, 0.6), rr(&mut self.rng, -0.6, 0.6));
            (to, NONE, st.damage * 0.5, c as u32)
        } else {
            let side = Vec2::new(-dir.y, dir.x) * rr(&mut self.rng, -2.5, 2.5);
            let over = dir * rr(&mut self.rng, 0.5, 9.0);
            (tu.pos + side + over, NONE, 0.0, NONE)
        };

        let (width, color, len) = match su.kind {
            Kind::Sniper => (0.10, [4.2, 3.2, 1.9], 16.0),
            Kind::Heavy => (0.075, [2.8, 1.45, 0.5], 6.0),
            Kind::Medic => (0.05, [1.8, 1.5, 0.9], 4.0),
            _ => (0.06, [2.3, 1.7, 0.85], 5.0),
        };
        if self.tracers.len() < MAX_TRACERS {
            let dist = muzzle.distance(to);
            self.tracers.push(Tracer {
                from: muzzle,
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
            });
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

    fn damage_unit(&mut self, t: usize, dmg: f32, from_team: u8, dir: Vec2) {
        let pos;
        let killed;
        {
            let u = &mut self.units[t];
            if u.hp <= 0.0 {
                return;
            }
            u.hp -= dmg;
            u.hit = 1.0;
            pos = u.pos;
            killed = u.hp <= 0.0;
        }
        if killed {
            self.kills[from_team as usize] += 1;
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
                color: [0.42, 0.02, 0.02, 0.9],
                kind: PKind::Blood,
            });
        }
        if self.rng.f32() < 0.28 {
            let off = dir * rr(&mut self.rng, 0.3, 1.3);
            self.fx.decal(Decal {
                pos: pos + off,
                size: rr(&mut self.rng, 0.4, 0.9),
                rot: self.rng.f32() * 6.28,
                color: [0.30, 0.015, 0.015, 0.75],
                kind: 0,
                seed: self.rng.f32(),
            });
        }
    }

    fn update_tracers(&mut self, dt: f32) {
        let mut trs = std::mem::take(&mut self.tracers);
        let mut i = 0;
        while i < trs.len() {
            trs[i].t += dt;
            if trs[i].t >= trs[i].dur {
                let tr = trs.swap_remove(i);
                let dir = (tr.to - tr.from).normalize_or_zero();
                if tr.target != NONE {
                    let t = tr.target as usize;
                    if t < self.units.len() && self.units[t].hp > 0.0 {
                        self.damage_unit(t, tr.dmg, tr.team, dir);
                    }
                } else if tr.wall != NONE {
                    self.apply(Ev::Wall { cell: tr.wall, dmg: tr.dmg, pos: tr.to });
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
            } else {
                i += 1;
            }
        }
        self.tracers = trs;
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
            self.losses[u.team as usize] += 1;
            let tc = TEAM_COLORS[u.team as usize];
            let s = u.kind.stats();
            self.fx.decal(Decal {
                pos: u.pos,
                size: rr(&mut self.rng, 1.4, 2.4),
                rot: self.rng.f32() * 6.28,
                color: [0.28, 0.015, 0.015, 0.8],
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
        });
        for tr in &mut self.tracers {
            if tr.target != NONE {
                tr.target = remap.get(tr.target as usize).copied().unwrap_or(NONE);
            }
        }
    }
}

#[inline]
fn rr(rng: &mut fastrand::Rng, a: f32, b: f32) -> f32 {
    a + (b - a) * rng.f32()
}

/// One unit's decision + movement for this tick. Pure function of the
/// previous world state.
fn think(i: usize, c: &Ctx, ev: &mut Vec<Ev>) -> Unit {
    let u = &c.units[i];
    let mut n = *u;
    let s = u.kind.stats();
    let dt = c.dt;
    let team = u.team as usize;
    let enemies = c.present & !(1u8 << team);
    let is_medic = u.kind == Kind::Medic;

    n.cooldown -= dt;
    n.retarget -= dt;
    n.flash = (n.flash - dt * 7.0).max(0.0);
    n.hit = (n.hit - dt * 5.0).max(0.0);
    n.flags &= !(F_ENGAGED | F_HEALING | F_BREACH);

    // ---- validate current target
    let mut tgt = n.target;
    if tgt != NONE {
        let ok = (tgt as usize) < c.units.len() && {
            let tu = &c.units[tgt as usize];
            tu.hp > 0.0
                && if tu.team == u.team {
                    is_medic && tgt as usize != i && tu.hp < tu.kind.stats().hp
                } else {
                    true
                }
        };
        if !ok {
            tgt = NONE;
        }
    }

    // ---- periodic target acquisition
    if n.retarget <= 0.0 {
        n.retarget = 0.22 + (u.seed % 64) as f32 * 0.0025;
        let mut found = NONE;
        if is_medic {
            let (j, _) = c.tgrid.nearest(c.units, u.pos, 24.0, 1 << team, true, |j, _| {
                let o = &c.units[j as usize];
                j as usize != i && o.hp < o.kind.stats().hp * 0.97
            });
            found = j;
        }
        if found == NONE && enemies != 0 {
            let need_los = !s.melee;
            let mut checks = 0;
            let (j, _) = c.tgrid.nearest(c.units, u.pos, s.acquire, enemies, false, |j, d2| {
                if !need_los || d2 < 9.0 {
                    return true;
                }
                if checks >= 5 {
                    return false;
                }
                checks += 1;
                c.walls.los(u.pos, c.units[j as usize].pos)
            });
            found = j;
            if j != NONE {
                let los = !s.melee || c.walls.los(u.pos, c.units[j as usize].pos);
                if los {
                    n.flags |= F_LOS;
                } else {
                    n.flags &= !F_LOS;
                }
            }
        }
        tgt = found;
    }
    n.target = tgt;

    // ---- decide desired velocity
    let mut desired = Vec2::ZERO;
    let mut face: Option<Vec2> = None;
    let mut fire_at = NONE;
    let fd = c.flow.dist_at(team, u.pos);

    if tgt != NONE {
        let tu = &c.units[tgt as usize];
        let delta = tu.pos - u.pos;
        let d = delta.length().max(1e-4);
        let dirv = delta / d;
        if tu.team == u.team {
            // Medic tending a wounded ally.
            let reach = 1.0 + s.radius + tu.kind.stats().radius;
            if d <= reach {
                face = Some(dirv);
                n.flags |= F_HEALING;
                n.flash = 1.0;
                ev.push(Ev::Heal { target: tgt, amount: s.heal * dt });
            } else {
                desired = dirv * s.speed;
            }
        } else {
            let reach = s.range + s.radius + tu.kind.stats().radius;
            let can_hit = d <= reach && (s.melee || n.flags & F_LOS != 0);
            if can_hit {
                face = Some(dirv);
                n.flags |= F_ENGAGED;
                if s.melee {
                    desired = dirv * 0.8;
                }
                fire_at = tgt;
            } else if is_medic {
                // Medics don't chase; hold behind the line.
                if fd != UNREACHABLE && fd > 26 {
                    if let Some(dir) = c.flow.dir(team, u.pos, c.walls) {
                        desired = dir * s.speed;
                    }
                }
            } else {
                let dir = if n.flags & F_LOS != 0 || d < 4.0 {
                    dirv
                } else {
                    c.flow.dir(team, u.pos, c.walls).unwrap_or(dirv)
                };
                desired = dir * s.speed;
                if fd == UNREACHABLE {
                    n.flags |= F_BREACH;
                }
            }
        }
    } else if enemies != 0 {
        if fd == UNREACHABLE {
            // No route at all: head for the closest enemy army and breach walls.
            let mut best: Option<Vec2> = None;
            let mut bd = f32::MAX;
            for t in 0..MAX_TEAMS {
                if enemies & (1 << t) != 0 {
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
                desired = (cp - u.pos).normalize_or_zero() * s.speed;
                n.flags |= F_BREACH;
            }
        } else if !(is_medic && fd <= 26) {
            if let Some(dir) = c.flow.dir(team, u.pos, c.walls) {
                desired = dir * s.speed;
            }
        }
    }

    // ---- integrate velocity
    let mult = if c.walls.at(u.pos) == 3 { 0.35 } else { 1.0 };
    let a = 1.0 - (-dt * 9.0).exp();
    n.vel = n.vel.lerp(desired * mult, a);
    let mut p = u.pos + n.vel * dt;

    // ---- separation from neighbours (allies and enemies)
    let (cx, cy) = Walls::cell_of(u.pos);
    let mut push = Vec2::ZERO;
    let mut checked = 0;
    let r2i = s.radius * s.radius;
    'outer: for yy in (cy - 1)..=(cy + 1) {
        for xx in (cx - 1)..=(cx + 1) {
            if !Walls::in_bounds(xx, yy) {
                continue;
            }
            for &j in c.cgrid.cell(yy as usize * NAV_W + xx as usize) {
                if j as usize == i {
                    continue;
                }
                let o = &c.units[j as usize];
                let or = o.kind.stats().radius;
                let min = s.radius + or;
                let dv = u.pos - o.pos;
                let d2 = dv.length_squared();
                if d2 < min * min {
                    let w = (or * or) / (r2i + or * or) * 2.0;
                    if d2 > 1e-10 {
                        let l = d2.sqrt();
                        push += dv / l * (min - l) * w;
                    } else {
                        let a = (i as f32) * 2.399;
                        push += Vec2::new(a.cos(), a.sin()) * 0.05;
                    }
                }
                checked += 1;
                if checked > 48 {
                    break 'outer;
                }
            }
        }
    }
    p += push * 0.45;

    // ---- walls
    let (p2, hit) = c.walls.collide(p, s.radius);
    p = p2;
    if let Some(cell) = hit {
        if n.flags & F_BREACH != 0 && n.cooldown <= 0.0 {
            let cxw = (cell % NAV_W) as f32;
            let cyw = (cell / NAV_W) as f32;
            let center = Vec2::new((cxw + 0.5) * CELL, (cyw + 0.5) * CELL);
            ev.push(Ev::Wall { cell: cell as u32, dmg: s.wall_damage, pos: (center + p) * 0.5 });
            n.cooldown = 0.9;
            n.flash = 1.0;
            face = Some((center - p).normalize_or_zero());
        }
    }
    n.pos = p;

    // ---- facing
    let want = face.or_else(|| {
        if n.vel.length_squared() > 0.25 {
            Some(n.vel.normalize())
        } else {
            None
        }
    });
    if let Some(w) = want {
        if w != Vec2::ZERO {
            let turn = 1.0 - (-dt * 12.0).exp();
            n.dir = n.dir.lerp(w, turn).try_normalize().unwrap_or(w);
        }
    }

    // ---- shoot
    if fire_at != NONE && n.cooldown <= 0.0 {
        let tdir = (c.units[fire_at as usize].pos - u.pos).normalize_or_zero();
        if n.dir.dot(tdir) > 0.75 {
            ev.push(Ev::Fire { shooter: i as u32, target: fire_at });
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
