//! The troop the player has taken over: what each kind can do, and doing it.
//! Everything goes by the kind's own stats and cooldowns, the same as when it
//! fights by itself; only the decisions and the aim are the player's.

use super::*;

/// The most people one push is passed on by.
const CHAIN: usize = 300;

/// What the player can hold down. What each does depends on the troop.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Fire = 0,
    Alt = 1,
    Q = 2,
    F = 3,
}

/// What the player is doing at the controls.
#[derive(Clone, Copy, Default, Debug)]
pub struct Hands {
    /// Which way to go, at most 1 long.
    pub go: Vec2,
    /// The spot on the map under the cursor.
    pub aim: Vec2,
    /// By `Button`.
    pub held: [bool; 4],
    /// Sprinting.
    pub run: bool,
    /// Flash sees the world the way it looks at Mach 2: he moves through it at
    /// that speed all the time, while it all but stands still.
    pub flashtime: bool,
    /// How many of the player's seconds go by in one of the battle's.
    pub pace: f32,
}

impl Hands {
    fn on(&self, b: Button) -> bool {
        self.held[b as usize]
    }

    pub(super) fn pace(&self) -> f32 {
        self.pace.max(1.0)
    }
}

/// How the player is doing since they took over.
#[derive(Clone, Copy, Default)]
pub struct Score {
    pub kills: u32,
    /// When they last hurt someone (battle time), and whether that was fatal.
    pub hit: Option<(f32, bool)>,
}

impl Score {
    pub(super) fn hit(&mut self, now: f32, killed: bool) {
        self.kills += killed as u32;
        // A kill isn't covered up by whoever else is hit in the same moment.
        let killed = killed || self.hit.is_some_and(|(t, k)| k && now - t < 0.1);
        self.hit = Some((now, killed));
    }
}

pub fn can_control(kind: Kind) -> bool {
    !kind.is_building()
}

/// What each button does for this kind, in the order to list them.
pub fn abilities(kind: Kind) -> &'static [(Button, &'static str)] {
    use Button::*;
    match kind {
        Kind::Infantry => &[(Fire, "Rifle")],
        Kind::Sniper => &[(Fire, "Rifle"), (Alt, "Scope")],
        Kind::Swordsman => &[(Fire, "Sword")],
        Kind::Heavy | Kind::MgNest | Kind::MgTruck => &[(Fire, "Machine gun")],
        Kind::Shotgunner => &[(Fire, "Shotgun")],
        Kind::Flamer => &[(Fire, "Flamethrower")],
        Kind::Carrier => &[(Fire, "Let them out")],
        Kind::Medic => &[(Fire, "Pistol"), (Alt, "Heal")],
        Kind::General => &[(Fire, ".50 pistol")],
        Kind::Scout => &[(Fire, "Pistol"), (Alt, "Binoculars")],
        Kind::Rocket => &[(Fire, "Rocket")],
        Kind::Engineer => &[(Fire, "Pistol"), (Alt, "Repair"), (Q, "Sandbags"), (F, "Wall")],
        Kind::Bomber => &[(Fire, "Detonate")],
        Kind::Tank => &[(Fire, "Cannon")],
        Kind::MortarNest | Kind::MortarTruck => &[(Fire, "Mortar")],
        Kind::Flash => &[(Fire, "Blitz"), (Alt, "Lightning"), (Q, "Infinite mass punch"), (F, "Flashtime")],
        Kind::Reaper => &[(Fire, "Whip-blade"), (Alt, "Grav-boot leap")],
        Kind::Shardbearer => &[(Fire, "Shardblade"), (Alt, "Lunge")],
        Kind::Zeus => &[(Fire, "Thunderbolt"), (Alt, "Storm"), (Q, "Thunderclap"), (F, "Ride the lightning")],
        Kind::Barracks | Kind::Flag => &[],
    }
}

/// How ready that is, 0 to 1.
pub fn charge(u: &Unit, b: Button) -> f32 {
    let s = u.kind.stats();
    let (left, whole) = match (u.kind, b) {
        // Between the shots of a burst isn't reloading.
        (_, Button::Fire) if s.burst > 1 && u.burst_left < s.burst => return 1.0,
        (Kind::Flash, Button::Alt) => (u.special, LIGHTNING_COOLDOWN),
        (Kind::Flash, Button::Q) => (u.rate, IMP_COOLDOWN),
        (Kind::Reaper, Button::Alt) => (u.special, LEAP_COOLDOWN),
        (Kind::Shardbearer, Button::Alt) => (u.special, LUNGE_COOLDOWN),
        (Kind::Zeus, Button::Alt) => (u.special, zeus::STORM_COOLDOWN),
        (Kind::Zeus, Button::Q) => (u.rate, zeus::CLAP_COOLDOWN),
        (Kind::Flash, _) => return 1.0,
        (_, Button::Fire) | (Kind::Zeus, Button::F) => (u.cooldown, s.cooldown),
        _ => return 1.0,
    };
    (1.0 - left / whole).clamp(0.0, 1.0)
}

/// How far what `Fire` does reaches, and how near is too near. None for blades.
pub fn reach(kind: Kind) -> Option<(f32, f32)> {
    let s = kind.stats();
    (!s.melee && s.range > 0.0).then_some((s.min_range, s.range))
}

/// How far off the aim the player's shots go, radians.
pub(super) fn spread(kind: Kind) -> f32 {
    match kind {
        Kind::Sniper => 0.0015,
        Kind::Tank => 0.008,
        Kind::Rocket => 0.012,
        Kind::Infantry => 0.018,
        Kind::Heavy | Kind::MgTruck => 0.045,
        Kind::MgNest => 0.04,
        _ => 0.03,
    }
}

/// Meters from where the player points to still mean whoever is there, and
/// how far off the line bullets still count as meant for someone (radians).
/// Generous, for aiming on a trackpad.
const POINTING_AT: f32 = 3.0;
const IN_LINE: f32 = 0.09;
/// Flash goes for whoever is this close to where he's pointing, this far away.
const BLITZ_PICK: f32 = 5.0;
const BLITZ_REACH: f32 = 35.0;
/// Flash taking it easy, m/s.
const CRUISE: f32 = 40.0;
/// Everyone else sprints at this many times their speed.
const SPRINT: f32 = 1.6;
/// Let go of the trigger for this long, the next burst is a full one, s.
const NEW_BURST: f32 = 0.35;
/// How far the engineer works, and the time between putting down new cells.
const WORK_REACH: f32 = 6.0;
const NEXT_CELL: f32 = 0.35;
/// Mortar trucks only fire at a standstill (m/s).
const PARKED: f32 = 1.0;

/// The enemy closest to `p`, at most `far` from its edge, that `ok` likes.
fn enemy_by(c: &Ctx, team: u8, p: Vec2, far: f32, ok: impl Fn(&Unit) -> bool) -> Option<u32> {
    let biggest = Kind::Barracks.stats().radius;
    let (j, _) = c.tgrid.nearest(c.units, p, far + biggest, c.present & !(1 << team), false, |j, d2| {
        let o = &c.units[j as usize];
        d2 <= (far + o.kind.stats().radius).powi(2) && ok(o)
    });
    (j != NONE).then_some(j)
}

/// Whoever a swing along `aim` would hit first.
fn in_reach(c: &Ctx, u: &Unit, aim: Vec2) -> Option<u32> {
    let s = u.kind.stats();
    enemy_by(c, u.team, u.pos, s.range + s.radius, |o| {
        let to = o.pos - u.pos;
        to.dot(aim) > to.length() * 0.3
    })
}

/// For best_by(): whoever is closest to `p` rather than to the searcher. The
/// constant keeps it looking all the way out.
fn close_to<'a>(c: &'a Ctx, p: Vec2) -> impl Fn(u32, f32) -> f32 + 'a {
    move |j, _| 1e7 + c.units[j as usize].pos.distance_squared(p)
}

/// Who the player means by pointing at `p`, if anyone: the enemy closest to it
/// that this troop can hit from where it is.
fn lock(c: &Ctx, u: &Unit, p: Vec2) -> Option<u32> {
    let s = u.kind.stats();
    let within = |far: f32| move |o: &Unit| o.pos.distance(u.pos) <= far + o.kind.stats().radius;
    match u.kind {
        Kind::Flash => {
            // Or else whoever is nearest to him that way.
            let dir = (p - u.pos).normalize_or(u.dir);
            let that_way = |o: &Unit| (o.pos - u.pos).dot(dir) > o.pos.distance(u.pos) * 0.6;
            enemy_by(c, u.team, p, BLITZ_PICK, within(BLITZ_REACH))
                .or_else(|| enemy_by(c, u.team, p, POINTING_AT, within(LIGHTNING_RANGE)))
                .or_else(|| enemy_by(c, u.team, u.pos, BLITZ_REACH, that_way))
        }
        Kind::Zeus => enemy_by(c, u.team, p, POINTING_AT, within(s.range)),
        Kind::Shardbearer => in_reach(c, u, (p - u.pos).normalize_or(u.dir)).or_else(|| enemy_by(c, u.team, p, POINTING_AT, within(LUNGE_MAX))),
        Kind::Bomber => enemy_by(c, u.team, u.pos, s.range + s.radius, |_| true),
        _ if s.melee => in_reach(c, u, (p - u.pos).normalize_or(u.dir)),
        _ if s.indirect => enemy_by(c, u.team, p, POINTING_AT, |o| (s.min_range..=s.range).contains(&o.pos.distance(u.pos))),
        _ => {
            // Bullets go on past where the player points, and may well meet
            // someone further along. Walls are in the way, though.
            let dir = (p - u.pos).normalize_or(u.dir);
            let near = s.splash > 0.0;
            let mut checks = 0;
            let (j, _) = c.tgrid.best_by(c.units, u.pos, s.range + 3.2, c.present & !(1 << u.team), false, close_to(c, p), |j, _| {
                let o = &c.units[j as usize];
                let to = o.pos - u.pos;
                let r = o.kind.stats().radius;
                let d = to.length();
                let pointed_at = o.pos.distance(p) <= POINTING_AT + r;
                let in_line = !near && to.dot(dir) > 0.0 && to.perp_dot(dir).abs() <= r + d * IN_LINE;
                if d > s.range + r || !(pointed_at || in_line) || checks >= 12 {
                    return false;
                }
                checks += 1;
                c.walls.los(u.pos, o.pos)
            });
            (j != NONE).then_some(j)
        }
    }
}

/// Where to aim to hit `o` on the move.
fn ahead_of(u: &Unit, o: &Unit) -> Vec2 {
    let speed = u.kind.stats().bullet_speed;
    if speed > 0.0 { o.pos + o.vel * (o.pos.distance(u.pos) / speed) } else { o.pos }
}

/// The walls right in front, as wide as the troop itself so it fits through.
fn walls_ahead(c: &Ctx, u: &Unit, aim: Vec2) -> Vec<usize> {
    let s = u.kind.stats();
    let mut cells = Vec::new();
    for side in [0.0, -0.95, 0.95] {
        let from = u.pos + aim.perp() * side * s.radius;
        let steps = ((s.range + s.radius) / (CELL * 0.2)) as usize;
        let first = (0..=steps).map(|k| from + aim * k as f32 * CELL * 0.2).find(|p| blocks_move(c.walls.at(*p)));
        cells.extend(first.map(|p| c.cgrid.cell_index(p)));
    }
    cells.sort_unstable();
    cells.dedup();
    cells
}

fn cut(c: &Ctx, cell: usize, u: &Unit, ev: &mut Vec<Ev>) {
    let dmg = u.kind.stats().wall_damage;
    ev.push(Ev::Wall { cell: cell as u32, dmg, pos: (cell_center(cell, c.walls.w) + u.pos) * 0.5 });
}

/// One step of the troop the player controls, in place of think().
pub(super) fn think(i: usize, c: &Ctx, hands: &Hands, ev: &mut Vec<Ev>) -> Unit {
    let u = &c.units[i];
    let mut n = *u;
    let s = u.kind.stats();
    // By the player's own clock.
    let dt = c.dt * hands.pace();
    let shooter = i as u32;

    n.cooldown = (n.cooldown - dt).max(-1.0);
    n.retarget -= dt;
    n.flash = (n.flash - dt * if u.kind == Kind::Zeus { 3.5 } else { 7.0 }).max(0.0);
    n.hit = (n.hit - dt * 5.0).max(0.0);
    n.alert = (n.alert - dt * 1.2).max(0.0);
    n.idle = 0.0;
    n.squad = NONE;
    n.flags &= F_AIR;
    n.hp = (n.hp + s.regen * c.dt).min(s.hp.max(n.hp));
    // Taken over in the middle of a leap or lunge at someone: see it through.
    let airborne = n.task == TASK_LEAP;
    let lunging = n.task == TASK_LUNGE;
    if airborne || lunging {
        if let Some(t) = c.units.get(u.target as usize) {
            n.dir = (t.pos - u.pos).normalize_or(u.dir);
            n.rate = t.pos.distance(u.pos) - s.radius - t.kind.stats().radius;
        }
    } else if u.kind != Kind::Carrier {
        n.task = TASK_NONE;
    }
    n.target = NONE;
    // `special` and `rate` only mean something for the special ones.
    n.special = if u.kind.is_special() {
        (n.special - dt).max(0.0)
    } else if u.kind == Kind::Carrier {
        n.special
    } else {
        0.0
    };
    if matches!(u.kind, Kind::Flash | Kind::Zeus) {
        n.rate = (n.rate - dt).clamp(0.0, IMP_COOLDOWN);
    }

    if n.retarget <= 0.0 {
        n.retarget = 0.25;
        hear(i, c, &mut n);
        let enemies = c.present & !(1 << u.team);
        if u.kind == Kind::Scout {
            scout_look(c, &mut n, enemies, ev);
            n.task = TASK_NONE;
        } else if enemies & !n.intel != 0 {
            let mut checks = 0;
            let (j, _) = c.tgrid.nearest(c.units, u.pos, s.acquire.min(120.0), enemies & !n.intel, false, |j, _| {
                let o = &c.units[j as usize];
                checks += 1;
                o.kind != Kind::Scout && checks <= 8 && c.walls.los(u.pos, o.pos)
            });
            if j != NONE {
                learn(&mut n, 1 << c.units[j as usize].team);
            }
        }
    }

    let edge = |p: Vec2| p.clamp(Vec2::splat(s.radius), Vec2::splat(c.walls.size() - s.radius));
    if airborne {
        fly(&mut n, edge, dt, ev);
        return n;
    }

    // ---- aim
    let target = if lunging { None } else { lock(c, u, hands.aim) };
    n.target = target.unwrap_or(NONE);
    let mark = target.map_or(hands.aim, |j| ahead_of(u, &c.units[j as usize]));
    let off = mark - u.pos;
    let aim = if off.length() > 0.2 { off.normalize() } else { u.dir };
    if !lunging {
        let quick = if u.kind.is_machine() { 10.0 } else { 30.0 };
        n.dir = u.dir.lerp(aim, 1.0 - (-dt * quick).exp()).try_normalize().unwrap_or(aim);
    }
    let on_aim = n.dir.dot(aim) > 0.96;
    // The very spot pointed at, as far as `range` goes.
    let spot = |range: f32| u.pos + (hands.aim - u.pos).clamp_length_max(range);
    let go = hands.go.clamp_length_max(1.0);
    let pace = s.speed * if hands.run { SPRINT } else { 1.0 };

    // ---- move
    match u.kind {
        Kind::Flash => {
            if let Some(v) = blitz(i, c, &mut n, hands, target, ev) {
                n.vel = v;
            } else {
                // Up to speed in an instant or so, and stopped at once.
                let want = go * if hands.run || hands.flashtime { s.speed } else { CRUISE };
                let quick = if want.length() <= u.vel.length() {
                    25.0
                } else if hands.flashtime {
                    15.0
                } else {
                    5.0
                };
                n.vel = u.vel.lerp(want, 1.0 - (-dt * quick).exp());
                n.pos = edge(u.pos + n.vel * c.dt);
            }
        }
        _ if u.kind.is_static() => n.vel = Vec2::ZERO,
        _ => {
            let desired = if lunging {
                n.dir * LUNGE_SPEED
            } else if u.kind.is_vehicle() {
                trucks::steer(&mut n, go * pace, dt)
            } else {
                go * pace
            };
            let ran_into = travel(i, c, &mut n, desired, true, ev);
            if lunging {
                if let Some(cell) = ran_into {
                    cut(c, cell, &n, ev);
                    n.flash = 1.0;
                }
                n.rate -= LUNGE_SPEED * dt;
                let met = in_reach(c, &n, n.dir).is_some();
                if met || n.rate <= 0.0 {
                    n.task = TASK_NONE;
                    n.vel *= 0.3;
                }
                if met {
                    n.cooldown = 0.0;
                    swing(i, c, &mut n, u.dir, ev);
                }
                return n;
            }
        }
    }

    // ---- act
    match u.kind {
        Kind::Swordsman | Kind::Reaper | Kind::Shardbearer => {
            if hands.on(Button::Alt) && n.special <= 0.0 {
                if u.kind == Kind::Reaper && leap(i, c, &mut n, spot(LEAP_MAX)) {
                    return n;
                }
                if u.kind == Kind::Shardbearer {
                    n.task = TASK_LUNGE;
                    n.target = NONE;
                    n.special = LUNGE_COOLDOWN;
                    n.dir = aim;
                    n.rate = off.length().clamp(LUNGE_MIN, LUNGE_MAX);
                    return n;
                }
            }
            if hands.on(Button::Fire) {
                swing(i, c, &mut n, aim, ev);
            }
        }
        Kind::Bomber => {
            // The cooldown is for those who live to do it again.
            if hands.on(Button::Fire) && n.cooldown <= 0.0 {
                n.task = TASK_DETONATE;
                n.cooldown = s.cooldown;
            }
        }
        Kind::Flash => {
            if hands.on(Button::Alt) && n.special <= 0.0 {
                // At the spot, unless that's where somebody is.
                let at = spot(LIGHTNING_RANGE);
                let target = target.filter(|j| c.units[*j as usize].pos.distance(at) <= BLITZ_PICK + 3.2).unwrap_or(NONE);
                ev.push(Ev::Lightning { shooter, target, at });
                n.special = LIGHTNING_COOLDOWN;
                n.flash = 1.0;
            }
        }
        Kind::Zeus => {
            if hands.on(Button::F) && n.cooldown <= 0.0 {
                if let Some(to) = zeus::landing(i, c, edge(spot(zeus::RIDE_MAX)), s.radius) {
                    n.cooldown = zeus::RIDE_REST;
                    n.pos = to;
                    n.vel = Vec2::ZERO;
                    n.was = Look { pos: to, ..n.was };
                    n.flash = 1.0;
                    ev.push(Ev::Ride { from: u.pos, to, team: u.team });
                    return n;
                }
            }
            if hands.on(Button::Alt) && n.special <= 0.0 {
                ev.push(Ev::Storm { pos: spot(s.range), team: u.team });
                n.special = zeus::STORM_COOLDOWN;
                n.flash = 1.0;
            }
            if hands.on(Button::Q) && n.rate <= 0.0 {
                ev.push(Ev::Clap { shooter });
                n.rate = zeus::CLAP_COOLDOWN;
                n.flash = 1.0;
            }
            if hands.on(Button::Fire) && n.cooldown <= 0.0 {
                ev.push(Ev::Thunderbolt { shooter, target: n.target, at: spot(s.range) });
                n.cooldown = s.cooldown;
                n.flash = 1.0;
                n.flags |= F_ENGAGED;
            }
        }
        Kind::Carrier => {
            let loaded = u.load() > 0;
            if hands.on(Button::Fire) && loaded && n.task != carrier::TASK_UNLOAD {
                n.task = carrier::TASK_UNLOAD;
                n.rate = (u.load() as f32 / 2.0).max(6.0);
                n.special = 1.0;
            }
            if n.task == carrier::TASK_UNLOAD && loaded {
                // By the battle's clock, like everything that comes out of it.
                n.special += c.dt * n.rate;
                let out = n.special.floor();
                if out >= 1.0 {
                    n.special -= out;
                    ev.push(Ev::Unload { carrier: shooter, count: out as u32 });
                }
            } else {
                n.task = TASK_NONE;
            }
        }
        _ => {
            let busy = match u.kind {
                Kind::Medic => hands.on(Button::Alt) && mend(i, c, &mut n, hands.aim, ev),
                Kind::Engineer => work(c, &mut n, hands, spot(WORK_REACH), ev),
                Kind::MortarTruck => u.vel.length() > PARKED,
                _ => false,
            };
            if hands.on(Button::Fire) && !busy && on_aim {
                trigger(&mut n, shooter, mark, ev);
            } else if n.cooldown < -NEW_BURST {
                n.burst_left = s.burst;
            }
        }
    }
    n
}

/// How readily `o` gives way to a push from a `pusher`: 1 goes along at full
/// speed, 0 doesn't budge.
fn gives(pusher: Kind, o: &Unit) -> f32 {
    if o.kind.is_static() || o.task == TASK_LEAP {
        return 0.0;
    }
    let share = (pusher.stats().radius / o.kind.stats().radius).powi(4);
    if share < 0.05 { 0.0 } else { share.min(1.0) }
}

/// Everyone within reach of a move from `a` to `b` by someone `r` wide.
fn around(c: &Ctx, a: Vec2, b: Vec2, r: f32) -> Vec<u32> {
    let reach = r + Kind::Tank.stats().radius + a.distance(b) + 0.5;
    let ((x0, y0), (x1, y1)) = (Walls::cell_of(a - reach), Walls::cell_of(a + reach));
    let w = c.walls.w;
    (y0.max(0)..=y1.min(w as i32 - 1))
        .flat_map(|y| (x0.max(0)..=x1.min(w as i32 - 1)).map(move |x| y as usize * w + x as usize))
        .flat_map(|cell| c.cgrid.cell(cell).iter().copied())
        .collect()
}

/// How far `i` gets from `from` toward `to` before it runs into any of `others`:
/// it slides along them at most. If they overlap already they get no closer.
fn stop_at(from: Vec2, to: Vec2, r: f32, others: &[(Vec2, f32)]) -> Vec2 {
    let mut p = to;
    for _ in 0..4 {
        let mut clear = true;
        for &(at, ro) in others {
            let min = (r + ro).min(from.distance(at));
            let off = p - at;
            if off.length() < min - 1e-3 {
                clear = false;
                p = at + off.try_normalize().unwrap_or((from - at).normalize_or(Vec2::X)) * min;
            }
        }
        if clear {
            return p;
        }
    }
    // Nowhere to squeeze through.
    from
}

/// The player walks into people: shove them along, and whoever is behind them,
/// as far as their weight and the walls let them go. What doesn't budge stops
/// the player. Runs once everyone else has moved.
pub(super) fn barge(i: usize, c: &Ctx, next: &mut [Unit]) {
    let u = &c.units[i];
    let kind = u.kind;
    if kind.is_static() || kind == Kind::Flash || u.task == TASK_LEAP || next[i].task == TASK_LEAP {
        return;
    }
    let width = |k: Kind| if k.is_truck() { trucks::WIDTH } else { k.stats().radius };
    let r = kind.stats().radius;
    let to = next[i].pos;
    let step = to - u.pos;
    let most = step.length() + 0.02;

    // ---- pass the push on from one to the next, outward
    // Who was pushed, and from where.
    let mut pushed: Vec<(u32, Vec2)> = Vec::new();
    if step.length() > 1e-4 {
        let mut k = 0;
        // (The first to push is the player.)
        let mut by = (i as u32, u.pos);
        loop {
            let (a, was) = by;
            let (now, ra) = (next[a as usize].pos, next[a as usize].kind.stats().radius);
            for j in around(c, was, now, ra) {
                let o = next[j as usize];
                let give = gives(kind, &o);
                if j as usize == i || j == a || give == 0.0 || (o.pos - was).dot(now - was) <= 0.0 {
                    continue;
                }
                // A packed crowd may stay as packed as it was.
                let full = ra + o.kind.stats().radius;
                let min = if a as usize == i { full } else { full.min(was.distance(o.pos)) };
                let off = o.pos - now;
                let deep = min - off.length();
                if deep <= 1e-4 {
                    continue;
                }
                let away = off.try_normalize().unwrap_or(step.normalize_or(Vec2::X));
                let ro = o.kind.stats().radius;
                let p = (o.pos + away * (deep.min(most) * give)).clamp(Vec2::splat(ro), Vec2::splat(c.walls.size() - ro));
                let p = c.walls.collide(o.pos, outside_buildings(j as usize, c, p, ro), width(o.kind)).0;
                if !pushed.iter().any(|(k, _)| *k == j) {
                    pushed.push((j, o.pos));
                }
                next[j as usize].pos = p;
            }
            if k == pushed.len() || k == CHAIN {
                break;
            }
            by = pushed[k];
            k += 1;
        }
    }

    // ---- and back inward: nobody gets closer to whoever wouldn't move
    let bodies = |next: &[Unit], a: usize, from: Vec2, to: Vec2, r: f32, all: bool| -> Vec<(Vec2, f32)> {
        around(c, from, to, r)
            .into_iter()
            .map(|j| j as usize)
            .filter(|j| *j != a && *j != i && (all || next[*j].kind.is_machine()))
            .map(|j| (next[j].pos, next[j].kind.stats().radius))
            .collect()
    };
    for &(j, from) in pushed.iter().rev() {
        let o = next[j as usize];
        let ro = o.kind.stats().radius;
        let p = stop_at(from, o.pos, ro, &bodies(next, j as usize, from, o.pos, ro, true));
        if p != o.pos {
            next[j as usize].pos = c.walls.collide(from, p, width(o.kind)).0;
        }
    }
    // Nothing on foot holds up a vehicle.
    let p = stop_at(u.pos, to, r, &bodies(next, i, u.pos, to, r, !kind.is_vehicle()));
    if p != to {
        let n = &mut next[i];
        n.pos = c.walls.collide(u.pos, p, width(kind)).0;
        n.vel = (n.pos - u.pos) / c.dt;
    }
}

/// Fire, if the weapon is ready.
fn trigger(n: &mut Unit, shooter: u32, at: Vec2, ev: &mut Vec<Ev>) {
    if n.cooldown > 0.0 {
        return;
    }
    let s = n.kind.stats();
    ev.push(Ev::Shoot { shooter, at });
    n.flash = 1.0;
    n.flags |= F_ENGAGED;
    if n.burst_left > 1 {
        n.burst_left -= 1;
        n.cooldown = s.burst_interval;
    } else {
        n.burst_left = s.burst;
        n.cooldown = s.cooldown;
    }
}

/// Swing the blade at whoever is in front, or at nobody.
fn swing(i: usize, c: &Ctx, n: &mut Unit, aim: Vec2, ev: &mut Vec<Ev>) {
    if n.cooldown > 0.0 {
        return;
    }
    n.cooldown = n.kind.stats().cooldown;
    n.flash = 1.0;
    if let Some(target) = in_reach(c, n, aim) {
        n.flags |= F_ENGAGED;
        ev.push(Ev::Fire { shooter: i as u32, target });
    }
    if n.kind == Kind::Shardbearer {
        walls_ahead(c, n, aim).into_iter().for_each(|cell| cut(c, cell, n, ev));
    }
}

/// Reaper: off to `to`, over whatever is in between. `rate` counts down the
/// meters left, with `dir` the way there.
fn leap(i: usize, c: &Ctx, n: &mut Unit, to: Vec2) -> bool {
    let Some(to) = zeus::landing(i, c, to, n.kind.stats().radius) else { return false };
    let way = to - n.pos;
    let Some(dir) = way.try_normalize().filter(|_| way.length() > 1.0) else { return false };
    n.task = TASK_LEAP;
    n.target = NONE;
    n.special = LEAP_COOLDOWN;
    n.flags |= F_AIR;
    n.dir = dir;
    n.rate = way.length();
    true
}

fn fly(n: &mut Unit, edge: impl Fn(Vec2) -> Vec2, dt: f32, ev: &mut Vec<Ev>) {
    let step = (LEAP_SPEED * dt).min(n.rate.max(0.0));
    n.flags |= F_AIR;
    n.pos = edge(n.pos + n.dir * step);
    n.vel = n.dir * LEAP_SPEED;
    n.rate -= step;
    if n.rate <= 1e-3 {
        n.task = TASK_NONE;
        n.flags &= !F_AIR;
        n.vel *= 0.2;
        n.cooldown = 0.0;
        ev.push(Ev::Slam { pos: n.pos, team: n.team });
    }
}

/// Flash: at whoever is being pointed at, fists first. Returns how fast he's going
/// if there is anybody.
fn blitz(i: usize, c: &Ctx, n: &mut Unit, hands: &Hands, target: Option<u32>, ev: &mut Vec<Ev>) -> Option<Vec2> {
    let mass = hands.on(Button::Q) && n.rate <= 0.0;
    if !mass && !hands.on(Button::Fire) {
        return None;
    }
    let s = n.kind.stats();
    let from = n.pos;
    if hands.flashtime && !mass {
        // At this pace there's time to pick a way through them: whoever he comes
        // past gets it, and he only runs at someone if he isn't told where to go.
        let near = enemy_by(c, n.team, from, s.range + s.radius, |_| true);
        if let Some(target) = near.filter(|_| n.cooldown <= 0.0) {
            ev.push(Ev::Punch { shooter: i as u32, target, mass });
            n.cooldown = s.cooldown;
            n.flash = 1.0;
            n.flags |= F_ENGAGED;
        }
        if hands.go != Vec2::ZERO || near.is_some() {
            return near.filter(|_| hands.go == Vec2::ZERO).map(|_| Vec2::ZERO);
        }
        let t = &c.units[target? as usize];
        let dir = (t.pos - from).normalize_or(n.dir);
        let run = (t.pos.distance(from) - s.radius - t.kind.stats().radius).clamp(0.0, s.speed * c.dt);
        n.pos = from + dir * run;
        n.dir = dir;
        return Some(dir * s.speed);
    }
    let target = target?;
    let t = &c.units[target as usize];
    if t.pos.distance(from) > BLITZ_REACH + t.kind.stats().radius {
        return None;
    }
    let dir = (t.pos - from).normalize_or(n.dir);
    let reach = s.range + s.radius + t.kind.stats().radius;
    let run = (t.pos.distance(from) - reach * 0.7).max(0.0);
    n.pos = from + dir * run;
    n.dir = dir;
    if mass || n.cooldown <= 0.0 {
        ev.push(Ev::Punch { shooter: i as u32, target, mass });
        n.cooldown = s.cooldown;
        n.flash = 1.0;
        n.flags |= F_ENGAGED;
        if mass {
            n.rate = IMP_COOLDOWN;
        }
    }
    Some(Vec2::ZERO)
}

/// Medic: patch up the friend closest to the cursor, of those within reach.
fn mend(i: usize, c: &Ctx, n: &mut Unit, aim: Vec2, ev: &mut Vec<Ev>) -> bool {
    let s = n.kind.stats();
    let far = HEAL_REACH + s.radius;
    let (j, _) = c.tgrid.best_by(c.units, n.pos, far + 2.0, 1 << n.team, false, close_to(c, aim), |j, d2| {
        let o = &c.units[j as usize];
        let r = o.kind.stats().radius;
        j as usize != i && o.hp < o.kind.stats().hp && !o.kind.is_machine() && d2 < (far + r).powi(2)
    });
    if j == NONE {
        return false;
    }
    n.flags |= F_HEALING;
    n.flash = 1.0;
    ev.push(Ev::Heal { target: j, amount: s.heal * c.dt });
    true
}

/// Engineer: put up sandbags or walls at `at`, or repair what's there.
fn work(c: &Ctx, n: &mut Unit, hands: &Hands, at: Vec2, ev: &mut Vec<Ev>) -> bool {
    let s = n.kind.stats();
    let tile = if hands.on(Button::Q) {
        Some(2)
    } else if hands.on(Button::F) {
        Some(1)
    } else if hands.on(Button::Alt) {
        None
    } else {
        return false;
    };
    let under = c.cgrid.cell_index(at);
    if let (Some(tile), 0) = (tile, c.walls.tile[under]) {
        if n.cooldown <= 0.0 && c.cgrid.cell(under).is_empty() {
            ev.push(Ev::Build { cell: under as u32, tile });
            n.cooldown = NEXT_CELL;
        }
    } else if let Some(cell) = damaged_cell(c, n, at) {
        ev.push(Ev::RepairCell { cell: cell as u32, amount: s.repair * c.dt });
    } else {
        let (j, _) = c.tgrid.best_by(c.units, n.pos, WORK_REACH + 3.2, 1 << n.team, false, close_to(c, at), |j, d2| {
            let o = &c.units[j as usize];
            o.kind.is_machine() && o.hp < o.kind.stats().hp && d2 < (WORK_REACH * 0.5 + o.kind.stats().radius).powi(2)
        });
        if j == NONE {
            return true;
        }
        ev.push(Ev::Repair { target: j, amount: s.repair * 0.5 * c.dt });
    }
    n.flags |= F_HEALING;
    n.flash = 1.0;
    true
}

/// The wall or such closest to `at` that could do with some work.
fn damaged_cell(c: &Ctx, n: &Unit, at: Vec2) -> Option<usize> {
    let (cx, cy) = Walls::cell_of(at);
    (-1..=1)
        .flat_map(|y| (-1..=1).map(move |x| (cx + x, cy + y)))
        .filter(|&(x, y)| c.walls.in_bounds(x, y))
        .map(|(x, y)| y as usize * c.walls.w + x as usize)
        .filter(|&k| c.walls.tile[k] != 0 && c.walls.hp_frac(k) < 0.999 && cell_center(k, c.walls.w).distance(n.pos) < WORK_REACH + CELL)
        .min_by(|a, b| cell_center(*a, c.walls.w).distance(at).total_cmp(&cell_center(*b, c.walls.w).distance(at)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Tile;

    const DT: f32 = 1.0 / 60.0;
    const HERE: Vec2 = Vec2::new(500.0, 500.0);

    /// `kind` under control, and an idle enemy barracks far away.
    fn pilot(kind: Kind) -> World {
        let mut w = World::new();
        w.spawn(kind, 0, HERE, Vec2::X);
        w.spawn(Kind::Barracks, 1, Vec2::new(960.0, 960.0), Vec2::X);
        w.follow = 0;
        w.hands = Some(Hands { aim: HERE + Vec2::X * 10.0, ..Default::default() });
        w
    }

    fn hold(w: &mut World, buttons: &[Button], aim: Vec2) {
        let h = w.hands.as_mut().unwrap();
        h.aim = aim;
        h.held = [false; 4];
        buttons.iter().for_each(|b| h.held[*b as usize] = true);
    }

    fn run(w: &mut World, secs: f32) {
        for _ in 0..(secs / DT).round() as usize {
            w.step(DT);
        }
    }

    fn me(w: &World) -> Unit {
        w.units[w.follow as usize]
    }

    /// Enemies that stand there and take it: barracks are the only ones who do,
    /// so use troops and keep them in their place.
    fn dummies(w: &mut World, kind: Kind, at: &[Vec2]) {
        for p in at {
            assert!(w.spawn(kind, 1, *p, -Vec2::X));
        }
    }

    /// Like run(), with everyone but the player pinned where they are.
    fn run_pinned(w: &mut World, secs: f32) {
        for _ in 0..(secs / DT).round() as usize {
            let at: HashMap<u16, Vec2> = w.units.iter().map(|u| (u.seed, u.pos)).collect();
            w.step(DT);
            let me = w.follow as usize;
            for (i, u) in w.units.iter_mut().enumerate() {
                if i != me {
                    u.pos = at.get(&u.seed).copied().unwrap_or(u.pos);
                    u.vel = Vec2::ZERO;
                    u.cooldown = 10.0;
                }
            }
        }
    }

    fn enemies(w: &World, kind: Kind) -> usize {
        w.counts[1][kind as usize] as usize
    }

    #[test]
    fn every_troop_goes_where_its_told_and_only_then() {
        for kind in Kind::ALL.into_iter().filter(|k| can_control(*k)) {
            let mut w = pilot(kind);
            run(&mut w, 1.0);
            assert!(me(&w).pos.distance(HERE) < 0.01, "{kind:?} wanders off by itself");
            for go in [-Vec2::X, Vec2::Y, Vec2::new(0.7, -0.7)] {
                let from = me(&w).pos;
                w.hands.as_mut().unwrap().go = go;
                run(&mut w, 2.0);
                let moved = me(&w).pos - from;
                if kind.is_static() {
                    assert_eq!(moved, Vec2::ZERO, "{kind:?}");
                    continue;
                }
                let full = if kind == Kind::Flash { CRUISE } else { kind.stats().speed } * 2.0;
                let turns = kind.is_vehicle();
                assert!(moved.length() > full * if turns { 0.3 } else { 0.8 }, "{kind:?} went {moved} of {full}");
                assert!(moved.normalize().dot(go) > if turns { 0.5 } else { 0.98 }, "{kind:?} went {moved} for {go}");
            }
            w.hands.as_mut().unwrap().go = Vec2::ZERO;
            run(&mut w, 1.5);
            assert!(me(&w).vel.length() < 0.1, "{kind:?} stops");
        }
    }

    #[test]
    fn shift_sprints() {
        for kind in Kind::ALL.into_iter().filter(|k| can_control(*k) && !k.is_static()) {
            let gone = [false, true].map(|sprint| {
                let mut w = pilot(kind);
                let h = w.hands.as_mut().unwrap();
                (h.go, h.run) = (Vec2::X, sprint);
                run(&mut w, if kind == Kind::Flash { 0.3 } else { 5.0 });
                me(&w).pos.distance(HERE)
            });
            assert!(gone[1] > gone[0] * 1.5, "{kind:?}: {gone:?}");
        }
    }

    #[test]
    fn every_troop_faces_the_cursor() {
        for kind in Kind::ALL.into_iter().filter(|k| can_control(*k)) {
            let mut w = pilot(kind);
            for aim in [Vec2::Y, -Vec2::X, Vec2::new(0.6, -0.8)] {
                hold(&mut w, &[], HERE + aim * 30.0);
                run(&mut w, 1.0);
                assert!(me(&w).dir.dot(aim) > 0.999, "{kind:?}");
            }
        }
    }

    #[test]
    fn guns_hit_what_they_point_at_and_nothing_else() {
        for kind in [
            Kind::Infantry, Kind::Sniper, Kind::Heavy, Kind::Shotgunner, Kind::Medic, Kind::Scout, Kind::Rocket, Kind::Engineer,
            Kind::Tank, Kind::MgTruck, Kind::MortarTruck, Kind::MgNest, Kind::MortarNest, Kind::Zeus,
        ] {
            let s = kind.stats();
            let d = (s.min_range + 6.0).max(s.range * 0.6);
            let spot = HERE + Vec2::new(d, 0.0);
            let aside = HERE + Vec2::new(0.0, d);
            let mut w = pilot(kind);
            dummies(&mut w, Kind::Swordsman, &[spot, aside]);
            // Not at all without the trigger.
            hold(&mut w, &[], spot);
            run_pinned(&mut w, 3.0);
            assert!(w.units.iter().all(|u| u.hp == u.kind.stats().hp), "{kind:?} fires by itself");
            assert_eq!(w.units[me(&w).target as usize].pos, spot, "{kind:?} locks on");
            hold(&mut w, &[Button::Fire], spot);
            run_pinned(&mut w, 60.0);
            assert_eq!(enemies(&w, Kind::Swordsman), 1, "{kind:?} gets its man");
            assert!(w.units.iter().any(|u| u.pos == aside && u.hp == u.kind.stats().hp), "{kind:?} leaves the other be");
            assert_eq!((w.score.kills, w.kills[0]), (1, 1), "{kind:?}");
        }
    }

    #[test]
    fn bullets_stop_at_walls_and_mortars_dont() {
        for (kind, gets_through) in [(Kind::Infantry, false), (Kind::Sniper, false), (Kind::Rocket, false), (Kind::MortarNest, true)] {
            let mut w = pilot(kind);
            let spot = HERE + Vec2::X * 36.0;
            w.walls.paint_line(HERE + Vec2::new(18.0, -12.0), HERE + Vec2::new(18.0, 12.0), 2.0, Tile::Wall);
            dummies(&mut w, Kind::Infantry, &[spot]);
            hold(&mut w, &[Button::Fire], spot);
            run_pinned(&mut w, 12.0);
            assert_eq!(enemies(&w, Kind::Infantry) == 0, gets_through, "{kind:?}");
            assert!(w.walls.hp.iter().zip(&w.walls.tile).any(|(hp, t)| *t == 1 && *hp < Tile::Wall.max_hp()) != gets_through, "{kind:?}: the wall takes it");
        }
    }

    /// Shots hit whoever is in the way, up close too, and never friends.
    #[test]
    fn shots_meet_whoever_is_in_the_way() {
        for kind in [Kind::Infantry, Kind::Rocket, Kind::Tank, Kind::Sniper] {
            let r = kind.stats().radius + Kind::Infantry.stats().radius;
            let mut w = pilot(kind);
            w.spawn(Kind::Infantry, 0, HERE + Vec2::X * (r + 4.0), Vec2::X);
            dummies(&mut w, Kind::Infantry, &[HERE + Vec2::X * (r + 0.05)]);
            hold(&mut w, &[Button::Fire], HERE + Vec2::X * 30.0);
            run_pinned(&mut w, 8.0);
            assert_eq!(enemies(&w, Kind::Infantry), 0, "{kind:?} point blank");
            assert_eq!(w.counts[0].iter().sum::<u32>(), 2, "{kind:?} shot a friend");
            assert!(w.units.iter().filter(|u| u.team == 0).all(|u| u.hp == u.kind.stats().hp));
        }
    }

    #[test]
    fn blades_reach_as_far_as_they_do_and_shardblades_cut_walls() {
        for (kind, at_once) in [(Kind::Swordsman, 1), (Kind::Reaper, 3), (Kind::Shardbearer, 4)] {
            let mut w = pilot(kind);
            let near = kind.stats().radius + 0.45 + 0.2;
            let front: Vec<Vec2> = (0..at_once).map(|k| HERE + Vec2::from_angle((k as f32 - (at_once - 1) as f32 * 0.5) * 0.9) * near.max(1.1)).collect();
            dummies(&mut w, Kind::Infantry, &front);
            let far = HERE - Vec2::X * 6.0;
            dummies(&mut w, Kind::Infantry, &[far]);
            hold(&mut w, &[], HERE + Vec2::X * 3.0);
            run_pinned(&mut w, 1.0);
            assert_eq!(enemies(&w, Kind::Infantry), at_once + 1);
            hold(&mut w, &[Button::Fire], HERE + Vec2::X * 3.0);
            run_pinned(&mut w, 4.0);
            assert_eq!(enemies(&w, Kind::Infantry), 1, "{kind:?}");
            assert!(w.units.iter().any(|u| u.pos == far), "{kind:?}");
        }
        let mut w = pilot(Kind::Shardbearer);
        w.walls.paint_line(HERE + Vec2::new(3.0, -20.0), HERE + Vec2::new(3.0, 20.0), 1.0, Tile::Wall);
        w.hands.as_mut().unwrap().go = Vec2::X;
        run(&mut w, 2.0);
        assert!(me(&w).pos.x < HERE.x + 3.0, "walls hold until cut");
        hold(&mut w, &[Button::Fire], HERE + Vec2::X * 30.0);
        run(&mut w, 4.0);
        assert!(me(&w).pos.x > HERE.x + 6.0, "got to {}", me(&w).pos);
    }

    #[test]
    fn medics_heal_the_friend_pointed_at() {
        let mut w = pilot(Kind::Medic);
        let (a, b) = (HERE + Vec2::new(3.0, 0.0), HERE + Vec2::new(-3.0, 0.0));
        for p in [a, b] {
            w.spawn(Kind::Infantry, 0, p, Vec2::X);
            w.units.last_mut().unwrap().hp = 10.0;
        }
        hold(&mut w, &[Button::Alt], a);
        run_pinned(&mut w, 3.0);
        let hp = |p: Vec2| w.units.iter().find(|u| u.pos == p).unwrap().hp;
        assert!(hp(a) > 60.0 && hp(b) == 10.0, "{} {}", hp(a), hp(b));
    }

    #[test]
    fn engineers_build_and_repair_where_pointed() {
        for (button, tile) in [(Button::Q, Tile::Sandbag), (Button::F, Tile::Wall)] {
            let mut w = pilot(Kind::Engineer);
            let spot = HERE + Vec2::new(5.0, 1.0);
            hold(&mut w, &[button], spot);
            run(&mut w, 0.5);
            assert_eq!(w.walls.at(spot), tile as u8);
            let cell = w.cgrid.cell_index(spot);
            let before = w.walls.hp_frac(cell);
            run(&mut w, 60.0);
            assert!(before < 0.2 && w.walls.hp_frac(cell) > 0.99, "{before} to {}", w.walls.hp_frac(cell));
            assert_eq!(w.walls.tile.iter().filter(|t| **t != 0).count(), 1, "just the one");
            // Sweeping along puts up a row.
            for k in 0..40 {
                hold(&mut w, &[button], HERE + Vec2::new(4.0, -4.0 + k as f32 * 0.2));
                run(&mut w, 0.1);
            }
            assert!(w.walls.tile.iter().filter(|t| **t == tile as u8).count() >= 4);
        }
        let mut w = pilot(Kind::Engineer);
        let tank = HERE + Vec2::X * 3.0;
        w.spawn(Kind::Tank, 0, tank, Vec2::X);
        w.units.last_mut().unwrap().hp = 1000.0;
        hold(&mut w, &[Button::Alt], tank);
        run_pinned(&mut w, 4.0);
        assert!(w.units.last().unwrap().hp > 1100.0);
    }

    #[test]
    fn bombers_go_off_on_command_and_get_the_credit() {
        let mut w = pilot(Kind::Bomber);
        dummies(&mut w, Kind::Infantry, &[HERE + Vec2::X * 2.0, HERE - Vec2::X * 2.0, HERE + Vec2::Y * 2.0]);
        run_pinned(&mut w, 1.0);
        assert_eq!(w.counts[0][Kind::Bomber as usize], 1, "not until told");
        hold(&mut w, &[Button::Fire], HERE);
        run_pinned(&mut w, 0.1);
        assert_eq!((w.follow, w.score.kills, enemies(&w, Kind::Infantry)), (NONE, 3, 0));
    }

    #[test]
    fn nothing_hurts_the_immortal_until_let_go() {
        for kind in Kind::ALL.into_iter().filter(|k| can_control(*k)) {
            let mut w = pilot(kind);
            w.immortal = true;
            let friend = HERE - Vec2::X * 4.0;
            w.spawn(Kind::Infantry, 0, friend, Vec2::X);
            for hit in [Hit::Ranged, Hit::Vest, Hit::Melee, Hit::Speedster, Hit::Soul, Hit::Bolt] {
                w.damage_unit(0, 1e6, 1, Vec2::X, hit);
            }
            assert_eq!(me(&w).hp, kind.stats().hp, "{kind:?}");
            w.damage_unit(2, 1e6, 1, Vec2::X, Hit::Ranged);
            assert!(w.units[2].hp < 0.0, "nobody else is");
            w.hands = None;
            for _ in 0..1000 {
                w.damage_unit(0, 1e6, 1, Vec2::X, Hit::Speedster);
            }
            assert!(w.units[0].hp <= 0.0, "{kind:?}");
        }
    }

    #[test]
    fn immortal_bombers_go_off_again_and_again() {
        let mut w = pilot(Kind::Bomber);
        w.immortal = true;
        dummies(&mut w, Kind::Infantry, &[HERE + Vec2::X * 2.0]);
        hold(&mut w, &[Button::Fire], HERE);
        run_pinned(&mut w, 1.1);
        assert_eq!((w.score.kills, w.counts[0][Kind::Bomber as usize]), (1, 1));
        dummies(&mut w, Kind::Infantry, &[HERE + Vec2::X * 2.0]);
        run_pinned(&mut w, 1.1);
        assert_eq!((w.score.kills, w.counts[0][Kind::Bomber as usize]), (2, 1));
    }

    #[test]
    fn flash_powers() {
        let mut w = pilot(Kind::Flash);
        let crowd: Vec<Vec2> = (0..20).map(|k| HERE + Vec2::new(20.0 + (k % 5) as f32 * 1.5, (k / 5) as f32 * 1.5)).collect();
        dummies(&mut w, Kind::Infantry, &crowd);
        hold(&mut w, &[Button::Fire], HERE + Vec2::new(23.0, 2.0));
        run_pinned(&mut w, 1.5);
        assert!(w.score.kills >= 15, "{} in a blitz", w.score.kills);
        // Nobody there: he stays put.
        let at = me(&w).pos;
        hold(&mut w, &[Button::Fire], at - Vec2::X * 30.0);
        run_pinned(&mut w, 0.5);
        assert!(me(&w).pos.distance(at) < 0.1);

        // Through a wall, at full speed.
        let mut w = pilot(Kind::Flash);
        w.walls.paint_line(Vec2::new(520.0, 450.0), Vec2::new(520.0, 550.0), 2.0, Tile::Wall);
        let h = w.hands.as_mut().unwrap();
        (h.go, h.run) = (Vec2::X, true);
        run(&mut w, 0.5);
        assert!(me(&w).pos.x > 600.0, "{}", me(&w).pos.x);
        run(&mut w, 3.0);
        assert!(me(&w).pos.x < MAP_SIZE, "stays on the map");

        // Lightning, then the big punch on a tank; each has to recharge.
        let mut w = pilot(Kind::Flash);
        let spot = HERE + Vec2::X * 60.0;
        dummies(&mut w, Kind::Infantry, &[spot, spot + Vec2::Y]);
        hold(&mut w, &[Button::Alt], spot);
        run_pinned(&mut w, 0.1);
        assert_eq!(enemies(&w, Kind::Infantry), 0);
        assert!(charge(&me(&w), Button::Alt) < 0.1 && charge(&me(&w), Button::Q) == 1.0);
        let tank = HERE + Vec2::X * 20.0;
        dummies(&mut w, Kind::Tank, &[tank]);
        hold(&mut w, &[Button::Q], tank);
        run_pinned(&mut w, 0.1);
        assert_eq!(enemies(&w, Kind::Tank), 0);
        assert!(charge(&me(&w), Button::Q) < 0.1);
    }

    #[test]
    fn reapers_leap_over_walls_to_the_spot() {
        let mut w = pilot(Kind::Reaper);
        w.walls.paint_line(Vec2::new(520.0, 450.0), Vec2::new(520.0, 550.0), 2.0, Tile::Wall);
        let spot = HERE + Vec2::new(45.0, 8.0);
        dummies(&mut w, Kind::Infantry, &[spot + Vec2::X * 1.5]);
        hold(&mut w, &[Button::Alt], spot);
        run_pinned(&mut w, 0.2);
        assert!(me(&w).flags & F_AIR != 0);
        hold(&mut w, &[], HERE);
        run_pinned(&mut w, 1.2);
        let u = me(&w);
        assert!(u.flags & F_AIR == 0 && u.pos.distance(spot) < 2.5, "landed at {}", u.pos);
        assert!(w.units.iter().any(|u| u.kind == Kind::Infantry && u.hp < 80.0) || enemies(&w, Kind::Infantry) == 0, "slam");
        // Aimed at the middle of a wall: next to it, not in it.
        let mut w = pilot(Kind::Reaper);
        w.walls.paint_line(Vec2::new(520.0, 450.0), Vec2::new(520.0, 550.0), 4.0, Tile::Wall);
        hold(&mut w, &[Button::Alt], Vec2::new(520.0, 500.0));
        run(&mut w, 0.1);
        hold(&mut w, &[], HERE);
        run(&mut w, 1.5);
        assert!(!blocks_move(w.walls.at(me(&w).pos)) && me(&w).pos.x > 510.0);
    }

    #[test]
    fn shardbearers_lunge_and_arrive_swinging() {
        let mut w = pilot(Kind::Shardbearer);
        let spot = HERE + Vec2::X * 14.0;
        dummies(&mut w, Kind::Infantry, &[spot]);
        hold(&mut w, &[Button::Alt], spot);
        run_pinned(&mut w, 0.05);
        hold(&mut w, &[], spot);
        run_pinned(&mut w, 0.9);
        assert!(me(&w).pos.x > 511.0 && me(&w).pos.x < 514.0, "{}", me(&w).pos);
        assert!(enemies(&w, Kind::Infantry) == 0 || me(&w).cooldown > -0.5, "swung");
        // Nobody there: as far as the cursor, at most.
        let mut w = pilot(Kind::Shardbearer);
        hold(&mut w, &[Button::Alt], HERE - Vec2::X * 10.0);
        run(&mut w, 0.05);
        hold(&mut w, &[], HERE);
        run(&mut w, 1.5);
        assert!((me(&w).pos.x - 490.0).abs() < 2.0, "{}", me(&w).pos);
    }

    #[test]
    fn zeus_powers() {
        let mut w = pilot(Kind::Zeus);
        let spot = HERE + Vec2::X * 50.0;
        let crowd: Vec<Vec2> = (0..25).map(|k| spot + Vec2::new((k % 5) as f32, (k / 5) as f32) * 3.0).collect();
        dummies(&mut w, Kind::Infantry, &crowd);
        hold(&mut w, &[Button::Alt], spot + 6.0);
        run_pinned(&mut w, 0.1);
        hold(&mut w, &[], HERE);
        run_pinned(&mut w, 6.0);
        assert!(w.score.kills > 10, "the storm's kills count: {}", w.score.kills);

        let mut w = pilot(Kind::Zeus);
        dummies(&mut w, Kind::Infantry, &[HERE + Vec2::X * 4.0]);
        hold(&mut w, &[Button::Q], HERE);
        run_pinned(&mut w, 0.1);
        assert_eq!(enemies(&w, Kind::Infantry), 0, "thunderclap");

        let mut w = pilot(Kind::Zeus);
        let to = HERE + Vec2::new(-90.0, 30.0);
        hold(&mut w, &[Button::F], to);
        run(&mut w, 1.0);
        assert!(me(&w).pos.distance(to) < 2.0, "rode to {}", me(&w).pos);
    }

    #[test]
    fn tanks_drive_through_walls_with_the_turret_on_the_cursor() {
        let mut w = pilot(Kind::Tank);
        w.walls.paint_line(Vec2::new(500.0, 510.0), Vec2::new(520.0, 510.0), 1.0, Tile::Sandbag);
        hold(&mut w, &[], HERE + Vec2::X * 400.0);
        w.hands.as_mut().unwrap().go = Vec2::Y;
        run(&mut w, 12.0);
        let u = me(&w);
        assert!(u.pos.y > 515.0, "{}", u.pos);
        assert!(trucks::hull_dir(&u).y.abs() > 0.95 && u.dir.x > 0.95);
    }

    /// `kind` walking east into a solid row of `other`, `deep` rows of it.
    fn row(kind: Kind, team: u8, other: Kind, deep: usize) -> World {
        let mut w = pilot(kind);
        let (r, ro) = (kind.stats().radius, other.stats().radius);
        let n = if other.is_vehicle() { 5 } else { 13 };
        for d in 0..deep {
            for k in 0..n {
                let p = Vec2::new(r + ro + 2.0 + d as f32 * ro * 2.1, (k - n / 2) as f32 * ro * 2.1);
                w.spawn(other, team, HERE + p, Vec2::X);
            }
        }
        w.units.iter_mut().for_each(|u| u.omni = false);
        w.hands.as_mut().unwrap().go = Vec2::X;
        w
    }

    /// The player shoves whoever is in the way, if they aren't far heavier, and
    /// never ends up inside anyone. (Flash phases through everything.)
    #[test]
    fn the_player_pushes_people_aside_but_never_walks_through_them() {
        for kind in Kind::ALL.into_iter().filter(|k| can_control(*k) && !k.is_static() && *k != Kind::Flash) {
            for (team, other) in [(0, Kind::Infantry), (1, Kind::Infantry), (0, Kind::MgTruck), (0, Kind::Tank)] {
                let mut w = row(kind, team, other, 1);
                let (r, ro) = (kind.stats().radius, other.stats().radius);
                let before: Vec<Vec2> = w.units.iter().map(|u| u.pos).collect();
                let mut closest = f32::MAX;
                for _ in 0..240 {
                    w.step(DT);
                    let u = me(&w);
                    w.units.iter_mut().for_each(|u| u.cooldown = 10.0);
                    closest = w.units[2..].iter().map(|o| o.pos.distance(u.pos)).fold(closest, f32::min);
                }
                let moved = w.units[2..].iter().zip(&before[2..]).map(|(u, p)| u.pos.distance(*p)).fold(0.0, f32::max);
                let got = me(&w).pos.x - HERE.x;
                println!("{kind:?} into {team} {other:?}: moved {moved:.2}, got {got:.2}, closest {:.2}", closest / (r + ro));
                assert!(closest > (r + ro) * 0.9, "{kind:?} is {closest} m from a {other:?}");
                if other == Kind::Infantry {
                    assert!(moved > 0.5 && got > 2.0 + r + ro, "{kind:?} can't push a {other:?}");
                } else if !kind.is_vehicle() && kind != Kind::Zeus && other == Kind::Tank {
                    assert!(moved < 0.9 && got < 2.1, "{kind:?} pushed a {other:?}");
                }
            }
        }
    }

    /// A crowd with its back to the wall has nowhere to go, and isn't pushed
    /// through the wall or into itself.
    #[test]
    fn a_cornered_crowd_doesnt_budge() {
        let mut w = row(Kind::Infantry, 0, Kind::Infantry, 3);
        let wall = HERE.x + 7.0;
        w.walls.paint_line(Vec2::new(wall, 480.0), Vec2::new(wall, 520.0), 1.0, Tile::Wall);
        // Boxed in on the sides as well.
        for y in [492.0, 508.0] {
            w.walls.paint_line(Vec2::new(501.5, y), Vec2::new(wall, y), 1.0, Tile::Wall);
        }
        for _ in 0..1200 {
            w.step(DT);
        }
        assert!(w.units.iter().filter(|u| u.team == 0).all(|u| u.pos.x < wall), "through the wall");
        let u = me(&w);
        let closest = w.units[2..].iter().map(|o| o.pos.distance(u.pos)).fold(f32::MAX, f32::min);
        assert!(closest > 0.8, "{closest} m");
    }

    /// Where there's room to pass, they slide along whoever they brush against.
    #[test]
    fn gaps_wide_enough_let_the_player_through() {
        let mut w = pilot(Kind::Infantry);
        for side in [-0.5, 0.5] {
            w.spawn(Kind::Infantry, 0, HERE + Vec2::new(4.0, side * 2.0 + 0.3), Vec2::X);
        }
        w.units.iter_mut().for_each(|u| u.omni = false);
        w.hands.as_mut().unwrap().go = Vec2::X;
        run(&mut w, 3.0);
        assert!(me(&w).pos.x > HERE.x + 8.0, "{}", me(&w).pos);
    }

    #[test]
    fn walls_stop_the_player() {
        let mut w = pilot(Kind::Infantry);
        w.walls.paint_line(Vec2::new(515.0, 480.0), Vec2::new(515.0, 520.0), 1.0, Tile::HalfWall);
        w.hands.as_mut().unwrap().go = Vec2::X;
        run(&mut w, 6.0);
        assert!((511.0..515.0).contains(&me(&w).pos.x), "{}", me(&w).pos);
    }

    /// Letting go hands the troop back to itself, even in mid-air.
    #[test]
    fn fights_on_by_itself_once_let_go() {
        for kind in Kind::ALL.into_iter().filter(|k| can_control(*k) && !matches!(k, Kind::Scout | Kind::Medic | Kind::Engineer | Kind::Carrier)) {
            let mut w = pilot(kind);
            let d = (kind.stats().min_range + 10.0).max(12.0);
            dummies(&mut w, Kind::Infantry, &[HERE + Vec2::X * d]);
            hold(&mut w, &[Button::Alt], HERE + Vec2::Y * 30.0);
            run_pinned(&mut w, 0.3);
            w.hands = None;
            run_pinned(&mut w, 40.0);
            assert_eq!(enemies(&w, Kind::Infantry), 0, "{kind:?}");
        }
    }

    /// Taking over in the middle of a leap lands it where it was going.
    #[test]
    fn taken_over_in_mid_leap() {
        let mut w = World::new();
        w.spawn(Kind::Reaper, 0, HERE, Vec2::X);
        w.spawn(Kind::Barracks, 1, HERE + Vec2::X * 60.0, Vec2::X);
        w.follow = 0;
        while w.units[0].flags & F_AIR == 0 {
            w.step(DT);
        }
        run(&mut w, 0.2);
        w.hands = Some(Hands { aim: HERE, ..Default::default() });
        run(&mut w, 1.5);
        let u = me(&w);
        assert!(u.flags & F_AIR == 0 && u.pos.distance(HERE + Vec2::X * 60.0) < 8.0, "{}", u.pos);
    }

    /// A real battle with everything held down: nothing breaks, for any kind.
    #[test]
    fn survives_a_battle() {
        use Button::*;
        for kind in Kind::ALL.into_iter().filter(|k| can_control(*k)) {
            let mut w = World::new();
            crate::scenarios::demo(&mut w);
            w.spawn(kind, 0, HERE, Vec2::X);
            w.follow = w.units.len() as u32 - 1;
            w.hands = Some(Hands::default());
            for k in 0..150 {
                if w.follow == NONE {
                    break;
                }
                let turn = Vec2::from_angle(k as f32 * 0.2);
                let aim = me(&w).pos + turn * (k % 90) as f32;
                hold(&mut w, [&[Fire][..], &[Fire, Alt], &[Q, Fire], &[F]][k / 10 % 4], aim);
                let h = w.hands.as_mut().unwrap();
                (h.go, h.run) = (turn.perp(), k % 50 < 10);
                w.step(DT);
                assert!(w.units.iter().all(|u| u.pos.is_finite() && u.dir.is_finite() && u.hp.is_finite()), "{kind:?}");
            }
        }
    }
}
