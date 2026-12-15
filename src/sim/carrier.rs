//! Troop carriers: placed empty, filled by dropping troops onto them. Once
//! there's an enemy they drive their troops up to it, let them out, and leave
//! the battlefield, gone once out of sight.

use super::*;

/// Letting its troops out, then on its way out.
pub const TASK_UNLOAD: u8 = 12;
pub const TASK_LEAVE: u8 = 13;

/// It stops to let them out once an enemy it can see is this close, or the
/// walk to the nearest is this short, m.
const DROP_SIGHT: f32 = 40.0;
const DROP_WALK: u16 = 50;
/// ...or once it's hit this hard (share of its health left).
const BAIL: f32 = 0.5;
/// ...or held up this long on the way, s.
const STUCK: f32 = 3.0;
/// Seconds to let everyone out, however many, and the slowest they come out.
const UNLOAD_TIME: f32 = 2.0;
const UNLOAD_GAP: f32 = 0.15;
/// Never gone while still this close to the screen, m.
const MARGIN: f32 = 6.0;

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
    let foes = c.foes[team];
    if n.retarget <= 0.0 {
        n.retarget = 0.25;
        hear(i, c, &mut n);
        if foes & !n.known() != 0 {
            let (j, _) = c.tgrid.nearest(c.units, u.pos, s.acquire, foes & !n.known(), false, |j, _| c.walls.los(u.pos, c.units[j as usize].pos));
            if j != NONE {
                learn(&mut n, 1 << c.units[j as usize].team);
            }
        }
    }
    let loaded = u.garrison != EMPTY_GARRISON && u.cap > 0;
    let mut desired = Vec2::ZERO;
    match n.task {
        TASK_UNLOAD if loaded => {
            n.special += dt * n.rate;
            let out = n.special.floor();
            if out >= 1.0 {
                n.special -= out;
                ev.push(Ev::Unload { carrier: i as u32, count: out as u32 });
            }
        }
        TASK_UNLOAD | TASK_LEAVE => {
            n.task = TASK_LEAVE;
            desired = way_out(c, u) * s.speed;
            let (mn, mx) = crate::sim::terrain::arena(c.arena);
            let edge = (u.pos - mn).min(mx - u.pos).min_element();
            if edge < s.radius + CELL {
                ev.push(Ev::Depart { carrier: i as u32 });
            }
        }
        _ if loaded && foes != 0 => {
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
            let hurt = u.hp < s.hp * BAIL;
            if seen || hurt || (way.is_some() && (near || fd == UNREACHABLE)) || n.rate > STUCK {
                n.task = TASK_UNLOAD;
                n.rate = (u.cap as f32 / UNLOAD_TIME).max(1.0 / UNLOAD_GAP);
                n.special = 1.0;
            } else if let Some(dir) = way.and_then(|w| c.flow.dir(w, u.pos, c.walls)) {
                desired = dir * s.speed;
                // Going nowhere?
                n.rate = if u.vel.length() < 1.0 { n.rate + dt } else { 0.0 };
            }
        }
        // Emptied by the player, or a load of nobody.
        _ if u.garrison != EMPTY_GARRISON && u.cap == 0 => n.task = TASK_LEAVE,
        _ => {}
    }
    let desired = trucks::steer(&mut n, desired, dt);
    travel(i, c, &mut n, desired, false, ev);
    n.dir = trucks::hull_dir(&n);
    n
}

/// The way off the battlefield from where it is: the shortest, around
/// whatever is in the way.
fn way_out(c: &Ctx, u: &Unit) -> Vec2 {
    if c.flow.ready & (1 << TO_EDGE) != 0 {
        if let Some(d) = c.flow.dir(TO_EDGE, u.pos, c.walls) {
            return d;
        }
    }
    straight_out(c.arena, u.pos)
}

/// Out of the nearest side of the battlefield.
fn straight_out(arena: f32, p: Vec2) -> Vec2 {
    let (mn, mx) = crate::sim::terrain::arena(arena);
    let sides = [(p.x - mn.x, -Vec2::X), (mx.x - p.x, Vec2::X), (p.y - mn.y, -Vec2::Y), (mx.y - p.y, Vec2::Y)];
    sides.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(Vec2::X, |s| s.1)
}

impl World {
    /// Is anything this wide at `p` on the screen?
    fn in_view(&self, p: Vec2, r: f32) -> bool {
        self.view.is_some_and(|(a, b)| p.cmpge(a - r - MARGIN).all() && p.cmple(b + r + MARGIN).all())
    }

    /// Troops out of carrier `c`, out the back.
    pub(super) fn unload(&mut self, c: usize, count: u32) {
        let u = self.units[c];
        let Some(kind) = Kind::from_u8(u.garrison) else { return };
        if u.hp <= 0.0 || u.kind != Kind::Carrier {
            return;
        }
        let back = -trucks::hull_dir(&u);
        let side = back.perp();
        let out = u.kind.stats().radius + kind.stats().radius + 0.5;
        let face = nearest_enemy_army(&self.centroids, u.known() & self.foes[u.team as usize], u.pos)
            .and_then(|p| (p - u.pos).try_normalize())
            .unwrap_or(-back);
        let spread = (count as f32 - 1.0).sqrt() * 0.6;
        // As many settings as there are things to set from the carrier.
        let (intel, defend, last_seen) = (self.place_intel, self.place_defend, self.place_last_seen);
        (self.place_intel, self.place_defend, self.place_last_seen) = (u.omni, u.defend, u.last_seen);
        let mut left = u.cap;
        'out: for _ in 0..count.min(u.cap) {
            for d in [back, side, -side, -back] {
                let door = u.pos + d * out;
                let across = d.perp();
                let mut p = door + across * rr(&mut self.rng, -1.0, 1.0);
                if spread > 0.0 {
                    let far = p + d * rr(&mut self.rng, 0.0, spread) + across * rr(&mut self.rng, -spread, spread);
                    if squads::walkable(&self.walls, door, far) {
                        p = far;
                    }
                }
                if squads::walkable(&self.walls, u.pos, door) && self.spawn(kind, u.team, p, face) {
                    let r = self.units.last_mut().unwrap();
                    r.intel = if kind == Kind::Scout { 0 } else { u.intel };
                    r.slot = NO_POST;
                    left -= 1;
                    continue 'out;
                }
            }
            // Boxed in: the rest wait.
            break;
        }
        (self.place_intel, self.place_defend, self.place_last_seen) = (intel, defend, last_seen);
        self.units[c].cap = left;
        self.units[c].flash = 1.0;
    }

    /// Carrier `c` drives off the battlefield: no longer part of the battle,
    /// it keeps going until it's out of sight.
    pub(super) fn depart(&mut self, c: usize) {
        let u = self.units[c];
        if u.hp <= 0.0 || u.kind != Kind::Carrier {
            return;
        }
        let out = straight_out(self.arena, u.pos);
        let mut ghost = u;
        ghost.vel = out * u.kind.stats().speed;
        ghost.hull = out.to_angle();
        ghost.dir = out;
        self.leaving.push(ghost);
        self.units[c].hp = 0.0;
        self.units[c].flags |= F_ERASED;
        if self.follow == c as u32 {
            self.follow = NONE;
            self.hands = None;
        }
    }

    /// Carriers on their way out go as soon as nobody's looking; the ones
    /// past the edge drive on until then.
    pub(super) fn see_off_carriers(&mut self, dt: f32) {
        let follow = self.follow;
        for k in 0..self.carriers.len() {
            let c = self.carriers[k] as usize;
            let Some(u) = self.units.get(c).copied() else { continue };
            if u.kind == Kind::Carrier && u.task == TASK_LEAVE && u.hp > 0.0 && c as u32 != follow && !self.in_view(u.pos, u.kind.stats().radius) {
                self.units[c].hp = 0.0;
                self.units[c].flags |= F_ERASED;
            }
        }
        for g in &mut self.leaving {
            g.pos += g.vel * dt;
        }
        let far = self.size() * 3.0;
        let leaving = std::mem::take(&mut self.leaving);
        self.leaving = leaving
            .into_iter()
            .filter(|g| self.in_view(g.pos, g.kind.stats().radius) && g.pos.distance(Vec2::splat(self.size() * 0.5)) < far)
            .collect();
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
        assert!(c.pos.distance(Vec2::new(200.0, 500.0)) < 1.0 && c.garrison == EMPTY_GARRISON);
    }

    #[test]
    fn it_takes_its_troops_to_the_enemy_lets_them_out_and_leaves_unseen() {
        let mut w = setup(8);
        // Filled by dropping a troop on it, which isn't placed itself.
        assert!(!w.place(Kind::Swordsman, 0, Vec2::new(200.5, 500.0), Vec2::X));
        assert!(!w.place(Kind::Tank, 0, Vec2::new(200.5, 500.0), Vec2::X) || carrier(&w).unwrap().garrison == Kind::Swordsman as u8);
        w.units.retain(|u| u.kind != Kind::Tank);
        w.recount();
        assert_eq!(carrier(&w).unwrap().garrison, Kind::Swordsman as u8);
        // The view takes in the whole battlefield, so it has to drive off it.
        w.view = Some((Vec2::splat(-300.0), Vec2::splat(MAP_SIZE + 300.0)));
        let mut dropped = None;
        for _ in 0..120 {
            run(&mut w, 1.0);
            let out = w.units.iter().filter(|u| u.kind == Kind::Swordsman).count();
            if out == 8 && dropped.is_none() {
                dropped = carrier(&w).map(|c| c.pos);
            }
            if carrier(&w).is_none() {
                break;
            }
        }
        let at = dropped.expect("never let them out");
        assert!(at.x > 500.0 && at.x < 700.0 - 30.0, "let out at {at}");
        // Gone from the battle, but still driving off the map in plain view.
        assert!(carrier(&w).is_none());
        assert_eq!(w.leaving.len(), 1);
        let g = w.leaving[0];
        run(&mut w, 1.0);
        assert!(w.leaving[0].pos.distance(g.pos) > 5.0);
        // Out of sight, it's gone.
        w.view = Some((Vec2::ZERO, Vec2::splat(10.0)));
        w.step(1.0 / 60.0);
        assert!(w.leaving.is_empty());
        assert_eq!(w.losses[0], 0, "counted as lost");
    }

    #[test]
    fn out_of_sight_it_goes_at_once() {
        let mut w = setup(3);
        w.place(Kind::Infantry, 0, Vec2::new(200.0, 500.0), Vec2::X);
        w.view = Some((Vec2::new(100.0, 400.0), Vec2::new(300.0, 600.0)));
        for _ in 0..60 {
            run(&mut w, 1.0);
            if carrier(&w).is_some_and(|c| c.task == TASK_LEAVE) {
                break;
            }
        }
        assert_eq!(w.units.iter().filter(|u| u.kind == Kind::Infantry).count(), 3);
        // Let out away from the camera: nobody sees it go.
        assert!(carrier(&w).is_none() && w.leaving.is_empty());
    }

    #[test]
    fn blown_up_it_takes_its_troops_with_it() {
        let mut w = setup(12);
        w.place(Kind::Infantry, 0, Vec2::new(200.0, 500.0), Vec2::X);
        let c = w.units.iter().position(|u| u.kind == Kind::Carrier).unwrap();
        w.units[c].hp = 0.0;
        w.step(1.0 / 60.0);
        assert!(carrier(&w).is_none() && w.leaving.is_empty());
        assert_eq!(w.losses[0], 13);
        assert_eq!(w.units.iter().filter(|u| u.kind == Kind::Infantry).count(), 0);
    }
}
