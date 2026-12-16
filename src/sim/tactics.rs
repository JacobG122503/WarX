//! How troops fight, beyond walking at the enemy and shooting: shooters
//! winning their part of the fight press in by turns as they fire, and ones
//! losing it badly give ground; everyone falls back with the army when it
//! regroups, and the reserve waits behind the front until it's sent in.
//! Machine guns keep firing where an enemy they lost sight of went to
//! ground. Snipers pick soft targets that matter and leave armor alone;
//! mortars drop their shells where the enemy is packed. A badly damaged
//! tank or gun truck drives back to an engineer to be patched up.

use super::*;

/// A shooter in the open this much stronger than the enemy around it (both
/// sides counted in a stretch about 80 m across) presses in as it fires, at
/// this share of its pace, half of them at a time for so long each, until
/// this share of its range from its target. This much weaker, it gives
/// ground at so much of its pace, keeping its target in range.
const PRESS_ODDS: f32 = 1.6;
const PRESS_PACE: f32 = 0.55;
const BOUND: f32 = 3.0;
const PRESS_TO: f32 = 0.5;
const GIVE_ODDS: f32 = 0.55;
const GIVE_PACE: f32 = 0.4;
const GIVE_TO: f32 = 0.9;

/// Machine guns keep firing for this long where an enemy they lost went to
/// ground.
pub const KEEP_FIRING: f32 = 3.5;

/// A machine below this share of its strength goes to an engineer this far
/// off at most, stops this close to it, and goes back once patched up to
/// this share.
const WORN: f32 = 0.4;
const WORKSHOP_REACH: f32 = 150.0;
const WORKSHOP_CLOSE: f32 = 6.0;
const FIXED: f32 = 0.8;

/// Pressing in or giving ground, for a shooter with a target in range at
/// `d` (`dirv` toward it): how it moves, if at all.
pub(super) fn press(c: &Ctx, u: &Unit, n: &Unit, dirv: Vec2, d: f32) -> Option<Vec2> {
    // Troops on their own, out in the open; not those whose weapon has its
    // own way of going about it.
    let fit = fears(u.kind) && !u.kind.is_vehicle() && !matches!(u.kind, Kind::Sniper | Kind::Shotgunner | Kind::Flamer | Kind::Medic | Kind::Engineer);
    if !fit || u.squad != NONE || u.flag != NONE || n.flags & F_HOLD != 0 || n.spot != NO_SPOT {
        return None;
    }
    let odds = c.brain.odds(u.pos, u.team)?;
    let s = u.kind.stats();
    // Pressing in takes troops in good order; pinned ones crawl back too.
    if odds >= PRESS_ODDS && d > s.range * PRESS_TO && n.mood == MOOD_STEADY {
        // Half go while the other half covers them.
        let go = ((c.time / BOUND) as u32 + u.seed as u32) % 2 == 0;
        (go && squads::walkable(c.walls, u.pos, u.pos + dirv * 3.0)).then(|| dirv * s.speed * PRESS_PACE)
    } else if odds < GIVE_ODDS && d < s.range * GIVE_TO && matches!(n.mood, MOOD_STEADY | MOOD_PINNED) {
        squads::walkable(c.walls, u.pos, u.pos - dirv * 3.0).then(|| -dirv * s.speed * GIVE_PACE)
    } else {
        None
    }
}

/// Falling back with the army to regroup: back out of reach, the way to
/// safety if it's known, until level with the line it regroups on.
pub(super) fn falling_back(c: &Ctx, u: &Unit, fd: u16, route: impl FnOnce() -> Option<Vec2>) -> Option<Vec2> {
    let cmd = &c.command()[u.team as usize];
    if !cmd.regroup || fd == UNREACHABLE || fd >= cmd.hold || u.flag != NONE || u.kind.is_static() || u.kind == Kind::General {
        return None;
    }
    if !matches!(u.role, ROLE_LINE | ROLE_FLANK | ROLE_FLANKED) || !(u.kind.is_fighter() || u.kind == Kind::Medic) {
        return None;
    }
    let safe = TO_SAFE + u.team as usize;
    let known = c.flow.dist_at(safe, u.pos) != UNREACHABLE;
    let away = known.then(|| c.flow.dir(safe, u.pos, c.walls)).flatten().or_else(|| route().map(|r| -r))?;
    Some(away * u.kind.stats().speed * 0.85)
}

/// Kept back in reserve, and far enough forward for now.
pub(super) fn in_reserve(c: &Ctx, u: &Unit, fd: u16) -> bool {
    let cmd = &c.command()[u.team as usize];
    u.role == ROLE_RESERVE && cmd.reserve && fd != UNREACHABLE && fd < cmd.front.saturating_add(RESERVE_BACK)
}

/// Keeps up fire where the enemy went to ground?
#[inline]
pub(super) fn suppresses(kind: Kind) -> bool {
    matches!(kind, Kind::Heavy | Kind::MgNest | Kind::MgTruck)
}

/// Where a machine gun with nobody to shoot at keeps firing, if anywhere:
/// where it last saw its target, for a while after.
pub(super) fn suppress(u: &Unit, n: &mut Unit) -> Option<Vec2> {
    if !suppresses(u.kind) || n.aim == NO_SPOT {
        return None;
    }
    if n.idle > KEEP_FIRING || n.mood == MOOD_BROKEN {
        n.aim = NO_SPOT;
        return None;
    }
    let s = u.kind.stats();
    let d2 = n.aim.distance_squared(u.pos);
    (d2 <= s.range * s.range && d2 >= (s.min_range + 4.0).powi(2)).then_some(n.aim)
}

/// How much less a shooter likes going after `o` than its distance alone
/// says (1: not at all). Snipers pass over armor and save their shots for
/// troops that matter; shells go where the enemy is packed, or onto guns.
#[inline]
pub(super) fn dislike(c: &Ctx, u: &Unit, o: &Unit) -> f32 {
    match u.kind {
        Kind::Sniper => {
            let s = o.kind.stats();
            if s.armor >= 0.5 {
                4.0
            } else if matches!(o.kind, Kind::Sniper | Kind::Rocket | Kind::Heavy | Kind::Engineer | Kind::Medic | Kind::Flamer | Kind::General) {
                1.0
            } else {
                1.5
            }
        }
        // A round that kills anything is wasted on a rifleman.
        Kind::Railgunner | Kind::SuperRailgunner => {
            if o.kind.stats().hp >= 240.0 {
                1.0
            } else {
                1.8
            }
        }
        Kind::MortarNest | Kind::MortarTruck => {
            if o.kind.is_static() {
                1.0
            } else {
                let packed = c.tgrid.crowd(o.pos, o.team as usize).min(8) as f32;
                1.0 + 1.5 * (8.0 - packed) / 8.0
            }
        }
        _ => 1.0,
    }
}

/// A badly damaged tank or gun truck goes back to the nearest engineer of
/// its side, if there's one in reach: where it drives, if so. Run with
/// targeting; `spot` keeps the engineer's place till then.
pub(super) fn find_workshop(c: &Ctx, u: &Unit, n: &mut Unit) {
    if !matches!(u.kind, Kind::Tank | Kind::MgTruck | Kind::MortarTruck) || u.flag != NONE {
        return;
    }
    let s = u.kind.stats();
    let wants = u.hp < s.hp * WORN || (n.spot != NO_SPOT && u.hp < s.hp * FIXED);
    if !wants || c.brain.engineers & (1 << u.team) == 0 {
        n.spot = NO_SPOT;
        return;
    }
    let (j, _) = c.tgrid.nearest(c.units, u.pos, WORKSHOP_REACH, 1 << u.team, false, |j, _| c.units[j as usize].kind == Kind::Engineer);
    n.spot = if j == NONE { NO_SPOT } else { c.units[j as usize].pos };
}

/// On its way to an engineer: how it drives.
pub(super) fn to_workshop(c: &Ctx, u: &Unit, n: &Unit, route: impl FnOnce() -> Option<Vec2>) -> Option<Vec2> {
    if n.spot == NO_SPOT || !matches!(u.kind, Kind::Tank | Kind::MgTruck | Kind::MortarTruck) {
        return None;
    }
    let to = n.spot - u.pos;
    let d = to.length();
    let s = u.kind.stats();
    if d < WORKSHOP_CLOSE {
        return Some(Vec2::ZERO);
    }
    // Straight there if nothing's in the way; otherwise back the way it came.
    if squads::walkable(c.walls, u.pos, n.spot) {
        Some(to / d * s.speed)
    } else {
        route().map(|r| -r * s.speed)
    }
}

/// Walled off from the enemy: which way a troop goes while it waits for a
/// way in (times its speed). Back from the wall in the way, and out of the
/// enemy's fire as far as its side knows where that reaches.
pub(super) fn stand_off(c: &Ctx, u: &Unit, toward: Vec2) -> Vec2 {
    if c.brain.in_fire(u.pos, u.team) || !squads::walkable(c.walls, u.pos, u.pos + toward * STAND_OFF * 0.5) {
        return -toward * 0.7;
    }
    let next = u.pos + toward * STAND_OFF;
    if c.brain.in_fire(next, u.team) || !squads::walkable(c.walls, u.pos, next) {
        return Vec2::ZERO;
    }
    toward
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Tile;

    fn run(w: &mut World, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            w.step(1.0 / 60.0);
        }
    }

    fn line(w: &mut World, kind: Kind, team: u8, at: Vec2, n: usize, facing: Vec2) {
        for k in 0..n {
            w.spawn(kind, team, at + facing.perp() * (k as f32 - n as f32 * 0.5) * 2.0, facing);
        }
    }

    #[test]
    fn a_stronger_line_presses_in_and_a_weaker_one_gives_ground() {
        let mut w = World::new();
        line(&mut w, Kind::Infantry, 0, Vec2::new(400.0, 500.0), 40, Vec2::X);
        line(&mut w, Kind::Infantry, 1, Vec2::new(436.0, 500.0), 8, -Vec2::X);
        // Nobody gets hurt: only where they go counts.
        for u in &mut w.units {
            u.hp = 1e6;
        }
        let x0 = |w: &World, t: u8| w.units.iter().filter(|u| u.team == t).map(|u| u.pos.x).sum::<f32>() / w.units.iter().filter(|u| u.team == t).count() as f32;
        let (a, b) = (x0(&w, 0), x0(&w, 1));
        run(&mut w, 14.0);
        assert!(x0(&w, 0) > a + 4.0, "the stronger side stayed put: {a} -> {}", x0(&w, 0));
        assert!(x0(&w, 1) > b + 2.0, "the weaker side didn't give ground: {b} -> {}", x0(&w, 1));
    }

    #[test]
    fn a_machine_gun_keeps_firing_where_the_enemy_went_to_ground() {
        let mut w = World::new();
        w.spawn(Kind::MgNest, 0, Vec2::new(400.0, 500.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(450.0, 500.0), -Vec2::X);
        w.units[1].hp = 1e6;
        run(&mut w, 1.0);
        assert!(w.units[0].aim != NO_SPOT, "never took aim");
        // Gone behind a wall.
        w.walls.paint_line(Vec2::new(446.0, 490.0), Vec2::new(446.0, 510.0), 1.0, Tile::Wall);
        w.units[1].pos = Vec2::new(449.0, 500.0);
        w.units[1].cooldown = 1e9;
        let hp = |w: &World| (0..w.walls.tile.len()).filter(|&i| w.walls.tile[i] == 1).map(|i| w.walls.hp_frac(i)).sum::<f32>();
        let before = hp(&w);
        run(&mut w, 2.5);
        assert!(hp(&w) < before, "no fire on the wall it went behind");
    }

    #[test]
    fn snipers_pass_over_a_tank_for_a_rocket_soldier() {
        let mut w = World::new();
        w.spawn(Kind::Sniper, 0, Vec2::new(300.0, 500.0), Vec2::X);
        w.spawn(Kind::Tank, 1, Vec2::new(370.0, 500.0), -Vec2::X);
        w.spawn(Kind::Rocket, 1, Vec2::new(395.0, 510.0), -Vec2::X);
        for u in &mut w.units {
            u.hp = 1e6;
            u.omni = true;
        }
        run(&mut w, 1.0);
        let t = w.units[0].target;
        assert!(t != NONE && w.units[t as usize].kind == Kind::Rocket, "sniper went after {:?}", w.units.get(t as usize).map(|u| u.kind));
    }

    #[test]
    fn a_wrecked_tank_goes_back_to_an_engineer() {
        let mut w = World::new();
        w.spawn(Kind::Engineer, 0, Vec2::new(300.0, 500.0), Vec2::X);
        w.spawn(Kind::Tank, 0, Vec2::new(380.0, 500.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(700.0, 500.0), -Vec2::X);
        w.units[1].hp = w.units[1].kind.stats().hp * 0.2;
        run(&mut w, 30.0);
        let tank = w.units.iter().find(|u| u.kind == Kind::Tank).unwrap();
        let eng = w.units.iter().find(|u| u.kind == Kind::Engineer).unwrap();
        assert!(tank.pos.distance(eng.pos) < 15.0, "tank at {} engineer at {}", tank.pos, eng.pos);
        assert!(tank.hp > tank.kind.stats().hp * 0.3, "not patched up: {}", tank.hp);
    }
}
