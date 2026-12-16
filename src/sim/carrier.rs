//! Troop carriers. One holds up to `HOLDS` troops, whoever drives among them,
//! and always belongs to a team. Filled before the battle, or on the field by
//! troops with a long way to go, it drives them up to the enemy and lets
//! everyone out. Then it stays where it is, empty: theirs to use again, or the
//! enemy's to take by getting in.

use super::*;

/// The most a carrier holds, whoever drives included.
pub const HOLDS: u32 = 10;

/// Letting its troops out.
pub const TASK_UNLOAD: u8 = 12;
/// On its way to the enemy.
pub const TASK_DRIVE: u8 = 13;

/// It stops to let them out once an enemy it can see is this close, or the
/// walk to the nearest is this short, m...
const DROP_SIGHT: f32 = 40.0;
const DROP_WALK: u16 = 50;
/// ...or it would come within this much of the reach of the enemy's guns
/// (the longest of them it knows of, snipers aside), m...
const OUT_OF_REACH: f32 = 15.0;
/// ...or it's this close behind the front of its own army, m of walking...
const BEHIND_FRONT: u16 = 20;
/// ...or it's under fire, or this badly hit (share of its health left)...
const BAIL: f32 = 0.5;
/// ...or held up this long on the way, s.
const STUCK: f32 = 3.0;
/// Seconds to let everyone out, however many, and the slowest they come out.
const UNLOAD_TIME: f32 = 2.0;
const UNLOAD_GAP: f32 = 0.15;

/// Troops get in when the walk to the enemy is at least this long, m, and a
/// carrier is this close; and, in an army, when it's this much longer than
/// the walk from where the carrier would let them out, behind its front.
const FAR: u16 = 150;
const GATHER: f32 = 50.0;
const RIDE_GAIN: u16 = 60;
/// Once it has let everyone out, it takes nobody for this long, s: those it
/// brought don't climb back in.
const REST: f32 = 45.0;
/// Filled on the field, it sets off once nobody else is on the way, this long
/// after the last got in, s; or this long after, whoever is still coming.
const LINGER: f32 = 1.0;
const WAIT: f32 = 20.0;
/// Steps between looks for troops to take.
const LOOK_EVERY: u64 = 15;

/// A troop inside a carrier that got in on the field, as it was.
#[derive(Clone, Copy)]
pub struct Rider {
    /// The carrier (a unit index).
    pub carrier: u32,
    pub unit: Unit,
}

impl Unit {
    /// Carriers: troops put in before the battle still inside.
    #[inline]
    pub fn packed(&self) -> u32 {
        if self.garrison != EMPTY_GARRISON { self.cap } else { 0 }
    }

    /// Carriers: everyone inside.
    #[inline]
    pub fn load(&self) -> u32 {
        self.packed() + self.aboard as u32
    }

    /// A carrier with nobody in it: nobody's target, and anybody's to take.
    #[inline]
    pub fn empty_carrier(&self) -> bool {
        self.kind == Kind::Carrier && self.load() == 0
    }
}

/// Can a troop of `team` still get into `o`? Only into one that's waiting,
/// with room, and not packed before the battle; its own side's only if it's
/// fit to drive and not resting, an enemy's only if empty.
fn open_to(o: &Unit, team: u8) -> bool {
    o.kind == Kind::Carrier
        && o.hp > 0.0
        && o.task == TASK_NONE
        && o.packed() == 0
        && o.load() < HOLDS
        && if o.team == team { o.idle <= 0.0 && o.hp >= o.kind.stats().hp * BAIL } else { o.aboard == 0 }
}

pub(super) fn think(i: usize, c: &Ctx, ev: &mut Vec<Ev>) -> Unit {
    let u = &c.units[i];
    let mut n = *u;
    let s = u.kind.stats();
    let dt = c.dt;
    let team = u.team as usize;
    n.hit = (n.hit - dt * 5.0).max(0.0);
    n.flash = (n.flash - dt * 7.0).max(0.0);
    n.alert = (n.alert - dt * 1.2).max(0.0);
    n.squad = NONE;
    n.target = NONE;
    n.retarget -= dt;
    // (`idle`: seconds still resting.)
    n.idle = (n.idle - dt).max(0.0);
    let foes = c.foes[team];
    let load = u.load();
    if n.retarget <= 0.0 && load > 0 {
        n.retarget = 0.25;
        hear(i, c, &mut n);
        if foes & !n.known() != 0 {
            let (j, _) = c.tgrid.nearest(c.units, u.pos, s.acquire, foes & !n.known(), false, |j, _| c.walls.los(u.pos, c.units[j as usize].pos));
            if j != NONE {
                learn(&mut n, 1 << c.units[j as usize].team);
            }
        }
    }
    let mut desired = Vec2::ZERO;
    match n.task {
        TASK_UNLOAD if load > 0 => {
            n.special += dt * n.rate;
            let out = n.special.floor();
            if out >= 1.0 {
                n.special -= out;
                ev.push(Ev::Unload { carrier: i as u32, count: out as u32 });
            }
        }
        TASK_DRIVE if load > 0 && foes != 0 => desired = drive(c, u, &mut n),
        // Everyone's out, or there's nobody left to fight: it stays here.
        TASK_UNLOAD | TASK_DRIVE => (n.task, n.rate, n.special, n.idle) = (TASK_NONE, 0.0, 0.0, REST),
        _ if load > 0 && foes != 0 => {
            // Packed before the battle: off at once. Filled on the field: once
            // everyone on the way is in. `special` counts from the last one in.
            n.special += dt;
            let coming = u.task_cell;
            if u.aboard == 0 || load >= HOLDS || (coming == 0 && n.special > LINGER) || n.special > WAIT {
                (n.task, n.rate) = (TASK_DRIVE, 0.0);
            }
        }
        _ => n.special += dt,
    }
    let desired = trucks::steer(&mut n, desired, dt);
    travel(i, c, &mut n, desired, false, ev);
    n.dir = trucks::hull_dir(&n);
    n
}

/// On its way: toward the enemy it knows of, or where a scout saw them, until
/// it's time to let everyone out.
fn drive(c: &Ctx, u: &Unit, n: &mut Unit) -> Vec2 {
    let s = u.kind.stats();
    let team = u.team as usize;
    let foes = c.foes[team];
    let known = n.known() & foes;
    let toward = c.flow.way(team, known, foes, u.pos);
    let way = toward.or_else(|| sight_way(c, u, known));
    let fd = way.map_or(UNREACHABLE, |w| c.flow.dist_at(w, u.pos));
    let seen = known != 0 && {
        let (j, _) = c.tgrid.nearest(c.units, u.pos, DROP_SIGHT, known, false, |j, _| c.walls.los(u.pos, c.units[j as usize].pos));
        j != NONE
    };
    let near = match toward {
        Some(_) => fd <= DROP_WALK,
        // At the spot a scout saw them: let them look around from here.
        None => fd <= 12,
    };
    // Never within reach of the enemy's guns, nor out in front of its own army.
    let reach = (0..MAX_TEAMS).filter(|e| known & (1 << e) != 0).map(|e| c.brain.reach[e]).fold(0.0, f32::max) + OUT_OF_REACH;
    let in_reach = known != 0 && c.tgrid.nearest(c.units, u.pos, reach, known, false, |_, _| true).0 != NONE;
    let cmd = &c.command()[team];
    let own = c.flow.dist_at(team, u.pos);
    let at_front = toward.is_some() && cmd.led && own != UNREACHABLE && own <= cmd.front.saturating_add(BEHIND_FRONT);
    let hurt = u.hit > 0.0 || u.hp < s.hp * BAIL;
    if seen || hurt || in_reach || at_front || (way.is_some() && (near || fd == UNREACHABLE)) || n.rate > STUCK {
        n.task = TASK_UNLOAD;
        n.rate = (u.load() as f32 / UNLOAD_TIME).max(1.0 / UNLOAD_GAP);
        n.special = 1.0;
        return Vec2::ZERO;
    }
    let Some(dir) = way.and_then(|w| c.flow.dir(w, u.pos, c.walls)) else { return Vec2::ZERO };
    // Not ahead of the army while it gathers.
    if waits(c, u, fd) {
        n.rate = 0.0;
        return Vec2::ZERO;
    }
    // Going nowhere?
    n.rate = if u.vel.length() < 1.0 { n.rate + c.dt } else { 0.0 };
    dir * s.speed
}

/// A troop on its way to get into a carrier: where it walks, or None once
/// that's off (it has someone to fight, or the carrier left or filled up).
pub(super) fn to_ride(i: usize, c: &Ctx, n: &mut Unit, tgt: u32, ev: &mut Vec<Ev>) -> Option<Vec2> {
    let u = &c.units[i];
    let k = u.ride as usize;
    let Some(o) = c.units.get(k).filter(|o| tgt == NONE && open_to(o, u.team)) else {
        n.ride = NONE;
        return None;
    };
    let to = o.pos - u.pos;
    let reach = o.kind.stats().radius + u.kind.stats().radius + 1.0;
    if to.length_squared() < reach * reach {
        ev.push(Ev::Board { carrier: k as u32, troop: i as u32 });
        return Some(Vec2::ZERO);
    }
    Some(to.normalize_or_zero() * u.kind.stats().speed)
}

/// Out of the nearest side of a carrier, its back first.
fn doors(u: &Unit) -> [Vec2; 4] {
    let back = -trucks::hull_dir(u);
    let side = back.perp();
    [back, side, -side, -back]
}

impl World {
    /// Who's inside carrier `c`, by type, most first.
    pub fn carrier_contents(&self, c: usize) -> Vec<(Kind, u32)> {
        let mut by: Vec<(Kind, u32)> = Vec::new();
        let mut add = |k: Kind, n: u32| match by.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 += n,
            None => by.push((k, n)),
        };
        let Some(u) = self.units.get(c).filter(|u| u.kind == Kind::Carrier) else { return by };
        if let Some(k) = Kind::from_u8(u.garrison).filter(|_| u.cap > 0) {
            add(k, u.cap);
        }
        for r in self.riders.iter().filter(|r| r.carrier == c as u32) {
            add(r.unit.kind, 1);
        }
        by.sort_by(|a, b| b.1.cmp(&a.1));
        by
    }

    /// Troops with a long way to go to the enemy and a carrier close by that
    /// they can still get into set off for it, as many as it has room for,
    /// nearest first.
    pub(super) fn find_rides(&mut self) {
        if self.carriers.is_empty() || self.tick % LOOK_EVERY != 0 {
            return;
        }
        // Who's already on the way to which.
        let slot = |k: u32, carriers: &[u32]| carriers.iter().position(|&c| c == k);
        let mut coming = vec![0u32; self.carriers.len()];
        for u in self.units.iter().filter(|u| u.ride != NONE && u.hp > 0.0) {
            if let Some(k) = slot(u.ride, &self.carriers) {
                coming[k] += 1;
            }
        }
        let driven = self.driven();
        // Carriers waiting with room: index, team, room, and whose it's to be.
        let mut open: Vec<(usize, u8, u32, Option<u8>)> = Vec::new();
        for (k, &c) in self.carriers.iter().enumerate() {
            let Some(o) = self.units.get_mut(c as usize) else { continue };
            if o.kind != Kind::Carrier {
                continue;
            }
            o.task_cell = coming[k];
            let room = HOLDS.saturating_sub(o.load() + coming[k]);
            if open_to(o, o.team) && c != driven && room > 0 {
                let taker = (o.aboard > 0 || coming[k] > 0).then_some(o.team);
                open.push((c as usize, o.team, room, taker));
            }
        }
        if open.is_empty() {
            return;
        }
        let sight_from = self.sight_from();
        let mut picks: Vec<(f32, u32, usize)> = Vec::new();
        for (i, u) in self.units.iter().enumerate() {
            let busy = u.ride != NONE
                || u.target != NONE
                || u.hp <= 0.0
                || u.flag != NONE
                || u.flags & F_HOLD != 0
                || (u.kind == Kind::Engineer && u.task != TASK_NONE)
                || i as u32 == driven;
            if busy || !u.kind.can_ride() || u.kind.is_static() || u.kind == Kind::Scout {
                continue;
            }
            let mut best = None;
            let mut bd = GATHER * GATHER;
            for (k, o) in open.iter().enumerate() {
                let d2 = self.units[o.0].pos.distance_squared(u.pos);
                if d2 < bd && (o.1 == u.team || self.units[o.0].aboard == 0) {
                    (best, bd) = (Some(k), d2);
                }
            }
            let Some(k) = best else { continue };
            // A long way to go, and the carrier on the way there.
            let t = u.team as usize;
            let known = u.known() & self.foes[t];
            let sight = TO_SIGHT + t;
            let heard = known == 0 && !u.omni && u.heard >= sight_from[t] && self.flow.ready & (1 << sight) != 0;
            let Some(w) = self.flow.way(t, known, self.foes[t], u.pos).or(heard.then_some(sight)) else { continue };
            let at = self.units[open[k].0].pos;
            let (fd, cd) = (self.flow.dist_at(w, u.pos), self.flow.dist_at(w, at));
            // Not if it would let them out about where they are now: behind
            // the front of their army, or where the enemy's fire reaches.
            let cmd = &self.brain.command[t];
            let drop = if cmd.led { cmd.front.saturating_add(BEHIND_FRONT + RIDE_GAIN) } else { 0 };
            if fd != UNREACHABLE
                && fd >= FAR.max(drop)
                && cd <= fd + 10
                && !self.brain.in_fire(at, u.team)
                && squads::walkable(&self.walls, u.pos, at)
            {
                picks.push((bd, i as u32, k));
            }
        }
        picks.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, i, k) in picks {
            let team = self.units[i as usize].team;
            let o = &mut open[k];
            if o.2 == 0 || o.3.is_some_and(|t| t != team) {
                continue;
            }
            o.2 -= 1;
            o.3 = Some(team);
            let u = &mut self.units[i as usize];
            u.ride = o.0 as u32;
            u.squad = NONE;
        }
    }

    /// Troop `i` gets into carrier `k`, taking it if it was the enemy's.
    pub(super) fn board(&mut self, k: usize, i: usize) {
        let (Some(&o), Some(&u)) = (self.units.get(k), self.units.get(i)) else { return };
        if u.hp <= 0.0 || u.ride != k as u32 || !open_to(&o, u.team) {
            if u.ride == k as u32 {
                self.units[i].ride = NONE;
            }
            return;
        }
        let c = &mut self.units[k];
        if c.team != u.team {
            // Taken: it goes by what its new side knows.
            (c.team, c.intel, c.omni, c.heard, c.defend, c.last_seen) = (u.team, u.intel, u.omni, u.heard, false, false);
        } else {
            c.intel |= u.intel;
            c.omni |= u.omni;
            c.heard = c.heard.max(u.heard);
        }
        c.aboard += 1;
        c.special = 0.0;
        c.flash = 1.0;
        let mut r = u;
        (r.ride, r.squad, r.target, r.flag, r.task, r.task_cell, r.vel) = (NONE, NONE, NONE, NONE, TASK_NONE, NONE, Vec2::ZERO);
        self.riders.push(Rider { carrier: k as u32, unit: r });
        let gone = &mut self.units[i];
        gone.hp = 0.0;
        gone.flags |= F_ERASED;
        if self.follow == i as u32 && self.hands.is_none() {
            self.follow = k as u32;
        }
    }

    /// Up to `count` troops out of carrier `c`, out the back.
    pub(super) fn unload(&mut self, c: usize, count: u32) {
        let u = self.units[c];
        if u.hp <= 0.0 || u.kind != Kind::Carrier {
            return;
        }
        let out = u.kind.stats().radius + 1.2;
        let face = nearest_enemy_army(&self.centroids, u.known() & self.foes[u.team as usize], u.pos)
            .and_then(|p| (p - u.pos).try_normalize())
            .unwrap_or(trucks::hull_dir(&u));
        let spread = (count as f32 - 1.0).sqrt() * 0.6;
        'out: for _ in 0..count.min(u.load()) {
            for d in doors(&u) {
                let door = u.pos + d * out;
                if !squads::walkable(&self.walls, u.pos, door) {
                    continue;
                }
                let across = d.perp();
                let mut p = door + across * rr(&mut self.rng, -1.0, 1.0);
                if spread > 0.0 {
                    let far = p + d * rr(&mut self.rng, 0.0, spread) + across * rr(&mut self.rng, -spread, spread);
                    if squads::walkable(&self.walls, door, far) {
                        p = far;
                    }
                }
                if self.let_out(c, p, face) {
                    continue 'out;
                }
            }
            // Boxed in: the rest wait.
            break;
        }
        self.units[c].flash = 1.0;
    }

    /// The next one out of carrier `c`, at `p`: those who got in on the field
    /// first, as they were, then whoever it was packed with.
    fn let_out(&mut self, c: usize, p: Vec2, face: Vec2) -> bool {
        let u = self.units[c];
        if let Some(k) = self.riders.iter().rposition(|r| r.carrier == c as u32) {
            let lim = self.riders[k].unit.kind.stats().radius;
            let off = p.cmplt(Vec2::splat(lim)).any() || p.cmpgt(Vec2::splat(self.size() - lim)).any();
            if self.units.len() >= MAX_UNITS || off || blocks_move(self.walls.at(p)) {
                return false;
            }
            let mut r = self.riders.swap_remove(k).unit;
            (r.pos, r.dir, r.vel, r.slot, r.retarget) = (p, face, Vec2::ZERO, NO_POST, 0.0);
            r.was = r.look(0.0);
            self.units.push(r);
            self.units[c].aboard -= 1;
            return true;
        }
        let Some(kind) = Kind::from_u8(u.garrison).filter(|_| u.cap > 0) else { return false };
        // As many settings as there are things to set from the carrier.
        let (intel, defend, last_seen) = (self.place_intel, self.place_defend, self.place_last_seen);
        (self.place_intel, self.place_defend, self.place_last_seen) = (u.omni, u.defend, u.last_seen);
        let ok = self.spawn(kind, u.team, p, face);
        (self.place_intel, self.place_defend, self.place_last_seen) = (intel, defend, last_seen);
        if ok {
            let r = self.units.last_mut().unwrap();
            r.intel = if kind == Kind::Scout { 0 } else { u.intel };
            r.heard = u.heard;
            r.slot = NO_POST;
            let o = &mut self.units[c];
            o.cap -= 1;
            if o.cap == 0 {
                o.garrison = EMPTY_GARRISON;
            }
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(w: &mut World, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            w.step(1.0 / 60.0);
        }
    }

    fn carrier(w: &World) -> Option<&Unit> {
        w.units.iter().find(|u| u.kind == Kind::Carrier)
    }

    fn count(w: &World, kind: Kind) -> usize {
        w.units.iter().filter(|u| u.kind == kind).count()
    }

    /// A carrier, and an enemy that stays put far away.
    fn setup(load: u32) -> World {
        let mut w = World::new();
        w.place_load = load;
        assert!(w.place(Kind::Carrier, 0, Vec2::new(200.0, 500.0), Vec2::X));
        w.spawn(Kind::MgNest, 1, Vec2::new(700.0, 500.0), -Vec2::X);
        w.units.iter_mut().for_each(|u| u.cooldown = 1e9);
        w
    }

    #[test]
    fn an_empty_carrier_stays_put() {
        let mut w = setup(8);
        run(&mut w, 5.0);
        let c = carrier(&w).unwrap();
        assert!(c.pos.distance(Vec2::new(200.0, 500.0)) < 1.0 && c.empty_carrier() && c.team == 0);
    }

    #[test]
    fn it_holds_ten_at_most_driver_included() {
        let mut w = setup(25);
        assert_eq!(carrier(&w).unwrap().cap, HOLDS);
        w.place_load = 40;
        assert!(!w.place(Kind::Carrier, 0, Vec2::new(200.0, 500.0), Vec2::X));
        assert_eq!(carrier(&w).unwrap().cap, HOLDS);
        w.select_rect(Vec2::new(190.0, 490.0), Vec2::new(210.0, 510.0));
        w.edit(edit::Change::Load(99));
        assert_eq!(carrier(&w).unwrap().cap, HOLDS);
    }

    #[test]
    fn packed_it_takes_its_troops_to_the_enemy_lets_everyone_out_and_stays() {
        let mut w = setup(8);
        // Filled by dropping a troop on it, which isn't placed itself.
        assert!(!w.place(Kind::Swordsman, 0, Vec2::new(200.5, 500.0), Vec2::X));
        assert_eq!(carrier(&w).unwrap().garrison, Kind::Swordsman as u8);
        let mut dropped = None;
        for _ in 0..120 {
            run(&mut w, 1.0);
            if count(&w, Kind::Swordsman) == 8 {
                dropped = carrier(&w).map(|c| c.pos);
                break;
            }
        }
        let at = dropped.expect("never let them out");
        assert!(at.x > 500.0 && at.x < 700.0 - 30.0, "let out at {at}");
        // Everyone out, the driver too; and there it stays, still theirs.
        run(&mut w, 3.0);
        let c = carrier(&w).expect("drove off");
        assert!(c.empty_carrier() && c.team == 0 && c.task == TASK_NONE);
        assert!(c.pos.distance(at) < 3.0, "moved on from {at} to {}", c.pos);
        assert_eq!(w.losses[0], 0);
    }

    /// An empty carrier at x 200, troops of team 0 beside it who know of an
    /// enemy 600 m off.
    fn far_off(owner: u8, troops: usize) -> World {
        let mut w = World::new();
        w.place_load = 0;
        assert!(w.place(Kind::Carrier, owner, Vec2::new(200.0, 500.0), Vec2::X));
        w.place_intel = true;
        for k in 0..troops {
            assert!(w.place(Kind::Infantry, 0, Vec2::new(170.0 - (k / 4) as f32 * 3.0, 494.0 + (k % 4) as f32 * 4.0), Vec2::X));
        }
        w.spawn(Kind::MgNest, 1, Vec2::new(800.0, 500.0), -Vec2::X);
        w.units.iter_mut().for_each(|u| u.cooldown = 1e9);
        w
    }

    #[test]
    fn troops_with_a_long_way_to_go_ride_there_together() {
        let mut w = far_off(0, 6);
        let mut full = false;
        for _ in 0..40 {
            run(&mut w, 0.5);
            if count(&w, Kind::Infantry) == 0 {
                full = true;
                break;
            }
        }
        assert!(full, "{} still on foot", count(&w, Kind::Infantry));
        let c = carrier(&w).unwrap();
        assert_eq!((c.aboard, w.riders.len()), (6, 6));
        // Driven up to the enemy, where they all get out.
        let mut out = None;
        for _ in 0..120 {
            run(&mut w, 1.0);
            if count(&w, Kind::Infantry) == 6 {
                out = carrier(&w).map(|c| c.pos);
                break;
            }
        }
        let at = out.expect("never let them out");
        assert!(at.x > 600.0, "let out at {at}");
        let c = carrier(&w).unwrap();
        assert!(w.riders.is_empty() && c.team == 0);
        run(&mut w, 2.0);
        assert!(carrier(&w).unwrap().empty_carrier());
    }

    #[test]
    fn a_carrier_counts_as_whoever_is_in_it() {
        // Packed before the battle: its eight swordsmen, not the carrier.
        let mut w = setup(8);
        w.place_fill = Kind::Swordsman as u8;
        assert!(w.place(Kind::Carrier, 0, Vec2::new(200.0, 520.0), Vec2::X));
        w.recount();
        assert_eq!((w.counts[0][Kind::Swordsman as usize], w.counts[0][Kind::Carrier as usize]), (8, 0));
        assert_eq!(w.team_total(0), 8, "the empty one counts for nobody");
        // Destroyed with them inside: eight lost, not nine.
        let c = w.units.iter().position(|u| u.kind == Kind::Carrier && u.load() > 0).unwrap();
        w.units[c].hp = 0.0;
        w.process_deaths();
        assert_eq!(w.losses[0], 8);

        // Got in on the field: still six riflemen.
        let mut w = far_off(0, 6);
        w.recount();
        assert_eq!(w.team_total(0), 6);
        for _ in 0..40 {
            run(&mut w, 0.5);
            if count(&w, Kind::Infantry) == 0 {
                break;
            }
            assert_eq!(w.team_total(0), 6);
        }
        assert_eq!(w.riders.len(), 6);
        assert_eq!((w.counts[0][Kind::Infantry as usize], w.team_total(0)), (6, 6));
    }

    #[test]
    fn it_lets_them_out_beyond_the_reach_of_the_enemy_guns_and_lives() {
        let mut w = World::new();
        w.place_load = 10;
        w.place_fill = Kind::Infantry as u8;
        assert!(w.place(Kind::Carrier, 0, Vec2::new(150.0, 500.0), Vec2::X));
        let nest = Vec2::new(700.0, 500.0);
        w.spawn(Kind::MgNest, 1, nest, -Vec2::X);
        for k in 0..6 {
            w.spawn(Kind::Infantry, 1, nest + Vec2::new(6.0, k as f32 * 4.0 - 10.0), -Vec2::X);
        }
        let mut at = None;
        for _ in 0..60 * 60 {
            w.step(1.0 / 60.0);
            let c = carrier(&w).unwrap();
            if c.task == TASK_UNLOAD && at.is_none() {
                at = Some(c.pos);
            }
            if at.is_some() && c.empty_carrier() {
                break;
            }
        }
        let at = at.expect("never let them out");
        let reach = Kind::MgNest.stats().range;
        assert!(at.distance(nest) > reach + 5.0, "let out {} m from the nest", at.distance(nest));
        let c = carrier(&w).expect("blown up");
        assert!(c.hp > c.kind.stats().hp * 0.9, "hit hard: {}", c.hp);
    }

    #[test]
    fn it_keeps_behind_the_front_of_its_army() {
        let mut w = World::new();
        w.place_load = 10;
        w.place_fill = Kind::Infantry as u8;
        assert!(w.place(Kind::Carrier, 0, Vec2::new(200.0, 500.0), Vec2::X));
        for k in 0..60 {
            w.place(Kind::Infantry, 0, Vec2::new(300.0 - (k / 20) as f32 * 3.0, 470.0 + (k % 20) as f32 * 3.0), Vec2::X);
        }
        w.spawn(Kind::MgNest, 1, Vec2::new(950.0, 500.0), -Vec2::X);
        w.units.iter_mut().for_each(|u| u.cooldown = 1e9);
        let mut at = None;
        for _ in 0..60 * 60 {
            w.step(1.0 / 60.0);
            let c = carrier(&w).unwrap();
            if c.task == TASK_UNLOAD {
                let mut xs: Vec<f32> = w.units.iter().filter(|u| u.kind == Kind::Infantry && u.team == 0).map(|u| u.pos.x).collect();
                xs.sort_by(|a, b| b.total_cmp(a));
                at = Some((c.pos.x, xs[xs.len() / 10]));
                break;
            }
        }
        let (x, front) = at.expect("never let them out");
        assert!(x < front + 5.0, "let out at {x}, the front at {front}");
    }

    #[test]
    fn it_takes_no_more_than_it_holds() {
        let mut w = far_off(0, 16);
        run(&mut w, 15.0);
        let c = carrier(&w).unwrap();
        assert!(c.load() <= HOLDS, "{} inside", c.load());
        assert!(c.load() + count(&w, Kind::Infantry) as u32 == 16);
    }

    #[test]
    fn an_enemy_takes_an_empty_carrier_by_getting_in() {
        // The enemy's own, which isn't anywhere to march on.
        let mut w = far_off(1, 3);
        let mut taken = false;
        for _ in 0..40 {
            run(&mut w, 0.5);
            if carrier(&w).unwrap().team == 0 {
                taken = true;
                break;
            }
        }
        assert!(taken);
    }

    #[test]
    fn nobody_shoots_an_empty_carrier_and_it_keeps_no_side_in_the_battle() {
        let mut w = World::new();
        w.place_load = 0;
        assert!(w.place(Kind::Carrier, 1, Vec2::new(200.0, 500.0), Vec2::X));
        w.place_intel = true;
        for k in 0..4 {
            w.place(Kind::Infantry, 0, Vec2::new(185.0, 490.0 + k as f32 * 5.0), Vec2::X);
        }
        run(&mut w, 5.0);
        assert_eq!(w.present & 0b10, 0);
        let c = carrier(&w).unwrap();
        assert!(c.hp == c.kind.stats().hp && c.team == 1);
    }

    #[test]
    fn blown_up_it_takes_its_troops_with_it() {
        let mut w = setup(12);
        w.place(Kind::Infantry, 0, Vec2::new(200.0, 500.0), Vec2::X);
        let c = w.units.iter().position(|u| u.kind == Kind::Carrier).unwrap();
        w.units[c].hp = 0.0;
        w.step(1.0 / 60.0);
        assert!(carrier(&w).is_none());
        // Its ten, not the carrier itself.
        assert_eq!(w.losses[0], 10);
        assert_eq!(count(&w, Kind::Infantry), 0);
        // And those who got in on the field.
        let mut w = far_off(0, 5);
        for _ in 0..40 {
            run(&mut w, 0.5);
            if count(&w, Kind::Infantry) == 0 {
                break;
            }
        }
        let c = w.units.iter().position(|u| u.kind == Kind::Carrier).unwrap();
        assert_eq!(w.units[c].aboard, 5);
        w.units[c].hp = 0.0;
        w.step(1.0 / 60.0);
        assert!(w.riders.is_empty());
        assert_eq!(w.losses[0], 5);
    }
}
