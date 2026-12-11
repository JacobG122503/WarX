//! Pickup trucks: steering, and what they do in a fight.

use super::*;

/// How fast the hull turns, rad/s, if it's going at least this fast (m/s).
const STEER: f32 = 2.6;
const FULL_STEER: f32 = 4.0;
/// They back up to somewhere behind them rather than turn around, if it's no
/// farther than they'd go at this speed (m/s).
const REVERSE: f32 = 3.5;
/// Close enough to its place to park, and how far it has to be off before it
/// starts up again, m.
const ARRIVED: f32 = 1.0;
const LEFT_BEHIND: f32 = 3.0;
/// Where the weapon sits, in body radii along the hull (behind the cab).
pub const BED: f32 = -0.58;
/// Hulls are longer than wide: this much of one has to fit between walls, m.
pub const WIDTH: f32 = 0.95;

/// An MG truck circles at this share of its range, this fast.
const CIRCLE_AT: f32 = 0.7;
const CIRCLE_SPEED: f32 = 0.6;

/// A mortar truck drives off when an enemy gets this close (shares of the
/// distance it can't fire below), until none is within the second.
const FLEE_FROM: f32 = 1.2;
const FLEE_TO: f32 = 2.2;
/// It has to stand still to fire (speed, m/s).
const PARKED: f32 = 1.0;

pub fn hull_dir(u: &Unit) -> Vec2 {
    Vec2::from_angle(u.hull)
}

/// Turn the hull toward where it wants to go, and roll the way it points.
pub fn steer(n: &mut Unit, desired: Vec2, dt: f32) -> Vec2 {
    let speed = desired.length();
    if speed < 0.2 {
        return Vec2::ZERO;
    }
    let mut off = (desired.to_angle() - n.hull + PI).rem_euclid(TAU) - PI;
    let back = speed < REVERSE && off.abs() > 0.5 * PI;
    if back {
        off -= PI * off.signum();
    }
    let most = STEER * (speed / FULL_STEER).min(1.0) * dt;
    let turn = off.clamp(-most, most);
    n.hull = (n.hull + turn + PI).rem_euclid(TAU) - PI;
    // Slow in the turns, but always rolling a little.
    hull_dir(n) * if back { -speed } else { speed } * (off - turn).cos().max(0.12)
}

/// Is it all right to stay put, `off` meters from its place? Trucks can't step
/// sideways: fussing over the last bit would have them turning on the spot.
pub fn parks(u: &Unit, off: f32) -> bool {
    off < ARRIVED || off < LEFT_BEHIND && u.vel.length_squared() < 0.1
}

/// Nothing to run into this far ahead?
fn open(c: &Ctx, from: Vec2, dir: Vec2, far: f32) -> bool {
    let to = from + dir * far;
    let edge = 3.0;
    to.min_element() > edge && to.max_element() < MAP_SIZE - edge && squads::walkable(c.walls, from, to)
}

/// Is anybody in the way right ahead?
fn crowded(c: &Ctx, i: usize, dir: Vec2) -> bool {
    let u = &c.units[i];
    let reach = u.kind.stats().radius;
    (1..=3).any(|k| {
        let p = u.pos + dir * (reach + k as f32 * CELL);
        let (x, y) = Walls::cell_of(p);
        Walls::in_bounds(x, y) && c.cgrid.cell(y as usize * NAV_W + x as usize).iter().any(|&j| j as usize != i)
    })
}

/// In a fight with nowhere it has to be: where to drive, given where it would
/// go anyway. Clears `fire_at` while it can't fire.
pub fn drive(i: usize, c: &Ctx, n: &mut Unit, desired: Vec2, target: u32, fire_at: &mut u32) -> Vec2 {
    let u = &c.units[i];
    let s = u.kind.stats();
    if u.kind == Kind::MgTruck {
        if *fire_at == NONE {
            return desired;
        }
        // Round and round them, one way until something is in the way.
        let delta = c.units[target as usize].pos - u.pos;
        let d = delta.length().max(1e-3);
        let to = delta / d;
        if n.special == 0.0 {
            n.special = if u.seed & 1 == 0 { 1.0 } else { -1.0 };
        }
        let inward = ((d - s.range * CIRCLE_AT) / 12.0).clamp(-1.0, 1.0);
        for _ in 0..2 {
            let dir = (to.perp() * n.special + to * inward).normalize_or(to);
            if open(c, u.pos, dir, 9.0) {
                // Better to stand and shoot than to plow through friends.
                return if crowded(c, i, dir) { Vec2::ZERO } else { dir * s.speed * CIRCLE_SPEED };
            }
            n.special = -n.special;
        }
        return Vec2::ZERO;
    }

    // Mortar: `special` is 1 while driving off.
    let near = s.min_range * if n.special > 0.0 { FLEE_TO } else { FLEE_FROM };
    let foes = c.foes[u.team as usize];
    let (j, _) = c.tgrid.nearest(c.units, u.pos, near, foes, false, |j, _| !c.units[j as usize].kind.is_static());
    n.special = (j != NONE) as u8 as f32;
    if j != NONE {
        let away = (u.pos - c.units[j as usize].pos).normalize_or(hull_dir(u));
        for turn in [0.0f32, 0.6, -0.6, 1.2, -1.2, 1.8, -1.8] {
            let dir = Vec2::from_angle(turn).rotate(away);
            if open(c, u.pos, dir, 12.0) {
                *fire_at = NONE;
                return dir * s.speed;
            }
        }
        // Cornered.
    }
    if u.vel.length_squared() > PARKED * PARKED {
        *fire_at = NONE;
    }
    let too_close = target != NONE && c.units[target as usize].pos.distance(u.pos) < s.min_range;
    if too_close { Vec2::ZERO } else { desired }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Tile;

    const DT: f32 = 1.0 / 60.0;

    fn truck(w: &World, kind: Kind) -> Unit {
        *w.units.iter().find(|u| u.kind == kind).expect("still going")
    }

    /// Trucks roll the way they point, give or take the skid in a turn, while
    /// the gun stays on the enemy.
    #[test]
    fn mg_trucks_circle_and_fire_on_the_move() {
        let mut w = World::new();
        w.spawn(Kind::MgTruck, 0, Vec2::new(400.0, 500.0), -Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(520.0, 500.0), -Vec2::X);
        for _ in 0..(14.0 / DT) as usize {
            w.step(DT);
        }
        let barracks = Vec2::new(520.0, 500.0);
        let (mut driven, mut round, mut shots) = (0.0, 0.0, 0);
        for _ in 0..(12.0 / DT) as usize {
            let before = truck(&w, Kind::MgTruck);
            w.step(DT);
            let u = truck(&w, Kind::MgTruck);
            let step = u.pos - before.pos;
            driven += step.length();
            round += (before.pos - barracks).angle_to(u.pos - barracks);
            shots += (u.flash > before.flash) as u32;
            assert!(step.length() < 0.02 || step.normalize().dot(hull_dir(&u)) > 0.5, "slides sideways");
            let d = u.pos.distance(barracks);
            assert!((28.0..60.0).contains(&d), "{d} m away");
            assert!(u.dir.dot((barracks - u.pos).normalize()) > 0.9, "gun off target");
        }
        assert!(driven > 35.0 && round.abs() > 0.8, "{driven} m, {round} rad around");
        assert!(shots > 40, "{shots} shots");
    }

    #[test]
    fn mortar_trucks_fire_over_walls_and_keep_their_distance() {
        // Over a wall, standing still.
        let mut w = World::new();
        w.walls.paint_line(Vec2::new(480.0, 420.0), Vec2::new(480.0, 580.0), 2.0, Tile::Wall);
        w.spawn(Kind::MortarTruck, 0, Vec2::new(440.0, 500.0), Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(520.0, 500.0), -Vec2::X);
        for _ in 0..(30.0 / DT) as usize {
            w.step(DT);
        }
        assert!(truck(&w, Kind::Barracks).hp < 3900.0, "hit over the wall");
        assert!(truck(&w, Kind::MortarTruck).pos.distance(Vec2::new(440.0, 500.0)) < 3.0);

        // A swordsman never catches it, and gets shelled for trying.
        let mut w = World::new();
        w.spawn(Kind::MortarTruck, 0, Vec2::new(500.0, 500.0), Vec2::X);
        for k in 0..4 {
            w.spawn(Kind::Swordsman, 1, Vec2::new(560.0, 494.0 + k as f32 * 4.0), -Vec2::X);
        }
        let (mut closest, mut shells) = (f32::MAX, 0);
        for _ in 0..(40.0 / DT) as usize {
            let before = truck(&w, Kind::MortarTruck);
            w.step(DT);
            let u = truck(&w, Kind::MortarTruck);
            shells += (u.flash > before.flash) as u32;
            for o in w.units.iter().filter(|o| o.team == 1) {
                closest = closest.min(o.pos.distance(u.pos));
            }
        }
        assert!(closest > 12.0, "caught: {closest} m");
        assert!(shells >= 3, "{shells} shells");
    }

    /// A column of them gets through a gateway, around the corner, and to the
    /// enemy; with no way in they leave the wall alone.
    #[test]
    fn trucks_find_their_way_through_gates() {
        for (gate, kind) in [(true, Kind::MgTruck), (false, Kind::MgTruck)] {
            let mut w = World::new();
            for (a, b) in [((460.0, 440.0), (560.0, 440.0)), ((560.0, 440.0), (560.0, 560.0)), ((560.0, 560.0), (460.0, 560.0)), ((460.0, 560.0), (460.0, 440.0))] {
                w.walls.paint_line(Vec2::new(a.0, a.1), Vec2::new(b.0, b.1), 1.0, Tile::Wall);
            }
            if gate {
                w.walls.paint_line(Vec2::new(560.0, 497.0), Vec2::new(560.0, 503.0), 1.0, Tile::Empty);
            }
            w.spawn(Kind::Barracks, 1, Vec2::new(500.0, 500.0), Vec2::X);
            for k in 0..8 {
                w.spawn(kind, 0, Vec2::new(380.0 + (k % 2) as f32 * 6.0, 485.0 + (k / 2) as f32 * 8.0), Vec2::X);
            }
            let tiles = w.walls.tile.clone();
            for _ in 0..(60.0 / DT) as usize {
                w.step(DT);
            }
            assert!(w.walls.tile == tiles, "walls stand");
            let hurt = w.units.iter().any(|u| u.kind == Kind::Barracks && u.hp < 4000.0) || w.units.iter().all(|u| u.kind != Kind::Barracks);
            assert_eq!(hurt, gate, "gate: {gate}");
        }
    }

    /// Blocks of them roll up to the enemy and stop and go as they fight.
    #[test]
    fn trucks_dont_turn_on_the_spot_to_keep_formation() {
        use crate::scenarios::{place_formation, FormationPreview};
        for kind in [Kind::MgTruck, Kind::MortarTruck] {
            let mut w = World::new();
            let (a, b) = (Vec2::new(300.0, 470.0), Vec2::new(360.0, 510.0));
            let n = place_formation(&mut w, &FormationPreview { kind, team: 0, a, b, spacing: 1.4, block: 8, facing: Vec2::X });
            let (a, b) = (Vec2::new(530.0, 440.0), Vec2::new(600.0, 540.0));
            place_formation(&mut w, &FormationPreview { kind: Kind::Infantry, team: 1, a, b, spacing: 1.5, block: 8, facing: -Vec2::X });
            let (mut turned, mut shots) = (0.0, 0);
            for _ in 0..(35.0 / DT) as usize {
                for u in w.units.iter_mut() {
                    u.hp = u.kind.stats().hp;
                }
                let before: Vec<Unit> = w.units.iter().filter(|u| u.kind == kind).copied().collect();
                w.step(DT);
                for (a, b) in before.iter().zip(w.units.iter().filter(|u| u.kind == kind)) {
                    shots += (b.flash > a.flash) as u32;
                    if b.vel.length() < 1.5 {
                        turned += hull_dir(a).angle_to(hull_dir(b)).abs();
                    }
                }
            }
            let each = turned / n as f32;
            println!("{kind:?}: turned {each} rad each at a crawl, {shots} shots");
            assert!(shots > 100 && each < 1.5);
        }
    }

    #[test]
    fn trucks_back_up_to_what_is_right_behind_them() {
        let mut u = Unit { hull: 0.0, ..Unit::default() };
        for _ in 0..60 {
            assert!(steer(&mut u, Vec2::new(-2.0, 0.3), DT).x < 0.0);
        }
        assert!(hull_dir(&u).x > 0.9);
    }

    #[test]
    fn trucks_steer_toward_where_they_are_going() {
        let mut u = Unit { hull: 0.0, ..Unit::default() };
        // Straight behind: turns around without stopping, then full speed.
        for _ in 0..90 {
            let v = steer(&mut u, Vec2::new(-9.0, 0.0), DT);
            assert!(v.length() > 0.5);
        }
        assert!(hull_dir(&u).x < -0.99);
        assert!(steer(&mut u, Vec2::new(-9.0, 0.0), DT).length() > 8.9);
        assert_eq!(steer(&mut u, Vec2::ZERO, DT), Vec2::ZERO);
    }
}
