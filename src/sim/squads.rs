//! Marching blocks: troops placed as a formation keep their places in it.
//!
//! Every block has an anchor that walks the battlefield and each member steers
//! for its own slot relative to the anchor. Blocks from one placement march as
//! one army; a block breaks up only once it charges, is overrun, has lost most
//! of its troops, has to storm a gap it can't fit through, or is kept out of a
//! fight by the blocks in front. A block that is being shot never stands and
//! waits: whatever it was waiting for, it goes in.

use super::flow::{FlowFields, TO_SIGHT, UNREACHABLE};
use super::grid::TargetGrid;
use super::kinds::Kind;
use super::walls::{blocks_move, Walls};
use super::world::command::{bend, block_pace, Brain, Command, BLOCK_BREAKS, RESERVE_BACK, STAND_OFF, UNDER_FIRE};
use super::world::{nearest_enemy_army, Unit, F_CONTACT, F_ENGAGED, F_HEALING, F_HOLD};
use super::{MAX_TEAMS, NONE};
use glam::Vec2;
use rayon::prelude::*;
use std::collections::HashMap;

/// Anchors walk a bit below full speed so troops can catch up with their slots.
const PACE: f32 = 0.85;
/// A member further from its slot than this is on its own.
pub const STRAGGLE: f32 = 40.0;
/// A block that has lost all but this share of its troops falls apart.
const MIN_STRENGTH: f32 = 0.3;
/// Medic blocks fan out to work this close to the enemy, in meters of walking.
const MEDIC_FAN_OUT: f32 = 55.0;
/// How close blocks of an army come to the one in front before they wait.
const QUEUE_GAP: f32 = 2.0;
/// How long a block goes on making room for one behind it, s.
const MAKING_ROOM: f32 = 3.0;
/// How long a marching block takes to come round to a new way, about, s.
const STEADY: f32 = 1.5;
/// Seconds a block stands behind another that is busy fighting before its
/// troops go and join in on their own.
const PATIENCE: f32 = 2.5;
/// With enemies less than this far beyond weapon range, a block storms a gap
/// too narrow for it instead of threading through and forming up again.
const STORM: f32 = 45.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Squad {
    pub kind: Kind,
    pub team: u8,
    /// Blocks placed together share a group and march in step.
    pub group: u32,
    /// Anchor: the center of the block's slots.
    pub pos: Vec2,
    pub vel: Vec2,
    pub facing: Vec2,
    /// The way it marches, steadied: the way to the enemy close by swings
    /// from side to side as it goes.
    pub heading: Vec2,
    /// Where the anchor belongs relative to the rest of its group.
    pub station: Vec2,
    /// Half the block's width and height.
    pub half: Vec2,
    pub spacing: f32,
    /// Troops at the start of the battle, and now.
    pub full: u32,
    pub count: u32,
    /// Walking distance from the anchor to the enemy.
    pub fd: u16,
    /// Enemy teams anyone in the block knows the whereabouts of, and the flow
    /// field that leads to them.
    pub known: u8,
    pub way: Option<usize>,
    /// Any of its troops firing or fighting.
    pub engaged: bool,
    /// Halted to fire (or to hold cover).
    pub halted: bool,
    /// A block behind is waiting for this one to make room; and seconds
    /// it goes on making room after.
    pub pressed: bool,
    pub making_room: f32,
    /// Seconds spent behind a block that is fighting.
    pub stalled: f32,
    pub broken: bool,
    /// How scared its troops are, on the whole; and whether that is what
    /// broke it.
    pub fear: f32,
    pub routed: bool,
    /// Kept back in its army's reserve.
    pub reserve: bool,
    /// Seconds it still counts as under fire: since any of its troops was
    /// last hit, counting down from `UNDER_FIRE`.
    pub fire: f32,
}

/// How near an enemy gets before the troops go for them.
pub fn contact_range(kind: Kind) -> f32 {
    let s = kind.stats();
    s.radius
        + match kind {
            Kind::Bomber => 22.0,
            Kind::Shardbearer => 18.0,
            _ if s.melee => 14.0,
            _ => 2.5,
        }
}

/// Can a troop walk straight from `a` to `b`? (Samples every meter.)
pub fn walkable(walls: &Walls, a: Vec2, b: Vec2) -> bool {
    let n = a.distance(b).ceil().max(1.0) as i32;
    (1..=n).all(|i| !blocks_move(walls.at(a.lerp(b, i as f32 / n as f32))))
}

#[derive(Clone, Copy, Default)]
struct Tally {
    count: u32,
    contact: u32,
    engaged: u32,
    healing: u32,
    holding: u32,
    in_place: u32,
    hit: u32,
    fear: f32,
    known: u8,
    /// Someone in it has heard where scouts saw the enemy.
    heard: bool,
}

impl Tally {
    fn add(&mut self, o: &Tally) {
        self.count += o.count;
        self.contact += o.contact;
        self.engaged += o.engaged;
        self.healing += o.healing;
        self.holding += o.holding;
        self.in_place += o.in_place;
        self.hit += o.hit;
        self.fear += o.fear;
        self.known |= o.known;
        self.heard |= o.heard;
    }
}

#[derive(Default)]
struct Group {
    dir: Vec2,
    center: Vec2,
    marching: u32,
    total: u32,
    broken: u32,
    engaged: bool,
}

pub struct Field<'a> {
    pub units: &'a [Unit],
    pub walls: &'a Walls,
    pub flow: &'a FlowFields,
    pub tgrid: &'a TargetGrid,
    pub centroids: &'a [Option<Vec2>; MAX_TEAMS],
    /// Per team: the enemies it marches on.
    pub foes: [u8; MAX_TEAMS],
    pub dt: f32,
    /// First tick of the battle: whoever is here now is full strength.
    pub muster: bool,
    /// Per team: the word from its scouts its troops must have heard to go
    /// where they saw the enemy (u16::MAX: nowhere to go).
    pub sight_from: [u16; MAX_TEAMS],
    /// Per team: while its army gathers, blocks this short a walk from the
    /// enemy wait for the rest (0: go on).
    pub hold: [u16; MAX_TEAMS],
    pub command: &'a [Command; MAX_TEAMS],
    pub brain: &'a Brain,
}

/// Block lookup by position, so a block only checks the ones near it.
struct Near {
    cell: f32,
    map: HashMap<(i32, i32), Vec<u32>>,
}

impl Near {
    fn new(squads: &[Squad]) -> Self {
        let widest = squads.iter().filter(|q| !q.broken).map(|q| q.half.max_element()).fold(0.0, f32::max);
        let mut near = Self { cell: widest * 2.0 + QUEUE_GAP, map: HashMap::new() };
        for (i, q) in squads.iter().enumerate() {
            if !q.broken {
                near.map.entry(near.key(q.pos)).or_default().push(i as u32);
            }
        }
        near
    }

    fn key(&self, p: Vec2) -> (i32, i32) {
        ((p.x / self.cell).floor() as i32, (p.y / self.cell).floor() as i32)
    }

    fn around(&self, p: Vec2) -> impl Iterator<Item = u32> + '_ {
        let (kx, ky) = self.key(p);
        (-1..=1)
            .flat_map(move |dy| (-1..=1).map(move |dx| (kx + dx, ky + dy)))
            .filter_map(|k| self.map.get(&k))
            .flatten()
            .copied()
    }
}

/// Move every block's anchor one tick.
pub fn update(squads: &mut Vec<Squad>, f: &Field) {
    if squads.iter().all(|q| q.broken) {
        return;
    }
    // Each block's members, counted a chunk of the army at a time.
    let tally = f
        .units
        .par_chunks(16384)
        .map(|units| {
            let mut tally = vec![Tally::default(); squads.len()];
            for u in units.iter().filter(|u| u.squad != NONE) {
                let q = &squads[u.squad as usize];
                let t = &mut tally[u.squad as usize];
                t.count += 1;
                t.fear += u.fear;
                t.known |= u.known();
                t.heard |= u.heard >= f.sight_from[u.team as usize];
                t.contact += (u.flags & F_CONTACT != 0) as u32;
                t.engaged += (u.flags & F_ENGAGED != 0) as u32;
                t.healing += (u.flags & F_HEALING != 0) as u32;
                t.holding += (u.flags & F_HOLD != 0) as u32;
                t.hit += (u.hit > 0.0) as u32;
                t.in_place += ((q.pos + u.slot).distance_squared(u.pos) < (q.spacing * 1.5).powi(2)) as u32;
            }
            tally
        })
        .reduce_with(|mut a, b| {
            for (a, b) in a.iter_mut().zip(&b) {
                a.add(b);
            }
            a
        })
        .unwrap_or_else(|| vec![Tally::default(); squads.len()]);

    let mut groups: HashMap<u32, Group> = HashMap::new();
    for (q, t) in squads.iter_mut().zip(&tally) {
        if f.muster {
            q.full = t.count;
        }
        q.count = t.count;
        let enemies = f.foes[q.team as usize];
        q.known = t.known & enemies;
        q.way = f.flow.way(q.team as usize, q.known, enemies, q.pos);
        // Knowing of no enemy: to where scouts last saw one, if they did.
        let sight = TO_SIGHT + q.team as usize;
        if q.way.is_none() && t.heard && f.flow.ready & (1 << sight) != 0 {
            q.way = Some(sight);
        }
        q.fd = f.flow.dist_at(q.way.unwrap_or(q.team as usize), q.pos);
        let n = t.count as f32;
        let s = q.kind.stats();
        q.fear = if t.count > 0 { t.fear / n } else { 0.0 };
        if !q.broken && q.fear >= BLOCK_BREAKS {
            (q.broken, q.routed) = (true, true);
        }
        if !q.broken {
            // Melee troops charge together; shooters only scatter when overrun.
            let limit = if s.melee { 0.1 } else { 0.25 };
            q.broken = t.count == 0
                || n < q.full as f32 * MIN_STRENGTH
                || t.contact as f32 >= (n * limit).max(1.0)
                || q.stalled > PATIENCE
                || (q.kind.breaks_walls() && goes_through(q, f) && at_wall(q, f))
                // Bombers go one by one to blow a way in.
                || (q.kind == Kind::Bomber && q.fd == UNREACHABLE && f.command[q.team as usize].siege)
                || (!q.halted && (q.fd as f32) < s.range + STORM && q.way.is_some_and(|w| narrow_ahead(q, w, f)))
                || (q.kind == Kind::Medic
                    && (t.healing as f32 > n * 0.2 || (q.way.is_some() && (q.fd as f32) < MEDIC_FAN_OUT)));
        }
        q.engaged = t.engaged > 0;
        q.fire = if t.hit > 0 { UNDER_FIRE } else { (q.fire - f.dt).max(0.0) };
        let engaged = t.engaged as f32;
        let firing = if q.halted { engaged > n * 0.25 } else { engaged >= n * 0.5 };
        // With more of the army waiting behind, close in so they can fire too.
        // For a while once pressed: the block behind stops waiting as soon
        // as this one moves, and it halted again, stop, go, stop, go.
        q.making_room = if q.pressed { MAKING_ROOM } else { (q.making_room - f.dt).max(0.0) };
        let make_room = q.making_room > 0.0 && q.fd != UNREACHABLE && q.fd as f32 > s.range * 0.35;
        q.halted = (firing && !make_room) || t.holding as f32 > n * 0.12;
        q.pressed = false;

        let g = groups.entry(q.group).or_default();
        g.total += 1;
        if q.broken {
            g.broken += (t.count > 0 || q.full > 0) as u32;
        } else if let Some(way) = q.way {
            g.engaged |= t.engaged > 0;
            g.marching += 1;
            g.center += q.pos - q.station;
            g.dir += f.flow.dir_on(way, q.pos, f.walls, q.vel).unwrap_or(Vec2::ZERO);
        }
    }
    for g in groups.values_mut() {
        let n = g.marching.max(1) as f32;
        g.center /= n;
        // Too split on where to go (enemies on several sides), or already in
        // the fight: every block finds its own way.
        let agree = g.dir.length() / n > 0.4;
        let fighting = g.engaged || g.broken * 4 >= g.total;
        g.dir = if agree && !fighting { g.dir.normalize_or_zero() } else { Vec2::ZERO };
    }

    let near = Near::new(squads);
    let moved: Vec<(Squad, u32)> = squads
        .par_iter()
        .enumerate()
        .map(|(i, q)| {
            if q.broken {
                return (*q, NONE);
            }
            march(i, q, &tally[i], &groups[&q.group], squads, &near, f)
        })
        .collect();
    let waiting: Vec<u32> = moved.iter().map(|m| m.1).filter(|w| *w != NONE).collect();
    squads.clear();
    squads.extend(moved.into_iter().map(|m| m.0));
    for w in waiting {
        squads[w as usize].pressed = true;
    }
}

/// Tanks (and Shardbearers) go through the wall in the way when there's no
/// way round, or it's a long one, or in a siege: the same as on their own.
/// (In a block, they used to drive all the way round to the gate.)
fn goes_through(q: &Squad, f: &Field) -> bool {
    use super::world::command::{BREACH_LOOK, LONG_WAY, LONG_WAY_MORE};
    if q.fd == UNREACHABLE {
        return true;
    }
    let Some(at) = nearest_enemy_army(f.centroids, q.known, q.pos) else { return false };
    let d = at.distance(q.pos);
    let dir = (at - q.pos) / d.max(1e-3);
    let siege = f.command[q.team as usize].siege && q.kind == Kind::Tank;
    (siege || q.fd as f32 > d * LONG_WAY + LONG_WAY_MORE) && !walkable(f.walls, q.pos, q.pos + dir * d.min(BREACH_LOOK))
}

/// Up against a wall between it and the enemy?
fn at_wall(q: &Squad, f: &Field) -> bool {
    nearest_enemy_army(f.centroids, q.known, q.pos)
        .and_then(|p| (p - q.pos).try_normalize())
        .is_some_and(|d| !clear_ahead(q, d, f.walls, 3.0))
}

/// Does the way to the enemy soon lead through a gap narrower than the block?
fn narrow_ahead(q: &Squad, way: usize, f: &Field) -> bool {
    let mut p = q.pos;
    let steps = ((q.half.max_element() + 8.0) / 2.0) as i32;
    for _ in 0..steps {
        let Some(dir) = f.flow.dir(way, p, f.walls) else { return false };
        p += dir * 2.0;
        let side = Vec2::new(-dir.y, dir.x);
        let half = side.abs().dot(q.half);
        let open = |s: Vec2| (1..=(half * 2.0) as i32).take_while(|k| !blocks_move(f.walls.at(p + s * *k as f32))).count() as f32;
        if open(side) + open(-side) < half * 1.6 {
            return true;
        }
    }
    false
}

/// One block's step. Also returns the block it is waiting behind, if any.
fn march(i: usize, q: &Squad, t: &Tally, g: &Group, squads: &[Squad], near: &Near, f: &Field) -> (Squad, u32) {
    let mut n = *q;
    let mut waiting = NONE;
    let toward = nearest_enemy_army(f.centroids, q.known, q.pos).and_then(|p| (p - q.pos).try_normalize());
    if let Some(d) = toward {
        n.facing = d;
    }

    let mut want = Vec2::ZERO;
    let hold = f.hold[q.team as usize];
    let cmd = &f.command[q.team as usize];
    // Shot at, with nobody to shoot back at: standing still only gets it
    // killed. A reserve under fire is in the fight.
    let shot_at = q.fire > 0.0 && !q.engaged;
    if shot_at {
        n.reserve = false;
    }
    // In reserve: this far behind the front, until sent in.
    let kept = n.reserve && cmd.reserve && q.fd != UNREACHABLE && q.fd < cmd.front.saturating_add(RESERVE_BACK);
    let gathering = (hold > 0 && q.fd < hold && !q.engaged && !shot_at) || kept;
    if let Some(way) = q.way.filter(|_| cmd.regroup && q.fd < hold) {
        // The army falls back to regroup: back the way it came.
        if let Some(d) = f.flow.dir(way, q.pos, f.walls) {
            want = -d * q.kind.stats().speed * PACE * block_pace(q);
        }
    } else if let Some(way) = q.way.filter(|_| !q.halted && !gathering && !support_waits(q, f)) {
        let speed = q.kind.stats().speed;
        // Slow down for troops that fell behind, but never stop for them.
        let in_place = t.in_place as f32 / t.count.max(1) as f32;
        let pace = speed * PACE * (0.35 + 0.65 * (in_place / 0.7).min(1.0)) * block_pace(q);
        let own = if q.kind.breaks_walls() && goes_through(q, f) {
            // Through walls: up to the one in the way, where it breaks up
            // to go through.
            toward.filter(|d| clear_ahead(q, *d, f.walls, 1.5))
        } else if q.fd == UNREACHABLE {
            // Walled off: it waits for a way in, back from the wall, and out
            // of the enemy's fire as far as it knows where that reaches.
            toward.and_then(|d| {
                // Its front rank, not just its middle, out of the fire.
                let reach = d.abs().dot(q.half);
                if f.brain.in_fire(q.pos + d * reach, q.team) || !clear_ahead(q, d, f.walls, STAND_OFF * 0.5) {
                    Some(-d)
                } else if f.brain.in_fire(q.pos + d * (reach + STAND_OFF), q.team) || !clear_ahead(q, d, f.walls, STAND_OFF) {
                    None
                } else {
                    Some(d)
                }
            })
        } else {
            // Keeping its place across the army's line.
            f.flow.dir_on(way, q.pos, f.walls, q.vel).map(|d| {
                // Only out in the open: going around a wall comes first.
                let bent = bend(&f.command[q.team as usize], q.pos, d, q.fd);
                let d = if bent == d || clear_ahead(q, bent, f.walls, 7.0) { bent } else { d };
                // Steadied, out in the open; round a wall, straight away.
                let h = (q.heading + (d - q.heading) * (1.0 - (-f.dt / STEADY).exp())).normalize_or(d);
                let steady = q.heading != Vec2::ZERO && h.dot(d) > 0.0 && clear_ahead(q, h, f.walls, 7.0);
                n.heading = if steady { h } else { d };
                n.heading
            })
        };
        if let Some(own) = own {
            let in_step = g.dir != Vec2::ZERO && own.dot(g.dir) > 0.5 && clear_ahead(q, g.dir, f.walls, 7.0);
            want = if in_step {
                // March with the rest of the army, easing back into line.
                let off = (g.center + q.station - q.pos) * 0.3;
                let along = off.dot(g.dir).clamp(-pace * 0.5, speed - pace);
                let side = (off - g.dir * off.dot(g.dir)).clamp_length_max(pace * 0.5);
                g.dir * (pace + along.min(speed * (1.0 - PACE))) + side
            } else {
                own * pace
            };
            // Wait behind our own blocks instead of marching into them. Only
            // ever for ones closer to the enemy, so no two wait on each other.
            let dir = want.normalize_or_zero();
            for j in near.around(q.pos) {
                let o = &squads[j as usize];
                if o.group != q.group || (o.fd, j as usize) >= (q.fd, i) {
                    continue;
                }
                let delta = o.pos - q.pos;
                let gap = (delta - dir * QUEUE_GAP).abs() - (o.half + q.half);
                if delta.dot(dir) > 0.0 && gap.max_element() < 0.0 {
                    let room = o.vel.dot(dir).max(0.0);
                    if room < want.length() * 0.5 {
                        waiting = j;
                    }
                    want = want.clamp_length_max(room);
                }
            }
        }
    }

    // Kept out of a fight, rather than just waiting its turn to march.
    let busy = waiting != NONE && {
        let o = &squads[waiting as usize];
        o.halted || o.engaged
    };
    n.stalled = if busy && t.engaged == 0 { q.stalled + f.dt } else { (q.stalled - f.dt).max(0.0) };

    // Wheel and stop smoothly.
    let rate = if want == Vec2::ZERO { 5.0 } else { 2.5 };
    n.vel = q.vel.lerp(want, 1.0 - (-f.dt * rate).exp());
    let (p, _) = f.walls.collide(q.pos, q.pos + n.vel * f.dt, 0.5);
    n.pos = p.clamp(Vec2::ZERO, Vec2::splat(f.walls.size()));
    (n, waiting)
}

/// Nothing solid across the block's whole width, up to `look` meters in front.
fn clear_ahead(q: &Squad, dir: Vec2, walls: &Walls, look: f32) -> bool {
    let side = Vec2::new(-dir.y, dir.x);
    let reach = dir.abs().dot(q.half) + look;
    let wide = side.abs().dot(q.half) + 0.5;
    let rows = wide.ceil() as i32;
    (-rows..=rows).all(|k| {
        let from = q.pos + side * (wide * k as f32 / rows as f32);
        walkable(walls, from, from + dir * reach)
    })
}

/// Medics and engineers stay behind the fighters around them.
fn support_waits(q: &Squad, f: &Field) -> bool {
    if !matches!(q.kind, Kind::Medic | Kind::Engineer) || q.fd == UNREACHABLE {
        return false;
    }
    let depth = q.half.max_element();
    if (q.fd as f32) < 26.0 + depth {
        return true;
    }
    let (j, _) = f.tgrid.best_by(
        f.units,
        q.pos,
        40.0 + depth,
        1 << q.team,
        false,
        |j, d2| {
            let o = &f.units[j as usize];
            (d2.sqrt() + f.flow.dist_at(q.team as usize, o.pos) as f32).powi(2)
        },
        |j, _| f.units[j as usize].kind.is_fighter(),
    );
    j != NONE && (q.fd as f32) < f.flow.dist_at(q.team as usize, f.units[j as usize].pos) as f32 + depth + 4.0
}
