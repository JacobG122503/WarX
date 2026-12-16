//! Zeus: a giant on a storm cloud who throws thunderbolts
//! that explode and jump from man to man. He calls storms down on crowds, throws
//! back whoever gets close with a thunderclap, and rides the lightning to fights
//! far away and over walls. Lightning heals him.

use super::*;

/// Thunderbolts: how many more enemies one jumps to, how far, and for how much.
const CHAIN: usize = 6;
const CHAIN_REACH: f32 = 9.0;
const CHAIN_DMG: f32 = 190.0;

/// A storm is called on a crowd this thick (enemies in an 8 m square).
const STORM_CROWD: usize = 8;
pub(super) const STORM_COOLDOWN: f32 = 13.0;
const STORM_RADIUS: f32 = 18.0;
const STORM_SECS: f32 = 5.0;
/// Seconds between strikes, and what each does.
const STORM_EVERY: f32 = 0.15;
const STRIKE_RADIUS: f32 = 3.2;
const STRIKE_DMG: f32 = 320.0;

/// Thunderclap: goes off with this many enemies this close.
const CLAP_CROWD: usize = 3;
const CLAP_NEAR: f32 = 4.0;
const CLAP_RADIUS: f32 = 8.0;
const CLAP_DMG: f32 = 150.0;
const CLAP_PUSH: f32 = 38.0;
pub(super) const CLAP_COOLDOWN: f32 = 2.5;

/// With nobody around for this long he rides the lightning, this far at a time.
const RIDE_IDLE: f32 = 1.5;
pub(super) const RIDE_MAX: f32 = 120.0;
/// After a ride he throws nothing, and rides nowhere, for this long.
pub(super) const RIDE_REST: f32 = 0.8;
/// He walks around a wall if that takes him at most this many times the
/// straight distance, and a few steps. Otherwise he rides over it.
const DETOUR: f32 = 1.3;
const DETOUR_STEPS: f32 = 10.0;

/// Lightning striking around `pos` for a while.
pub(super) struct Storm {
    pos: Vec2,
    team: u8,
    left: f32,
    next: f32,
    /// The player called it.
    own: bool,
}

/// Bright, tinted with the team's color.
fn bolt_color(team: u8) -> [f32; 3] {
    let c = team_lightning(team);
    [c[0] * 0.5 + 0.35, c[1] * 0.5 + 0.35, c[2] * 0.5 + 0.45]
}

/// The way for him to walk to within `near` of something `d` away along `dir`:
/// straight there, or around what's in between. None if neither will do.
fn path(c: &Ctx, u: &Unit, way: Option<usize>, dir: Vec2, d: f32, near: f32) -> Option<Vec2> {
    if squads::walkable(c.walls, u.pos, u.pos + dir * (d - near)) {
        return Some(dir);
    }
    let way = way?;
    let walk = c.flow.dist_at(way, u.pos);
    if walk == UNREACHABLE || walk as f32 > d * DETOUR + DETOUR_STEPS {
        return None;
    }
    c.flow.dir(way, u.pos, c.walls)
}

/// Open ground at `p`, or as close to it as there is.
pub(super) fn landing(i: usize, c: &Ctx, p: Vec2, radius: f32) -> Option<Vec2> {
    let open = |q: &Vec2| {
        let room = Vec2::splat(radius + 0.5);
        q.cmpge(room).all()
            && q.cmple(Vec2::splat(c.walls.size()) - room).all()
            && c.walls.collide(*q, *q, radius + 0.2).1.is_none()
            && outside_buildings(i, c, *q, radius) == *q
    };
    (0..500).map(|k| p + Vec2::from_angle(k as f32 * 2.399_963) * 0.9 * (k as f32).sqrt()).find(open)
}

/// `special`: seconds until he can call the next storm. `idle`: how long
/// nobody has been around. `rate`: seconds until the next thunderclap.
pub(super) fn think(i: usize, c: &Ctx, ev: &mut Vec<Ev>) -> Unit {
    let u = &c.units[i];
    let mut n = *u;
    let s = u.kind.stats();
    let dt = c.dt;
    let enemies = c.present & !(1u8 << u.team);
    n.cooldown -= dt;
    n.special -= dt;
    n.rate -= dt;
    n.retarget -= dt;
    n.flash = (n.flash - dt * 3.5).max(0.0);
    n.hit = (n.hit - dt * 5.0).max(0.0);
    n.alert = (n.alert - dt * 1.2).max(0.0);
    n.flags &= !(F_ENGAGED | F_HEALING | F_HOLD);
    if n.hp > 0.0 {
        n.hp = (n.hp + s.regen * dt).min(s.hp);
    }
    let post = guard_post(c, u, &mut n);

    let valid = |t: u32| c.units.get(t as usize).is_some_and(|o| o.hp > 0.0 && o.team != u.team);
    let mut tgt = if valid(n.target) { n.target } else { NONE };
    // A new one for every bolt: the thicker the crowd the better.
    if (tgt == NONE && n.idle == 0.0 || n.retarget <= 0.0 || tgt != NONE && n.cooldown <= 0.0) && enemies != 0 {
        n.retarget = 0.15;
        hear(i, c, &mut n);
        let known = n.known();
        let mut checks = 0;
        let spread = c.time.to_bits() ^ u.seed as u32;
        let cost = |j: u32, d2: f32| {
            let o = &c.units[j as usize];
            let thin = 8.0 - (c.tgrid.crowd(o.pos, o.team as usize) as f32).min(8.0);
            let dice = ((j ^ spread).wrapping_mul(0x9E37_79B1) >> 24) as f32 / 32.0;
            (d2.sqrt() + thin * 2.5 + dice).powi(2)
        };
        let sight = post.map_or(s.acquire, |flag| s.acquire.min(watch_reach(c, u, flag)));
        let (j, _) = c.tgrid.best_by(c.units, u.pos, sight, enemies, false, cost, |j, d2| {
            if !may_engage(c, u, post, j) || !worth_it(c, u, j, d2) {
                return false;
            }
            if known & (1 << c.units[j as usize].team) != 0 {
                return true;
            }
            checks += 1;
            checks <= 5 && c.walls.los(u.pos, c.units[j as usize].pos)
        });
        tgt = j;
        if j != NONE {
            n.retarget = 0.4;
        }
        if j != NONE && c.units[j as usize].kind != Kind::Scout {
            learn(&mut n, 1 << c.units[j as usize].team);
        }
    }
    n.target = tgt;

    let edge = |p: Vec2| p.clamp(Vec2::splat(s.radius), Vec2::splat(c.walls.size() - s.radius));
    let known = n.known() & c.foes[u.team as usize];
    let way = match post {
        Some(_) => Some(TO_FLAG + u.team as usize).filter(|w| c.flow.ready & (1 << w) != 0),
        None => c.flow.way(u.team as usize, known, c.foes[u.team as usize], u.pos),
    };
    let mut desired = Vec2::ZERO;
    // Where the lightning should take him, if anywhere.
    let mut ride = None;
    if tgt != NONE {
        n.idle = 0.0;
        let tu = &c.units[tgt as usize];
        let delta = tu.pos - u.pos;
        let d = delta.length().max(1e-4);
        n.dir = u.dir.lerp(delta / d, (dt * 8.0).min(1.0)).try_normalize().unwrap_or(delta / d);
        if d <= s.range {
            n.flags |= F_ENGAGED;
            if n.special <= 0.0 && c.tgrid.crowd(tu.pos, tu.team as usize) >= STORM_CROWD {
                ev.push(Ev::Storm { pos: tu.pos, team: u.team });
                n.special = STORM_COOLDOWN;
                n.flash = 1.0;
                n.cooldown = n.cooldown.max(0.5);
            } else if n.cooldown <= 0.0 {
                ev.push(Ev::Thunderbolt { shooter: i as u32, target: tgt, at: tu.pos });
                n.cooldown = s.cooldown;
                n.flash = 1.0;
            }
        }
        // Strides on while he throws, up to a comfortable distance.
        if d > s.range * 0.45 {
            match path(c, u, way, delta / d, d, s.range * 0.45) {
                Some(dir) => desired = dir * s.speed * if d <= s.range { 0.6 } else { 1.0 },
                // In range he can stay where he is and throw over the wall.
                None if d > s.range => ride = Some(u.pos + delta / d * (d - s.range * 0.6)),
                None => {}
            }
        }
    } else {
        n.idle += dt;
        let goal = match post {
            Some(flag) if u.slot == NO_POST => Some((flag, 10.0)),
            Some(_) => Some((u.slot, 0.5)),
            None => nearest_enemy_army(c.centroids, known, u.pos).map(|p| (p, s.range * 0.6)),
        };
        if let Some((to, near)) = goal {
            let delta = to - u.pos;
            let d = delta.length();
            if d > near {
                let dir = delta / d;
                n.dir = dir;
                let path = path(c, u, way, dir, d, near);
                desired = path.unwrap_or(Vec2::ZERO) * s.speed * ((d - near) / 2.0).min(1.0);
                if n.idle > RIDE_IDLE && (d - near > 25.0 || path.is_none()) {
                    ride = Some(u.pos + dir * (d - near).min(RIDE_MAX));
                }
            }
        }
    }
    if let Some(to) = ride.filter(|_| n.cooldown <= 0.0).and_then(|p| landing(i, c, edge(p), s.radius)) {
        n.idle = 0.0;
        n.cooldown = RIDE_REST;
        n.pos = to;
        n.vel = Vec2::ZERO;
        n.was = Look { pos: n.pos, ..n.was };
        n.flash = 1.0;
        ev.push(Ev::Ride { from: u.pos, to, team: u.team });
        return n;
    }

    if n.rate <= 0.0 && enemies != 0 {
        let mut close = 0;
        let (cx, cy) = Walls::cell_of(u.pos);
        let r = (CLAP_NEAR / CELL) as i32 + 1;
        for y in (cy - r).max(0)..=(cy + r).min(c.walls.w as i32 - 1) {
            for x in (cx - r).max(0)..=(cx + r).min(c.walls.w as i32 - 1) {
                for &j in c.cgrid.cell(y as usize * c.walls.w + x as usize) {
                    let o = &c.units[j as usize];
                    close += (o.team != u.team && !o.kind.is_static() && o.pos.distance_squared(u.pos) < CLAP_NEAR * CLAP_NEAR) as usize;
                }
            }
        }
        if close >= CLAP_CROWD {
            ev.push(Ev::Clap { shooter: i as u32 });
            n.rate = CLAP_COOLDOWN;
            n.flash = 1.0;
        }
    }

    n.vel = u.vel.lerp(desired, 1.0 - (-dt * 6.0).exp());
    let p = outside_buildings(i, c, edge(u.pos + n.vel * dt), s.radius);
    n.pos = c.walls.collide(u.pos, p, s.radius).0;
    n
}

impl World {
    fn arc(&mut self, from: Vec2, to: Vec2, team: u8, width: f32, dur: f32) {
        if self.tracers.len() < MAX_TRACERS {
            self.tracers.push(Tracer {
                from,
                to,
                t: 0.0,
                dur,
                target: NONE,
                dmg: 0.0,
                team,
                wall: NONE,
                width,
                color: bolt_color(team),
                len: 0.0,
                splash: 0.0,
                pierce: 0.0,
                scout: false,
                style: 4,
                live: false,
                own: false,
                lethal: false,
            });
        }
    }

    /// The flash and sparks where a bolt lands.
    pub(super) fn bolt_fx(&mut self, at: Vec2, radius: f32, team: u8) {
        let c = bolt_color(team);
        let glow = |size: f32, life: f32, k: f32| Particle {
            pos: at,
            vel: Vec2::ZERO,
            life,
            max_life: life,
            size,
            grow: size * 1.5,
            drag: 0.0,
            color: [c[0] * k, c[1] * k, c[2] * k, 1.0],
            kind: PKind::Glow,
        };
        self.fx.spawn(glow(radius * 0.8, 0.18, 1.0));
        self.fx.spawn(Particle { kind: PKind::Ring, grow: radius * 5.0, ..glow(radius * 0.4, 0.28, 0.35) });
        for _ in 0..10 {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let sp = rr(&mut self.rng, 6.0, 20.0);
            let life = rr(&mut self.rng, 0.15, 0.4);
            self.fx.spawn(Particle { pos: at, vel: Vec2::from_angle(a) * sp, size: 0.13, grow: 0.0, drag: 4.0, kind: PKind::Spark, ..glow(0.0, life, 0.8) });
        }
        for _ in 0..3 {
            let v = Vec2::new(rr(&mut self.rng, -1.0, 1.0), rr(&mut self.rng, -1.0, 1.0));
            self.fx.spawn(Particle { pos: at + v * 0.5, vel: v, size: radius * 0.3, grow: radius * 0.3, drag: 1.0, color: [0.30, 0.30, 0.33, 0.35], kind: PKind::Smoke, ..glow(0.0, 1.1, 1.0) });
        }
        let (rot, seed) = (self.rng.f32() * 6.28, self.rng.f32());
        self.fx.decal(Decal { pos: at, size: radius * 0.8, rot, color: [0.06, 0.06, 0.07, 0.55], kind: 2, seed });
    }

    /// Throw one at `t`, or at the spot `at` if that's nobody.
    pub(super) fn thunderbolt(&mut self, s: usize, t: u32, at: Vec2) {
        let su = self.units[s];
        let tu = self.units.get(t as usize);
        let st = su.kind.stats();
        if su.hp <= 0.0 || tu.is_some_and(|tu| tu.hp <= 0.0) {
            return;
        }
        let at = tu.map_or(at, |tu| tu.pos);
        let dir = (at - su.pos).normalize_or(su.dir);
        let hand = su.pos + dir * st.radius * 1.2 + Vec2::new(-dir.y, dir.x) * st.radius * 0.7;
        self.arc(hand, at, su.team, 0.24, 0.42);
        self.sound(at, SoundKind::Thunder);
        self.blast(at, st.splash, st.damage, su.team, st.pierce, t, Hit::Bolt);

        // On from man to man.
        let mut struck = vec![t];
        let mut from = at;
        let foes = self.present & !(1 << su.team);
        for _ in 0..CHAIN {
            let (j, _) = self.tgrid.nearest(&self.units, from, CHAIN_REACH, foes, false, |j, _| self.units[j as usize].hp > 0.0 && !struck.contains(&j));
            if j == NONE {
                break;
            }
            struck.push(j);
            let o = self.units[j as usize];
            let armor = o.kind.stats().armor * (1.0 - st.pierce);
            self.arc(from, o.pos, su.team, 0.14, 0.36);
            self.damage_unit(j as usize, CHAIN_DMG * (1.0 - armor), su.team, (o.pos - from).normalize_or_zero(), Hit::Bolt);
            from = o.pos;
        }
    }

    pub(super) fn call_storm(&mut self, pos: Vec2, team: u8) {
        self.storms.push(Storm { pos, team, left: STORM_SECS, next: 0.4, own: self.by_player });
        self.sound(pos, SoundKind::Thunder);
    }

    pub(super) fn run_storms(&mut self, dt: f32) {
        let mut storms = std::mem::take(&mut self.storms);
        for storm in &mut storms {
            self.by_player = storm.own;
            storm.left -= dt;
            storm.next -= dt;
            // Dark clouds rolling over the spot.
            if self.rng.f32() < dt * 14.0 {
                let a = self.rng.f32() * std::f32::consts::TAU;
                let off = Vec2::from_angle(a) * STORM_RADIUS * self.rng.f32().sqrt();
                let vel = Vec2::new(-off.y, off.x) * 0.12;
                self.fx.spawn(Particle { pos: storm.pos + off, vel, life: 2.0, max_life: 2.0, size: 5.0, grow: 1.0, drag: 0.0, color: [0.09, 0.10, 0.14, 0.38], kind: PKind::Smoke });
            }
            while storm.next <= 0.0 {
                storm.next += STORM_EVERY;
                let a = self.rng.f32() * std::f32::consts::TAU;
                let spot = storm.pos + Vec2::from_angle(a) * STORM_RADIUS * self.rng.f32().sqrt();
                // It finds whoever is near where it comes down.
                let foes = self.present & !(1 << storm.team);
                let (j, _) = self.tgrid.nearest(&self.units, spot, 7.0, foes, false, |j, _| self.units[j as usize].hp > 0.0);
                let at = if j == NONE { spot } else { self.units[j as usize].pos };
                let sky = at + Vec2::new(rr(&mut self.rng, -5.0, 5.0), -26.0);
                self.arc(sky, at, storm.team, 0.24, 0.42);
                self.sound(at, SoundKind::Thunder);
                self.blast(at, STRIKE_RADIUS, STRIKE_DMG, storm.team, 0.5, NONE, Hit::Bolt);
            }
        }
        self.by_player = false;
        storms.retain(|s| s.left > 0.0);
        storms.append(&mut self.storms);
        self.storms = storms;
    }

    pub(super) fn thunderclap(&mut self, s: usize) {
        let su = self.units[s];
        if su.hp <= 0.0 {
            return;
        }
        self.sound(su.pos, SoundKind::Slam);
        self.bolt_fx(su.pos, CLAP_RADIUS * 0.8, su.team);
        let (cx, cy) = Walls::cell_of(su.pos);
        let r = (CLAP_RADIUS / CELL) as i32 + 1;
        let mut hits = Vec::new();
        for y in (cy - r).max(0)..=(cy + r).min(self.walls.w as i32 - 1) {
            for x in (cx - r).max(0)..=(cx + r).min(self.walls.w as i32 - 1) {
                for &j in self.cgrid.cell(y as usize * self.walls.w + x as usize) {
                    let o = &self.units[j as usize];
                    let d = o.pos.distance(su.pos);
                    if o.team != su.team && o.hp > 0.0 && d < CLAP_RADIUS {
                        hits.push((j as usize, (o.pos - su.pos).normalize_or(su.dir), 1.0 - d / CLAP_RADIUS));
                    }
                }
            }
        }
        for (j, away, k) in hits {
            let o = &mut self.units[j];
            if !o.kind.is_machine() {
                o.vel += away * CLAP_PUSH * (0.4 + 0.6 * k);
                o.squad = NONE;
            }
            let armor = o.kind.stats().armor * 0.5;
            self.damage_unit(j, CLAP_DMG * (1.0 - armor), su.team, away, Hit::Bolt);
        }
    }

    /// Up in one bolt and down in another.
    pub(super) fn ride(&mut self, from: Vec2, to: Vec2, team: u8) {
        for p in [from, to] {
            self.arc(p + Vec2::new(3.0, -28.0), p, team, 0.34, 0.5);
            self.bolt_fx(p, 4.0, team);
        }
        self.sound(to, SoundKind::Thunder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(w: &mut World, secs: f32) {
        (0..(secs * 60.0) as usize).for_each(|_| w.step(1.0 / 60.0));
    }
    fn crowd(w: &mut World, kind: Kind, at: Vec2, n: usize) {
        for k in 0..n * n {
            assert!(w.spawn(kind, 1, at + Vec2::new((k % n) as f32, (k / n) as f32) * 1.4, -Vec2::X));
        }
    }
    fn zeus(w: &World) -> &Unit {
        w.units.iter().find(|u| u.kind == Kind::Zeus).expect("alive")
    }

    #[test]
    fn one_thunderbolt_takes_down_several() {
        let mut w = World::new();
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        // Too thin a line for a storm.
        for k in 0..7 {
            w.spawn(Kind::Infantry, 1, Vec2::new(350.0, 280.0 + k as f32 * 6.0), -Vec2::X);
        }
        for _ in 0..180 {
            w.step(1.0 / 60.0);
            if w.team_total(1) < 7 {
                break;
            }
        }
        assert!(w.storms.is_empty());
        assert!(w.team_total(1) <= 3, "{} of 7 left after the first bolt", w.team_total(1));
    }

    #[test]
    fn storms_break_crowds_even_behind_walls() {
        let mut w = World::new();
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.walls.paint_line(Vec2::new(340.0, 250.0), Vec2::new(340.0, 350.0), 1.0, crate::sim::Tile::Wall);
        crowd(&mut w, Kind::Heavy, Vec2::new(360.0, 290.0), 14);
        let mut stormed = false;
        for _ in 0..60 * 20 {
            w.step(1.0 / 60.0);
            stormed |= !w.storms.is_empty();
        }
        assert!(stormed);
        assert!(w.team_total(1) < 60, "{} of 196 left", w.team_total(1));
        zeus(&w);
    }

    #[test]
    fn a_thunderclap_throws_back_whoever_gets_close() {
        let mut w = World::new();
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        for k in 0..6 {
            w.spawn(Kind::Tank, 1, Vec2::new(340.0, 280.0 + k as f32 * 8.0), Vec2::X);
            w.spawn(Kind::Heavy, 1, Vec2::new(300.0, 300.0) + Vec2::from_angle(k as f32) * 3.0, Vec2::X);
        }
        w.units[0].rate = 0.0;
        w.units[0].cooldown = 9.0;
        w.units[0].special = 9.0;
        run(&mut w, 0.5);
        let at = zeus(&w).pos;
        let heavies: Vec<f32> = w.units.iter().filter(|u| u.kind == Kind::Heavy).map(|u| u.pos.distance(at)).collect();
        assert!(heavies.len() >= 4 && heavies.iter().all(|d| *d > 4.5), "{heavies:?}");
    }

    #[test]
    fn lightning_only_makes_him_stronger_and_blades_dont_take_his_soul() {
        let mut w = World::new();
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.units[0].hp = 1000.0;
        w.damage_unit(0, 400.0, 1, Vec2::X, Hit::Bolt);
        assert!(w.units[0].hp > 1000.0);

        let mut w = World::new();
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Shardbearer, 1, Vec2::new(302.0, 300.0), -Vec2::X);
        run(&mut w, 2.0);
        zeus(&w);
    }

    /// Runs the battle, checking he's never in a wall. Returns how often he
    /// rode the lightning.
    fn rides(w: &mut World, secs: f32) -> usize {
        let mut rides = 0;
        for _ in 0..(secs * 60.0) as usize {
            let from = zeus(w).pos;
            w.step(1.0 / 60.0);
            let to = zeus(w).pos;
            assert!(!blocks_move(w.walls.at(to)), "in a wall at {to}");
            if from.distance(to) > 1.0 {
                rides += 1;
            } else {
                assert!(squads::walkable(&w.walls, from, to));
            }
        }
        rides
    }

    #[test]
    fn walls_stop_him_unless_he_rides_over_them() {
        // Shut in with no enemy in range: he rides out.
        let mut w = World::new();
        for (a, b) in [((280.0, 280.0), (320.0, 280.0)), ((320.0, 280.0), (320.0, 320.0)), ((320.0, 320.0), (280.0, 320.0)), ((280.0, 320.0), (280.0, 280.0))] {
            w.walls.paint_line(Vec2::from(a), Vec2::from(b), 1.0, crate::sim::Tile::Wall);
        }
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(420.0, 300.0), -Vec2::X);
        assert!(rides(&mut w, 8.0) >= 1);
        assert!(zeus(&w).pos.x > 321.0);

        // Enemies in range over the wall: he throws from where he is.
        let mut w = World::new();
        w.walls.paint_line(Vec2::new(340.0, 100.0), Vec2::new(340.0, 500.0), 1.0, crate::sim::Tile::Wall);
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(380.0, 300.0), -Vec2::X);
        w.units[1].hp = 1e6;
        assert_eq!(rides(&mut w, 8.0), 0);
        assert!(zeus(&w).pos.x < 340.0 && w.units[1].hp < 1e6);

        // A short way around: he walks it.
        let mut w = World::new();
        w.walls.paint_line(Vec2::new(306.0, 292.0), Vec2::new(306.0, 308.0), 1.0, crate::sim::Tile::Wall);
        w.spawn(Kind::Zeus, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(410.0, 300.0), -Vec2::X);
        w.units[1].hp = 1e6;
        assert_eq!(rides(&mut w, 12.0), 0);
        assert!(zeus(&w).pos.x > 320.0);
    }

    #[test]
    fn he_gets_into_a_fort_and_takes_the_flag() {
        let mut w = World::new();
        w.place_fort(crate::sim::forts::Fort::Advanced, crate::sim::forts::Gate::Down, 1, Vec2::splat(512.0));
        w.remove_units(|u| u.kind != Kind::Flag);
        w.spawn(Kind::Zeus, 0, Vec2::new(512.0, 760.0), -Vec2::Y);
        // The flag is all there is, and it keeps its garrison out of this.
        let n = rides(&mut w, 60.0);
        assert!(n >= 1 && w.team_total(1) == 0, "{n} rides, at {}", zeus(&w).pos);
    }

    #[test]
    fn he_rides_the_lightning_to_a_far_fight() {
        let mut w = World::new();
        w.spawn(Kind::Zeus, 0, Vec2::new(60.0, 60.0), Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(900.0, 900.0), Vec2::X);
        run(&mut w, 25.0);
        assert!(w.units.iter().all(|u| u.kind != Kind::Barracks) || zeus(&w).pos.distance(Vec2::splat(900.0)) < 100.0);
    }
}
