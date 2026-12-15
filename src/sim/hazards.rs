//! Fire and mines: flamethrowers, the ground they leave burning, and landmines.

use super::*;

/// How far off the aim the flames spread, radians.
const FLAME_SPREAD: f32 = 0.22;
/// Burning ground: how long it burns, how big a patch, and how much it hurts
/// enemies standing in it, per second.
const FIRE_LIFE: f32 = 5.0;
const FIRE_RADIUS: f32 = 1.4;
const BURN: f32 = 35.0;
/// Patches closer together than this burn as one.
const FIRE_MERGE: f32 = 1.2;
const MOST_FIRES: usize = 3000;
/// Burning ground hurts every so many steps.
const BURN_EVERY: u64 = 6;

/// A landmine goes off under an enemy this close (beyond its body), m.
const MINE_TRIGGER: f32 = 0.6;
const MINE_RADIUS: f32 = 4.0;
const MINE_DMG: f32 = 260.0;
const MINE_PIERCE: f32 = 0.6;
/// And it tears into a vehicle that drives onto it.
const MINE_HULL_DMG: f32 = 900.0;
/// Mines this close together are one.
const MINE_GAP: f32 = 1.0;

/// Burning ground left by a flamethrower.
#[derive(Clone, Copy)]
pub struct Fire {
    pub pos: Vec2,
    pub team: u8,
    pub life: f32,
}

/// A landmine: goes off under the first enemy of `team` to step on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mine {
    pub pos: Vec2,
    pub team: u8,
}

impl World {
    /// Lay a mine. False if there's no room for one there.
    pub fn place_mine(&mut self, pos: Vec2, team: u8) -> bool {
        if team as usize >= MAX_TEAMS || crate::sim::terrain::outside(self.arena, pos) || blocks_move(self.walls.at(pos)) {
            return false;
        }
        if self.mines.iter().any(|m| m.pos.distance_squared(pos) < MINE_GAP * MINE_GAP) {
            return false;
        }
        self.mines.push(Mine { pos, team });
        self.rev += 1;
        true
    }

    /// Everyone in the flames from `s`'s nozzle, `aim` the way it points: one
    /// lick of a stream of them.
    pub(super) fn flame(&mut self, s: usize, aim: Vec2) {
        let su = self.units[s];
        if su.hp <= 0.0 || !aim.is_finite() {
            return;
        }
        let st = su.kind.stats();
        // One roar for a stream of licks.
        if su.burst_left + 1 >= st.burst || self.by_player && self.rng.f32() < 0.2 {
            self.sound(su.pos, SoundKind::Flame);
        }
        let muzzle = muzzle_of(&su);
        // As far as the first wall or tree.
        let mut reach = st.range;
        let mut d = 0.0;
        while d < st.range {
            let (x, y) = Walls::cell_of(muzzle + aim * d);
            if self.walls.in_bounds(x, y) && blocks_los(self.walls.get(x, y)) {
                reach = d;
                self.apply(Ev::Wall { cell: (y as usize * self.walls.w + x as usize) as u32, dmg: st.wall_damage, pos: muzzle + aim * d });
                break;
            }
            d += CELL * 0.25;
        }
        let wide = FLAME_SPREAD.tan();
        let end = muzzle + aim * reach;
        let pad = Vec2::splat(reach * wide + 2.0);
        let ((x0, y0), (x1, y1)) = (Walls::cell_of(muzzle.min(end) - pad), Walls::cell_of(muzzle.max(end) + pad));
        let mut hit = Vec::new();
        for y in y0.max(0)..=y1.min(self.walls.w as i32 - 1) {
            for x in x0.max(0)..=x1.min(self.walls.w as i32 - 1) {
                for &j in self.cgrid.cell(y as usize * self.walls.w + x as usize) {
                    let Some(u) = self.units.get(j as usize) else { continue };
                    if u.team == su.team || u.hp <= 0.0 || u.flags & F_AIR != 0 {
                        continue;
                    }
                    let r = u.kind.stats().radius;
                    let rel = u.pos - muzzle;
                    let along = rel.dot(aim);
                    if along < -r || along > reach + r || rel.perp_dot(aim).abs() > along.max(0.0) * wide + r + 0.25 {
                        continue;
                    }
                    if along > 2.0 && !self.walls.los(muzzle, u.pos) {
                        continue;
                    }
                    hit.push(j as usize);
                }
            }
        }
        for j in hit {
            let armor = self.units[j].kind.stats().armor * (1.0 - st.pierce);
            let dmg = st.damage * (1.0 - armor) * rr(&mut self.rng, 0.85, 1.15);
            self.damage_unit(j, dmg, su.team, aim, Hit::Fire);
        }
        // The ground catches.
        if self.rng.f32() < 0.6 {
            let side = aim.perp() * rr(&mut self.rng, -1.0, 1.0) * reach * wide * 0.7;
            let at = muzzle + aim * reach * rr(&mut self.rng, 0.5, 1.0) + side;
            self.light(at, su.team);
        }
        // The jet itself, nozzle to end, until the next lick takes over.
        let steps = (reach / 0.9).ceil().max(1.0) as usize;
        for j in 0..steps {
            let at = (j as f32 + self.rng.f32()) / steps as f32;
            let dir = Vec2::from_angle(rr(&mut self.rng, -FLAME_SPREAD, FLAME_SPREAD) * 0.4 * at).rotate(aim);
            let heat = rr(&mut self.rng, 0.8, 1.1) * (1.0 - at * 0.3);
            self.fx.spawn(Particle {
                pos: muzzle + dir * reach * at,
                vel: dir * 9.0 + su.vel,
                life: 0.13,
                max_life: 0.13,
                size: 0.2 + at * reach * wide * 0.55,
                grow: 1.0,
                drag: 0.0,
                color: [0.85 * heat, 0.45 * heat, 0.12 * heat, 1.0],
                kind: PKind::Glow,
            });
        }
        // Tongues of flame thrown out to where it reaches, a hot core and a
        // ragged, darker edge.
        for k in 0..6 {
            let dir = Vec2::from_angle(rr(&mut self.rng, -FLAME_SPREAD, FLAME_SPREAD) * 0.75).rotate(aim);
            let heat = rr(&mut self.rng, 0.7, 1.2);
            let core = k < 3;
            let life = rr(&mut self.rng, 0.3, 0.45);
            // Spread along the stream, so it runs all the way from the nozzle.
            let start = if k == 0 { 0.0 } else { self.rng.f32().powi(2) * 0.8 };
            // Little drag, so they spread evenly along it; over its life one
            // goes about 0.34 of its speed.
            let speed = reach * (1.0 - start) / 0.34 * rr(&mut self.rng, 0.8, 1.05);
            let size = if core { rr(&mut self.rng, 0.18, 0.28) } else { rr(&mut self.rng, 0.3, 0.45) } * (1.0 + start * 1.5);
            self.fx.spawn(Particle {
                pos: muzzle + dir * reach * start,
                vel: dir * speed + su.vel,
                life,
                max_life: life,
                size,
                grow: if core { 2.0 } else { 3.6 },
                drag: 0.6,
                color: if core {
                    [0.95 * heat, 0.55 * heat, 0.16 * heat, 1.0]
                } else {
                    [0.7 * heat, 0.22 * heat, 0.04 * heat, 1.0]
                },
                kind: PKind::Glow,
            });
        }
        if self.rng.f32() < 0.35 {
            self.fx.spawn(Particle {
                pos: end,
                vel: aim * 1.5 + Vec2::new(0.0, -1.0),
                life: 1.4,
                max_life: 1.4,
                size: 0.6,
                grow: 1.4,
                drag: 1.0,
                color: [0.16, 0.14, 0.13, 0.45],
                kind: PKind::Smoke,
            });
        }
    }

    /// Set the ground at `at` burning, or keep it burning.
    fn light(&mut self, at: Vec2, team: u8) {
        if blocks_move(self.walls.at(at)) || self.walls.at(at) == crate::sim::Tile::Ford as u8 {
            return;
        }
        if let Some(f) = self.fires.iter_mut().find(|f| f.pos.distance_squared(at) < FIRE_MERGE * FIRE_MERGE) {
            f.life = FIRE_LIFE;
            return;
        }
        if self.fires.len() >= MOST_FIRES {
            return;
        }
        self.fires.push(Fire { pos: at, team, life: FIRE_LIFE });
        self.fx.decal(Decal {
            pos: at,
            size: FIRE_RADIUS * 1.7,
            rot: self.rng.f32() * 6.28,
            color: [0.06, 0.05, 0.04, 0.5],
            kind: 2,
            seed: self.rng.f32(),
        });
    }

    /// Burning ground burns down, and burns enemies standing in it.
    pub(super) fn run_fires(&mut self, dt: f32) {
        if self.fires.is_empty() {
            return;
        }
        for f in &mut self.fires {
            f.life -= dt;
        }
        self.fires.retain(|f| f.life > 0.0);
        let burn = self.tick % BURN_EVERY == 0;
        // However many fires, about as many flames in all.
        let busy = (300.0 / self.fires.len() as f32).min(1.0) * self.grain;
        for k in 0..self.fires.len() {
            let f = self.fires[k];
            let dying = (f.life / 1.5).min(1.0);
            if self.rng.f32() < 0.9 * busy * dying {
                let at = f.pos + Vec2::from_angle(self.rng.f32() * TAU) * self.rng.f32().sqrt() * FIRE_RADIUS * 0.8;
                let heat = rr(&mut self.rng, 0.6, 1.1) * dying;
                self.fx.spawn(Particle {
                    pos: at,
                    vel: Vec2::new(rr(&mut self.rng, -0.3, 0.3), rr(&mut self.rng, -1.6, -0.6)),
                    life: 0.55,
                    max_life: 0.55,
                    size: rr(&mut self.rng, 0.35, 0.6),
                    grow: 0.8,
                    drag: 0.5,
                    color: [0.9 * heat, 0.32 * heat, 0.06 * heat, 1.0],
                    kind: PKind::Glow,
                });
            }
            if self.rng.f32() < 0.05 * busy {
                self.fx.spawn(Particle {
                    pos: f.pos,
                    vel: Vec2::new(rr(&mut self.rng, -0.3, 0.3), -1.2),
                    life: 2.0,
                    max_life: 2.0,
                    size: 0.5,
                    grow: 1.2,
                    drag: 0.6,
                    color: [0.12, 0.11, 0.10, 0.35],
                    kind: PKind::Smoke,
                });
            }
            if !burn {
                continue;
            }
            let (cx, cy) = Walls::cell_of(f.pos);
            let mut hit = Vec::new();
            for y in (cy - 1).max(0)..=(cy + 1).min(self.walls.w as i32 - 1) {
                for x in (cx - 1).max(0)..=(cx + 1).min(self.walls.w as i32 - 1) {
                    for &j in self.cgrid.cell(y as usize * self.walls.w + x as usize) {
                        let Some(u) = self.units.get(j as usize) else { continue };
                        let r = u.kind.stats().radius;
                        if u.team != f.team && u.hp > 0.0 && u.flags & F_AIR == 0 && u.pos.distance_squared(f.pos) < (FIRE_RADIUS + r).powi(2) {
                            hit.push(j as usize);
                        }
                    }
                }
            }
            for j in hit {
                let armor = self.units[j].kind.stats().armor;
                self.damage_unit(j, BURN * dt * BURN_EVERY as f32 * (1.0 - armor), f.team, Vec2::Y, Hit::Fire);
            }
        }
    }

    /// Mines go off under enemies.
    pub(super) fn run_mines(&mut self) {
        if self.mines.is_empty() {
            return;
        }
        let mut gone: Vec<(usize, usize)> = Vec::new();
        for (k, m) in self.mines.iter().enumerate() {
            let (cx, cy) = Walls::cell_of(m.pos);
            let mut under = None;
            'look: for y in (cy - 1).max(0)..=(cy + 1).min(self.walls.w as i32 - 1) {
                for x in (cx - 1).max(0)..=(cx + 1).min(self.walls.w as i32 - 1) {
                    for &j in self.cgrid.cell(y as usize * self.walls.w + x as usize) {
                        let Some(u) = self.units.get(j as usize) else { continue };
                        let r = u.kind.stats().radius;
                        if u.team != m.team && u.hp > 0.0 && u.flags & F_AIR == 0 && !u.kind.is_static() && u.pos.distance_squared(m.pos) < (r + MINE_TRIGGER).powi(2) {
                            under = Some(j as usize);
                            break 'look;
                        }
                    }
                }
            }
            if let Some(j) = under {
                gone.push((k, j));
            }
        }
        for &(k, j) in gone.iter().rev() {
            let m = self.mines.swap_remove(k);
            self.explode(m.pos, MINE_RADIUS, MINE_DMG, m.team, MINE_PIERCE, NONE);
            let u = self.units[j];
            if u.kind.is_vehicle() && u.hp > 0.0 {
                let armor = u.kind.stats().armor * (1.0 - MINE_PIERCE);
                self.damage_unit(j, MINE_HULL_DMG * (1.0 - armor), m.team, Vec2::Y, Hit::Ranged);
            }
        }
        if !gone.is_empty() {
            self.rev += 1;
        }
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

    #[test]
    fn mines_go_off_under_enemies_only() {
        let mut w = World::new();
        assert!(w.place_mine(Vec2::new(300.0, 300.0), 0));
        assert!(!w.place_mine(Vec2::new(300.3, 300.0), 0), "on top of another");
        // A friend walks over it; an enemy stands still somewhere else.
        w.place_intel = false;
        w.spawn(Kind::Infantry, 0, Vec2::new(296.0, 300.0), Vec2::X);
        w.units[0].cooldown = 1e9;
        w.spawn(Kind::Infantry, 1, Vec2::new(300.0, 340.0), Vec2::X);
        w.units[0].vel = Vec2::X * 3.0;
        for _ in 0..200 {
            w.units[0].pos.x += 0.04;
            w.step(1.0 / 60.0);
        }
        assert_eq!(w.mines.len(), 1, "a friend set it off");
        // An enemy steps on it.
        w.units.iter_mut().find(|u| u.team == 1).unwrap().pos = Vec2::new(300.2, 300.0);
        w.units.retain(|u| u.team == 1);
        w.spawn(Kind::Infantry, 0, Vec2::new(900.0, 900.0), Vec2::X);
        w.recount();
        w.step(1.0 / 60.0);
        assert!(w.mines.is_empty());
        run(&mut w, 0.1);
        assert!(w.units.iter().all(|u| u.team != 1), "it survived");
    }

    #[test]
    fn a_mine_cripples_a_truck() {
        let mut w = World::new();
        w.place_mine(Vec2::new(300.0, 300.0), 0);
        w.spawn(Kind::Infantry, 0, Vec2::new(900.0, 900.0), Vec2::X);
        w.spawn(Kind::MgTruck, 1, Vec2::new(300.5, 300.0), Vec2::X);
        w.step(1.0 / 60.0);
        let truck = w.units.iter().find(|u| u.kind == Kind::MgTruck).map_or(0.0, |u| u.hp);
        assert!(truck < Kind::MgTruck.stats().hp * 0.3, "{truck}");
    }

    #[test]
    fn flamethrowers_burn_a_crowd_and_the_ground_under_it() {
        let mut w = World::new();
        for k in 0..32 {
            w.spawn(Kind::Flamer, 0, Vec2::new(296.0 - (k / 8) as f32 * 1.5, 293.0 + (k % 8) as f32 * 1.6), Vec2::X);
        }
        for k in 0..40 {
            w.spawn(Kind::Infantry, 1, Vec2::new(318.0 + (k / 8) as f32 * 1.4, 293.0 + (k % 8) as f32 * 1.6), -Vec2::X);
        }
        let mut burned = false;
        for _ in 0..30 {
            run(&mut w, 1.0);
            burned |= !w.fires.is_empty();
        }
        assert!(burned);
        let left = |t: u8| w.units.iter().filter(|u| u.team == t).count();
        assert!(left(1) == 0 && left(0) > 3, "{} flamethrowers and {} infantry left", left(0), left(1));
    }

    /// The stream and the fire it starts are where the flamethrower points.
    #[test]
    fn flames_land_in_front() {
        let mut w = World::new();
        w.spawn(Kind::Flamer, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Heavy, 1, Vec2::new(307.0, 300.0), -Vec2::X);
        w.units[1].hp = 1e9;
        run(&mut w, 1.5);
        assert!(!w.fx.particles.is_empty() && !w.fires.is_empty());
        assert!(w.fx.particles.iter().all(|p| p.pos.is_finite()));
        assert!(w.fires.iter().all(|f| f.pos.x > 302.0 && f.pos.x < 312.0 && (f.pos.y - 300.0).abs() < 4.0), "{:?}", w.fires.iter().map(|f| f.pos).collect::<Vec<_>>());
    }

    #[test]
    fn flames_stop_at_walls() {
        let mut w = World::new();
        w.spawn(Kind::Flamer, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(307.0, 300.0), -Vec2::X);
        w.walls.paint_line(Vec2::new(304.0, 290.0), Vec2::new(304.0, 310.0), 1.0, crate::sim::Tile::Wall);
        w.recount();
        w.cgrid.build(&w.units, true);
        for _ in 0..20 {
            w.flame(0, Vec2::X);
        }
        assert_eq!(w.units[1].hp, Kind::Infantry.stats().hp);
    }
}
