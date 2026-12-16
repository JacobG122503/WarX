//! Test battles, played out headless, that look for what spoils a battle:
//! troops standing still while they're shot, troops stuck against walls,
//! and battles that go nowhere.

use super::*;
use crate::scenarios::{place_formation, FormationPreview};
use crate::sim::Tile;
use std::collections::HashMap;

/// Block-seconds a block stood still while its troops were being hit, by
/// what held it there.
#[derive(Default, Debug, Clone, Copy)]
pub struct Held {
    pub gathering: f32,
    pub reserve: f32,
    pub regroup: f32,
    pub halted: f32,
    pub no_way: f32,
    pub shut_in: f32,
    pub other: f32,
}

/// The same for troops not in a block.
#[derive(Default, Debug, Clone, Copy)]
pub struct Loose {
    pub reserve: f32,
    pub pinned: f32,
    pub broken: f32,
    pub cover: f32,
    pub gathering: f32,
    pub no_way: f32,
    pub other: f32,
}

#[derive(Default, Debug)]
pub struct Report {
    /// Troop-seconds hit (a hit counts for 0.2 s), and of those standing
    /// still without fighting back; by kind too.
    pub hit: f32,
    pub idle: f32,
    pub hit_by: [f32; KIND_COUNT],
    pub idle_by: [f32; KIND_COUNT],
    pub blocks: Held,
    pub loose: Loose,
    /// Troop-seconds standing still against a wall, not fighting, while the
    /// enemy is still about.
    pub walled: f32,
    /// Every so often: time, the side's troops, the enemy's, and how far
    /// apart the two armies' middles are.
    pub trace: Vec<(f32, usize, usize, f32)>,
    /// The side's carriers: troops that got in, and times one began letting
    /// troops out.
    pub boards: u32,
    pub trips: u32,
    /// Walls, half walls and sandbags knocked down.
    pub walls_lost: usize,
    /// Back-and-forth: times a troop turned right round (its last half
    /// second's move against the one before, both over 0.5 m), and the
    /// troop-seconds watched; by kind too.
    pub turns: u32,
    pub watched: f32,
    pub turns_by: [u32; KIND_COUNT],
    /// Turns by what the troop was doing: in a block, loose fighting (a
    /// target in reach), loose otherwise.
    pub turns_block: u32,
    pub turns_fighting: u32,
    pub turns_loose: u32,
    /// Troops seen turning round at least 6 times in a minute.
    pub ditherers: usize,
    /// Buzzing: troop-seconds a troop covered over 2.5 m in the last 2 s
    /// but ended up less than a quarter of that from where it started:
    /// going back and forth, up and down, on the spot. By kind, and by what
    /// it was doing: in a block, firing (engaged), with a target, other.
    pub buzz: f32,
    pub buzz_by: [f32; KIND_COUNT],
    pub buzz_block: f32,
    pub buzz_firing: f32,
    pub buzz_target: f32,
    pub buzz_other: f32,
}

impl Report {
    /// Share of the hits it took while standing still and not fighting back.
    pub fn idle_share(&self) -> f32 {
        if self.hit > 0.0 { self.idle / self.hit } else { 0.0 }
    }

    pub fn print(&self, name: &str) {
        println!("== {name}: idle under fire {:.0}% of {:.1} hit-s; walled {:.0} troop-s", self.idle_share() * 100.0, self.hit, self.walled);
        let mut kinds: Vec<(Kind, f32, f32)> =
            Kind::ALL.iter().map(|&k| (k, self.hit_by[k as usize], self.idle_by[k as usize])).filter(|k| k.1 > 0.0).collect();
        kinds.sort_by(|a, b| b.2.total_cmp(&a.2));
        for (k, h, i) in kinds.iter().take(8) {
            println!("   {:>14}: hit {:>7.1}  idle {:>3.0}%", k.name(), h, 100.0 * i / h);
        }
        if self.boards + self.trips > 0 {
            println!("   carriers: {} got in, {} trips", self.boards, self.trips);
        }
        if self.walls_lost > 0 {
            println!("   walls knocked down: {}", self.walls_lost);
        }
        let per_min = if self.watched > 0.0 { self.turns as f32 * 60.0 / self.watched } else { 0.0 };
        println!(
            "   back-and-forth: {:.2} turns per troop-minute ({} turns: block {} fighting {} loose {}), {} ditherers",
            per_min, self.turns, self.turns_block, self.turns_fighting, self.turns_loose, self.ditherers
        );
        println!(
            "   buzzing: {:.1}% of troop-time ({:.0} troop-s: block {:.0} firing {:.0} target {:.0} other {:.0})",
            if self.watched > 0.0 { 100.0 * self.buzz / self.watched } else { 0.0 },
            self.buzz, self.buzz_block, self.buzz_firing, self.buzz_target, self.buzz_other
        );
        let mut bk: Vec<(Kind, f32)> = Kind::ALL.iter().map(|&k| (k, self.buzz_by[k as usize])).filter(|k| k.1 > 0.0).collect();
        bk.sort_by(|a, b| b.1.total_cmp(&a.1));
        if !bk.is_empty() {
            println!("   buzzing by kind: {}", bk.iter().take(6).map(|(k, n)| format!("{} {n:.0}", k.name())).collect::<Vec<_>>().join(", "));
        }
        let mut tk: Vec<(Kind, u32)> = Kind::ALL.iter().map(|&k| (k, self.turns_by[k as usize])).filter(|k| k.1 > 0).collect();
        tk.sort_by(|a, b| b.1.cmp(&a.1));
        if !tk.is_empty() {
            println!("   turns by kind: {}", tk.iter().take(6).map(|(k, n)| format!("{} {n}", k.name())).collect::<Vec<_>>().join(", "));
        }
        println!("   blocks held: {:?}", self.blocks);
        println!("   loose held:  {:?}", self.loose);
        let line: Vec<String> = self.trace.iter().map(|(t, a, b, g)| format!("{t:.0}s {a}/{b} {g:.0}m")).collect();
        println!("   {}", line.join(" | "));
    }
}

/// What each side has, and where.
pub fn describe(w: &World) {
    let mut comp: std::collections::BTreeMap<(u8, &str), (usize, Vec2, Vec2)> = Default::default();
    for u in &w.units {
        let e = comp.entry((u.team, u.kind.name())).or_insert((0, Vec2::splat(1e9), Vec2::splat(-1e9)));
        e.0 += 1;
        e.1 = e.1.min(u.pos);
        e.2 = e.2.max(u.pos);
    }
    for ((t, k), (n, lo, hi)) in &comp {
        println!("   team {t} {k:>16}: {n:>5}  x {:.0}..{:.0} y {:.0}..{:.0}", lo.x, hi.x, lo.y, hi.y);
    }
}

/// The ground from `lo` to `hi` (m) as text, two cells to a character:
/// walls #, half walls =, sandbags s, wire w, trees T, water ~; troops by side
/// (0-7), more than one side's troops *.
pub fn map(w: &World, lo: Vec2, hi: Vec2) {
    let (x0, y0) = Walls::cell_of(lo);
    let (x1, y1) = Walls::cell_of(hi);
    let mut troops: HashMap<(i32, i32), u8> = HashMap::new();
    for u in &w.units {
        let (x, y) = Walls::cell_of(u.pos);
        *troops.entry((x / 2, y / 2)).or_insert(0) |= 1 << u.team;
    }
    for y in (y0..=y1).step_by(2) {
        let row: String = (x0..=x1)
            .step_by(2)
            .map(|x| {
                if let Some(&t) = troops.get(&(x / 2, y / 2)) {
                    return if t.count_ones() > 1 { '*' } else { char::from(b'0' + t.trailing_zeros() as u8) };
                }
                let t = (0..2).flat_map(|dy| (0..2).map(move |dx| (dx, dy))).map(|(dx, dy)| if w.walls.in_bounds(x + dx, y + dy) { Tile::from_u8(w.walls.get(x + dx, y + dy)) } else { Tile::Empty }).max_by_key(|t| match t {
                    Tile::Wall => 9,
                    Tile::HalfWall => 8,
                    Tile::Sandbag => 7,
                    Tile::Wire => 6,
                    Tile::Water => 5,
                    Tile::Tree => 1,
                    _ => 0,
                });
                match t {
                    Some(Tile::Wall) => '#',
                    Some(Tile::HalfWall) => '=',
                    Some(Tile::Sandbag) => 's',
                    Some(Tile::Wire) => 'w',
                    Some(Tile::Water) => '~',
                    Some(Tile::Tree) => 'T',
                    _ => ' ',
                }
            })
            .collect();
        println!("{:4} {row}", y * 2);
    }
}

/// Play `secs` seconds and watch side `side`.
pub fn play(w: &mut World, side: u8, secs: f32, every: f32) -> Report {
    let dt = 1.0 / 60.0;
    let mut r = Report::default();
    w.recount();
    // A seed of its own for every troop, so each can be told apart.
    for (i, u) in w.units.iter_mut().enumerate() {
        u.seed = i as u16;
    }
    // LAB_JITTER=k: every troop moved a little, differently for each k, to
    // see how much a result is luck.
    if let Some(k) = std::env::var("LAB_JITTER").ok().and_then(|v| v.parse::<u32>().ok()).filter(|&k| k > 0) {
        for (i, u) in w.units.iter_mut().enumerate().filter(|(_, u)| !u.kind.is_static()) {
            let h = (i as u32).wrapping_mul(2654435761) ^ k.wrapping_mul(40503);
            let a = (h % 6283) as f32 / 1000.0;
            u.pos += Vec2::from_angle(a) * 0.3;
        }
    }
    let per = ((every / dt) as usize).max(1);
    // LAB_MAP="x0,y0,x1,y1,t1,t2,..." prints that part of the map at those times.
    let shots: Vec<f32> = std::env::var("LAB_MAP").ok().map(|v| v.split(',').filter_map(|s| s.parse().ok()).collect()).unwrap_or_default();
    let solid = |w: &World| w.walls.tile.iter().filter(|&&t| matches!(t, 1 | 2 | 4)).count();
    let walls_at_start = solid(w);
    let mut rides: HashMap<u32, (u8, u8)> = HashMap::new();
    // Per troop (by team, kind and seed): where it was half a second ago,
    // its move before that, and when it turned round.
    let mut trail: HashMap<(u8, u8, u16), (Vec2, Vec2, Vec<f32>)> = HashMap::new();
    // LAB_TURN_DT: how often to look, s.
    let look_dt: f32 = std::env::var("LAB_TURN_DT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.5);
    let least = look_dt.min(0.5);
    let half = ((look_dt / dt) as usize).max(1);
    // For buzzing: the last 2 s of each troop's places, every 0.1 s.
    let tenth = ((0.1 / dt) as usize).max(1);
    let mut places: HashMap<(u8, u8, u16), std::collections::VecDeque<Vec2>> = HashMap::new();
    for s in 0..(secs / dt) as usize {
        w.step(dt);
        if (s + 1) % tenth == 0 {
            for u in w.units.iter().filter(|u| u.team == side && u.hp > 0.0 && !u.kind.is_static() && u.ride == NONE) {
                let q = places.entry((u.team, u.kind as u8, u.seed)).or_default();
                if q.back().is_some_and(|p| p.distance(u.pos) > u.kind.stats().speed * 0.3 + 0.5) {
                    q.clear();
                }
                q.push_back(u.pos);
                if q.len() > 21 {
                    q.pop_front();
                }
                if q.len() < 21 {
                    continue;
                }
                let path: f32 = q.iter().zip(q.iter().skip(1)).map(|(a, b)| a.distance(*b)).sum();
                let net = q[0].distance(q[20]);
                if path > 2.5 && net < path * 0.25 {
                    r.buzz += 0.1;
                    r.buzz_by[u.kind as usize] += 0.1;
                    let reach = |o: &Unit| o.pos.distance(u.pos) <= u.kind.stats().range + 2.0;
                    if u.squad != NONE {
                        r.buzz_block += 0.1;
                    } else if u.flags & F_ENGAGED != 0 {
                        r.buzz_firing += 0.1;
                    } else if w.units.get(u.target as usize).is_some_and(|o| o.team != u.team && o.hp > 0.0 && reach(o)) {
                        r.buzz_target += 0.1;
                    } else {
                        r.buzz_other += 0.1;
                    }
                    buzz_sample(w, u, path, net);
                }
            }
        }
        if (s + 1) % half == 0 {
            for u in w.units.iter().filter(|u| u.team == side && u.hp > 0.0 && !u.kind.is_static() && u.ride == NONE) {
                r.watched += look_dt;
                let key = (u.team, u.kind as u8, u.seed);
                let e = trail.entry(key).or_insert((u.pos, Vec2::ZERO, Vec::new()));
                let mv = u.pos - e.0;
                // Two troops can share a seed: a move no troop could make
                // in half a second is another one's.
                if mv.length() > u.kind.stats().speed * look_dt * 1.6 + 0.5 {
                    *e = (u.pos, Vec2::ZERO, std::mem::take(&mut e.2));
                    continue;
                }
                if mv.length() > least && e.1.length() > least && mv.dot(e.1) < -0.5 * mv.length() * e.1.length() {
                    r.turns += 1;
                    r.turns_by[u.kind as usize] += 1;
                    let reach = |o: &Unit| o.pos.distance(u.pos) <= u.kind.stats().range + 2.0;
                    if u.squad != NONE {
                        r.turns_block += 1;
                    } else if w.units.get(u.target as usize).is_some_and(|o| o.team != u.team && o.hp > 0.0 && reach(o)) {
                        r.turns_fighting += 1;
                    } else {
                        r.turns_loose += 1;
                    }
                    e.2.push(w.time);
                    turn_sample(w, u, mv, e.1);
                }
                e.1 = if mv.length() > least { mv } else { e.1 * 0.0 };
                e.0 = u.pos;
            }
        }
        for &c in &w.carriers {
            let Some(u) = w.units.get(c as usize).filter(|u| u.kind == Kind::Carrier && u.team == side) else { continue };
            let was = rides.insert(c, (u.task, u.aboard)).unwrap_or((u.task, u.aboard));
            r.boards += u.aboard.saturating_sub(was.1) as u32;
            r.trips += (u.task == TASK_UNLOAD && was.0 != TASK_UNLOAD) as u32;
        }
        if shots.len() > 4 && shots[4..].iter().any(|&t| (t / dt) as usize == s + 1) {
            println!("-- t={:.0}s", w.time);
            map(w, Vec2::new(shots[0], shots[1]), Vec2::new(shots[2], shots[3]));
        }
        // LAB_UNIT=seed,from,until: that troop of the side watched every 0.25 s.
        if let Some(v) = std::env::var("LAB_UNIT").ok() {
            let a: Vec<f32> = v.split(',').filter_map(|s| s.parse().ok()).collect();
            if a.len() == 3 && (s + 1) % 15 == 0 && w.time >= a[1] && w.time < a[2] {
                if let Some(u) = w.units.iter().find(|u| u.team == side && u.seed == a[0] as u16 && u.hp > 0.0) {
                    let tgt = w.units.get(u.target as usize).map(|o| (o.kind.name(), o.pos.distance(u.pos) as i32, o.team));
                    let known = u.known() & w.foes[u.team as usize];
                    let way = w.flow.way(u.team as usize, known, w.foes[u.team as usize], u.pos);
                    let fd = way.map_or(u16::MAX, |k| w.flow.dist_at(k, u.pos));
                    let route = way.and_then(|k| w.flow.dir(k, u.pos, &w.walls));
                    println!(
                        "   [unit] t={:.2} pos ({:.1},{:.1}) vel ({:.1},{:.1}) tgt {:?} flags {:#010b} mood {} role {} spot {} fd {} way {:?} route {:?} in_fire {} flank fd {}",
                        w.time, u.pos.x, u.pos.y, u.vel.x, u.vel.y, tgt, u.flags, u.mood, u.role, u.spot, fd, way, route.map(|d| ((d.x * 10.0).round() / 10.0, (d.y * 10.0).round() / 10.0)), w.brain.in_fire(u.pos, u.team), w.flow.dist_at(crate::sim::flow::TO_FLANK + u.team as usize, u.pos)
                    );
                }
            }
        }
        // LAB_TRACK=block,until: that block every 0.25 s until then.
        if let Some((b, until)) = std::env::var("LAB_TRACK").ok().and_then(|v| {
            let mut it = v.split(',').filter_map(|s| s.parse::<f32>().ok());
            Some((it.next()? as usize, it.next().unwrap_or(30.0)))
        }) {
            if (s + 1) % 15 == 0 && w.time < until && w.time >= std::env::var("LAB_TRACK_FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0) {
                if let Some(q) = w.squads.get(b) {
                    let cmd = &w.brain.command[q.team as usize];
                    let flow = q.way.and_then(|way| w.flow.dir(way, q.pos, &w.walls));
                    let army = nearest_enemy_army(&w.centroids, q.known, q.pos).map(|p| (p - q.pos).normalize_or_zero());
                    println!(
                        "   [block {b}] t={:.2} pos ({:.1},{:.1}) v ({:.2},{:.2}) fd {} way {:?} flow {:?} army {:?} halted {} engaged {} broken {} reserve {} | cmd hold {} regroup {} reserve {} axis ({:.2},{:.2}) led {}",
                        w.time, q.pos.x, q.pos.y, q.vel.x, q.vel.y, q.fd, q.way, flow.map(|d| (d.x * 100.0).round() / 100.0 + (d.y * 100.0).round() / 100.0 * 0.0).zip(flow.map(|d| (d.y * 100.0).round() / 100.0)),
                        army.map(|d| ((d.x * 100.0).round() / 100.0, (d.y * 100.0).round() / 100.0)), q.halted, q.engaged, q.broken, q.reserve, cmd.hold, cmd.regroup, cmd.reserve, cmd.axis.x, cmd.axis.y, cmd.led
                    );
                }
            }
        }
        // LAB_BLOCKS=kind: that kind's blocks every 5 s.
        if let Ok(k) = std::env::var("LAB_BLOCKS") {
            if (s + 1) % 300 == 0 {
                let cmd = &w.brain.command[side as usize];
                println!("-- t={:.0}s hold {} front {} body {} fire {:.1} reserve {} regroup {} siege {} led {}", w.time, cmd.hold, cmd.front, cmd.body, cmd.fire, cmd.reserve, cmd.regroup, cmd.siege, cmd.led);
                for q in w.squads.iter().filter(|q| q.team == side && q.kind.name().contains(k.as_str()) && q.count > 0) {
                    println!(
                        "   {} ({:.0},{:.0}) v {:.1} n {} fd {} way {:?} broken {} halted {} engaged {} fire {:.1} reserve {} stalled {:.1} fear {:.2}",
                        q.kind.name(), q.pos.x, q.pos.y, q.vel.length(), q.count, q.fd, q.way, q.broken, q.halted, q.engaged, q.fire, q.reserve, q.stalled, q.fear
                    );
                }
            }
        }
        look(w, side, dt, &mut r);
        if (s + 1) % per == 0 {
            let t = side as usize;
            let foes: usize = (0..MAX_TEAMS).filter(|&e| e != t).map(|e| w.team_total(e) as usize).sum();
            let gap = w.centroids[t]
                .and_then(|p| (0..MAX_TEAMS).filter(|&e| e != t).filter_map(|e| w.centroids[e]).map(|q| q.distance(p)).reduce(f32::min))
                .unwrap_or(0.0);
            r.trace.push((w.time, w.team_total(t) as usize, foes, gap));
        }
    }
    r.walls_lost = walls_at_start.saturating_sub(solid(w));
    r.ditherers = trail.values().filter(|e| e.2.windows(6).any(|k| k[5] - k[0] <= 60.0)).count();
    r
}

/// With LAB_BUZZ=s set: a few troops buzzing back and forth, from s seconds in.
fn buzz_sample(w: &World, u: &Unit, path: f32, net: f32) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SHOWN: AtomicU32 = AtomicU32::new(0);
    let Some(from) = std::env::var("LAB_BUZZ").ok().and_then(|v| v.parse::<f32>().ok()) else { return };
    if w.time < from || w.tick % 30 != 0 || SHOWN.fetch_add(1, Ordering::Relaxed) > 50 {
        return;
    }
    let tgt = w.units.get(u.target as usize).map(|o| (o.kind.name(), o.pos.distance(u.pos) as i32, o.team));
    let block = w.squads.get(u.squad as usize).map(|q| {
        format!(" block {} (pos ({:.0},{:.0}) v ({:.1},{:.1}) fd {} halted {} broken {} engaged {} way {:?})", u.squad, q.pos.x, q.pos.y, q.vel.x, q.vel.y, q.fd, q.halted, q.broken, q.engaged, q.way)
    });
    println!(
        "   [buzz] t={:.1} {} at ({:.0},{:.0}) path {path:.1} net {net:.1} vel ({:.1},{:.1}) tgt {:?} mood {} role {} task {} flags {:#010b} fear {:.2} hp {:.0}{}",
        w.time, u.kind.name(), u.pos.x, u.pos.y, u.vel.x, u.vel.y, tgt, u.mood, u.role, u.task, u.flags, u.fear, u.hp, block.unwrap_or_default()
    );
}

/// With LAB_TURNS=s set: a few troops turning right round, from s seconds in.
fn turn_sample(w: &World, u: &Unit, mv: Vec2, before: Vec2) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SHOWN: AtomicU32 = AtomicU32::new(0);
    let Some(from) = std::env::var("LAB_TURNS").ok().and_then(|v| v.parse::<f32>().ok()) else { return };
    if w.time < from || SHOWN.fetch_add(1, Ordering::Relaxed) > std::env::var("LAB_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(60) {
        return;
    }
    let tgt = w.units.get(u.target as usize).map(|o| (o.kind.name(), o.pos.distance(u.pos) as i32, o.team));
    let block = w.squads.get(u.squad as usize).map(|q| {
        format!(" block {} (pos ({:.0},{:.0}) v ({:.1},{:.1}) fd {} halted {} broken {} engaged {} way {:?})", u.squad, q.pos.x, q.pos.y, q.vel.x, q.vel.y, q.fd, q.halted, q.broken, q.engaged, q.way)
    });
    println!(
        "   [turn] #{} t={:.1} {} at ({:.0},{:.0}) moved ({:.1},{:.1}) after ({:.1},{:.1}) tgt {:?} mood {} role {} task {} flags {:#010b} fear {:.2} hp {:.0}{}",
        u.seed, w.time, u.kind.name(), u.pos.x, u.pos.y, mv.x, mv.y, before.x, before.y, tgt, u.mood, u.role, u.task, u.flags, u.fear, u.hp, block.unwrap_or_default()
    );
}

fn look(w: &World, side: u8, dt: f32, r: &mut Report) {
    let t = side as usize;
    let cmd = &w.brain.command[t];
    let foes_left = (0..MAX_TEAMS).any(|e| e != t && w.team_total(e) > 0);
    let mut block_hit = vec![false; w.squads.len()];
    for u in &w.units {
        if u.team != side || u.hp <= 0.0 || u.kind.is_static() || u.kind == Kind::Carrier {
            continue;
        }
        let still = u.vel.length() < 0.6;
        // Fighting: firing, healing, or with an enemy in reach.
        let reach = |o: &Unit| o.pos.distance(u.pos) <= u.kind.stats().range + o.kind.stats().radius + u.kind.stats().radius + 1.5;
        let busy = u.flags & (F_ENGAGED | F_HEALING) != 0 || w.units.get(u.target as usize).is_some_and(|o| o.team != u.team && o.hp > 0.0 && reach(o));
        if foes_left && still && !busy && u.flags & F_HOLD == 0 && near_wall(&w.walls, u.pos) {
            r.walled += dt;
            let fd = w.flow.dist_at(t, u.pos);
            sample(w, u, "walled", fd);
        }
        if u.hit <= 0.0 {
            continue;
        }
        let k = u.kind as usize;
        r.hit += dt;
        r.hit_by[k] += dt;
        if !still || busy {
            continue;
        }
        r.idle += dt;
        r.idle_by[k] += dt;
        if u.squad != NONE {
            block_hit[u.squad as usize] = true;
            continue;
        }
        let fd = w.flow.dist_at(t, u.pos);
        let l = &mut r.loose;
        if u.role == ROLE_RESERVE {
            l.reserve += dt;
        } else if matches!(u.mood, MOOD_BROKEN | MOOD_DESPERATE) {
            l.broken += dt;
        } else if u.mood == MOOD_PINNED {
            l.pinned += dt;
        } else if u.flags & F_HOLD != 0 {
            l.cover += dt;
        } else if cmd.hold > 0 && fd < cmd.hold {
            l.gathering += dt;
        } else if fd == UNREACHABLE {
            l.no_way += dt;
            sample(w, u, "no way", fd);
        } else {
            l.other += dt;
            sample(w, u, "other", fd);
        }
    }
    for (i, q) in w.squads.iter().enumerate() {
        if !block_hit[i] || q.broken || q.team != side {
            continue;
        }
        let kept = q.reserve && cmd.reserve && q.fd != UNREACHABLE && q.fd < cmd.front.saturating_add(RESERVE_BACK);
        let b = &mut r.blocks;
        if kept {
            b.reserve += dt;
        } else if cmd.regroup && q.fd < cmd.hold {
            b.regroup += dt;
        } else if cmd.hold > 0 && q.fd < cmd.hold && !q.engaged {
            b.gathering += dt;
        } else if q.halted {
            b.halted += dt;
        } else if q.way.is_none() {
            b.no_way += dt;
        } else if q.fd == UNREACHABLE {
            b.shut_in += dt;
        } else {
            b.other += dt;
        }
    }
}

/// With LAB_WHY set: a few troops standing still under fire, or at a wall, as they are.
fn sample(w: &World, u: &Unit, why: &str, fd: u16) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SHOWN: AtomicU32 = AtomicU32::new(0);
    // LAB_WHY=s: from s seconds in.
    let from: f32 = std::env::var("LAB_WHY").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    if std::env::var("LAB_WHY").is_err() || w.time < from || (w.tick % 60 != 0) || SHOWN.fetch_add(1, Ordering::Relaxed) > 40 {
        return;
    }
    let tgt = w.units.get(u.target as usize).map(|o| (o.kind.name(), o.pos.distance(u.pos) as i32, o.team));
    let block = w.squads.get(u.squad as usize).map(|q| {
        format!(" block {} (v {:.1} fd {} halted {} broken {} engaged {} fire {:.1} way {:?})", u.squad, q.vel.length(), q.fd, q.halted, q.broken, q.engaged, q.fire, q.way)
    });
    println!(
        "   [{why}] t={:.1} {} at ({:.0},{:.0}) fd {fd} tgt {:?} mood {} role {} task {} flags {:#010b} fear {:.2} known {:#x} hp {:.0}{}",
        w.time, u.kind.name(), u.pos.x, u.pos.y, tgt, u.mood, u.role, u.task, u.flags, u.fear, u.known(), u.hp, block.unwrap_or_default()
    );
}

/// Up against a wall, half wall or sandbags (not trees or water: troops
/// stand among those all the time).
fn near_wall(walls: &Walls, p: Vec2) -> bool {
    let (x, y) = Walls::cell_of(p);
    (-1..=1).any(|dy| (-1..=1).any(|dx| walls.in_bounds(x + dx, y + dy) && matches!(walls.get(x + dx, y + dy), 1 | 2 | 4)))
}

pub use crate::scenarios::blocks;

/// Loose troops of `kind` in rows filling the box from `a` to `b`.
pub fn crowd(w: &mut World, kind: Kind, team: u8, a: Vec2, b: Vec2, facing: Vec2) -> usize {
    place_formation(w, &FormationPreview { kind, team, a, b, spacing: 1.6, block: 0, facing })
}

/// Red holds a small fort like the "Teeny Red Fort": a ring of wire, half
/// walls with a few walls, snipers, infantry, shotgunners and MG nests. Its
/// middle is at `at`, and its open side faces +x.
pub fn small_fort(w: &mut World, at: Vec2) {
    let (x0, y0) = (at.x - 36.0, at.y - 36.0);
    let paint = |w: &mut World, a: (f32, f32), b: (f32, f32), t: Tile, wide: f32| {
        w.walls.paint_line(Vec2::new(x0 + a.0, y0 + a.1), Vec2::new(x0 + b.0, y0 + b.1), wide, t);
    };
    // Wire, four cells thick, all round but for a way in on the far side.
    for (a, b) in [((0.0, 0.0), (72.0, 0.0)), ((72.0, 0.0), (72.0, 72.0)), ((72.0, 72.0), (0.0, 72.0)), ((0.0, 72.0), (0.0, 0.0))] {
        paint(w, a, b, Tile::Wire, 3.0);
    }
    paint(w, (0.0, 30.0), (0.0, 42.0), Tile::Empty, 4.0);
    // Half walls round the yard, walls at the corners.
    for (a, b) in [((12.0, 12.0), (56.0, 12.0)), ((56.0, 12.0), (56.0, 60.0)), ((56.0, 60.0), (12.0, 60.0)), ((12.0, 60.0), (12.0, 12.0))] {
        paint(w, a, b, Tile::HalfWall, 1.0);
    }
    for c in [(12.0, 12.0), (56.0, 12.0), (56.0, 60.0), (12.0, 60.0)] {
        paint(w, (c.0 - 2.0, c.1), (c.0 + 2.0, c.1), Tile::Wall, 2.0);
    }
    paint(w, (56.0, 34.0), (56.0, 38.0), Tile::Empty, 1.0);
    let o = Vec2::new(x0, y0);
    crowd(w, Kind::Infantry, 0, o + Vec2::new(16.0, 16.0), o + Vec2::new(40.0, 56.0), Vec2::X);
    crowd(w, Kind::Shotgunner, 0, o + Vec2::new(44.0, 16.0), o + Vec2::new(52.0, 56.0), Vec2::X);
    crowd(w, Kind::Sniper, 0, o + Vec2::new(78.0, 20.0), o + Vec2::new(90.0, 52.0), Vec2::X);
    w.place(Kind::MgNest, 0, o + Vec2::new(54.0, 22.0), Vec2::X);
    w.place(Kind::MgNest, 0, o + Vec2::new(54.0, 50.0), Vec2::X);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> World {
        let mut w = World::new();
        w.place_intel = true;
        w
    }

    fn mean_x(w: &World, team: u8, kind: Kind) -> f32 {
        let xs: Vec<f32> = w.units.iter().filter(|u| u.team == team && u.kind == kind).map(|u| u.pos.x).collect();
        xs.iter().sum::<f32>() / xs.len().max(1) as f32
    }

    fn count(w: &World, team: u8, kind: Kind) -> usize {
        w.units.iter().filter(|u| u.team == team && u.kind == kind).count()
    }

    fn yard(w: &mut World, lo: Vec2, hi: Vec2, tile: Tile) {
        let (a, b, c, d) = (lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y));
        for (p, q) in [(a, b), (b, c), (c, d), (d, a)] {
            w.walls.paint_line(p, q, 1.0, tile);
        }
    }

    #[test]
    fn blocks_shot_at_from_beyond_their_reach_go_in_instead_of_waiting_for_the_army() {
        // The leading blocks are in the snipers' reach and the rest of the
        // army far behind: gathering would hold them there.
        let mut w = fresh();
        crowd(&mut w, Kind::Sniper, 0, Vec2::new(300.0, 470.0), Vec2::new(306.0, 530.0), Vec2::X);
        blocks(&mut w, Kind::Bomber, 1, Vec2::new(405.0, 440.0), Vec2::new(425.0, 490.0), 10, -Vec2::X);
        blocks(&mut w, Kind::Swordsman, 1, Vec2::new(405.0, 510.0), Vec2::new(425.0, 560.0), 10, -Vec2::X);
        blocks(&mut w, Kind::Infantry, 1, Vec2::new(680.0, 400.0), Vec2::new(760.0, 600.0), 10, -Vec2::X);
        let (bombers, blades) = (mean_x(&w, 1, Kind::Bomber), mean_x(&w, 1, Kind::Swordsman));
        // Strung out like this, the army gathers on its leaders at the start.
        w.recount();
        let mut gathered = false;
        for _ in 0..30 {
            w.step(1.0 / 60.0);
            gathered |= w.brain.command[1].gathering();
        }
        assert!(gathered, "the army never gathered, so this proves nothing");
        let r = play(&mut w, 1, 14.0, 14.0);
        assert!(r.hit > 0.0, "nobody was shot");
        assert!(mean_x(&w, 1, Kind::Swordsman) < blades - 30.0, "the swordsmen stood: {} from {blades}", mean_x(&w, 1, Kind::Swordsman));
        assert!(count(&w, 1, Kind::Bomber) == 0 || mean_x(&w, 1, Kind::Bomber) < bombers - 30.0, "the bombers stood");
        assert!(r.idle_share() < 0.1, "{:.0}% of hits taken standing still", r.idle_share() * 100.0);
    }

    #[test]
    fn carriers_dont_keep_picking_up_the_troops_they_let_out() {
        let mut w = fresh();
        for k in 0..4 {
            w.place(Kind::Carrier, 5, Vec2::new(300.0 + k as f32 * 14.0, 300.0), Vec2::X);
        }
        crowd(&mut w, Kind::Infantry, 5, Vec2::new(280.0, 270.0), Vec2::new(360.0, 330.0), Vec2::X);
        crowd(&mut w, Kind::Infantry, 1, Vec2::new(760.0, 700.0), Vec2::new(790.0, 760.0), -Vec2::X);
        let r = play(&mut w, 5, 60.0, 60.0);
        assert!(r.boards <= 10 && r.trips <= 8, "{} got in, {} trips", r.boards, r.trips);
    }

    #[test]
    fn bombers_blow_open_a_sealed_yard_and_the_army_storms_it() {
        let mut w = fresh();
        yard(&mut w, Vec2::new(300.0, 460.0), Vec2::new(360.0, 540.0), Tile::Wall);
        crowd(&mut w, Kind::Infantry, 0, Vec2::new(310.0, 470.0), Vec2::new(350.0, 530.0), Vec2::X);
        let red = count(&w, 0, Kind::Infantry);
        blocks(&mut w, Kind::Bomber, 1, Vec2::new(430.0, 460.0), Vec2::new(450.0, 540.0), 10, -Vec2::X);
        blocks(&mut w, Kind::Infantry, 1, Vec2::new(470.0, 440.0), Vec2::new(510.0, 560.0), 10, -Vec2::X);
        let r = play(&mut w, 1, 90.0, 90.0);
        assert!(r.walls_lost > 0, "no way blown in");
        assert!(count(&w, 0, Kind::Infantry) * 5 < red, "{} of {red} still hold out", count(&w, 0, Kind::Infantry));
    }

    #[test]
    fn tank_blocks_drive_into_a_sealed_yard() {
        // Tanks go through walls: walled off is no reason for them to wait.
        let mut w = fresh();
        yard(&mut w, Vec2::new(300.0, 460.0), Vec2::new(360.0, 540.0), Tile::Wall);
        crowd(&mut w, Kind::Infantry, 0, Vec2::new(310.0, 470.0), Vec2::new(350.0, 530.0), Vec2::X);
        let red = count(&w, 0, Kind::Infantry);
        blocks(&mut w, Kind::Tank, 1, Vec2::new(430.0, 470.0), Vec2::new(470.0, 530.0), 3, -Vec2::X);
        // Blue has had a good look round: it knows there's no way in.
        w.recount();
        w.step(1.0 / 60.0);
        for (i, &t) in w.walls.tile.iter().enumerate() {
            if t != 0 {
                w.beliefs.seen[i] |= 1 << 1;
            }
        }
        w.beliefs.version += 1;
        play(&mut w, 1, 1.0, 1.0);
        assert!(w.squads.iter().filter(|q| q.team == 1 && q.count > 0).all(|q| q.fd == UNREACHABLE), "blue thinks there's a way in");
        let r = play(&mut w, 1, 90.0, 90.0);
        assert!(r.walls_lost > 0, "no way broken in");
        assert!(count(&w, 0, Kind::Infantry) * 2 < red, "{} of {red} still hold out", count(&w, 0, Kind::Infantry));
    }

    #[test]
    fn walled_off_troops_wait_back_from_the_wall_out_of_the_fire() {
        // Snipers behind half walls with no way in: swordsmen can do nothing
        // there but die. They keep out of the reach they've felt.
        let mut w = fresh();
        yard(&mut w, Vec2::new(300.0, 470.0), Vec2::new(330.0, 530.0), Tile::HalfWall);
        crowd(&mut w, Kind::Sniper, 0, Vec2::new(306.0, 476.0), Vec2::new(324.0, 524.0), Vec2::X);
        crowd(&mut w, Kind::Swordsman, 1, Vec2::new(400.0, 460.0), Vec2::new(420.0, 540.0), -Vec2::X);
        let blades = count(&w, 1, Kind::Swordsman);
        let r = play(&mut w, 1, 60.0, 60.0);
        let left = count(&w, 1, Kind::Swordsman);
        assert!(left * 10 >= blades * 6, "{left} of {blades} swordsmen left");
        assert!(mean_x(&w, 1, Kind::Swordsman) > 315.0 + 120.0, "swordsmen at x {}", mean_x(&w, 1, Kind::Swordsman));
        assert!(r.walled < 30.0, "{:.0} troop-s against the wall", r.walled);
    }

    #[test]
    fn blocks_shut_out_of_a_sealed_fort_dont_stand_at_its_wall_under_its_mortars() {
        // The Red Fort's east side: walls all round, nothing to blow a way
        // in, and mortars inside. Blue walks round looking for a way in;
        // once it knows there is none, it waits out of the mortars' reach
        // instead of standing at the wall being shelled.
        let mut w = fresh();
        yard(&mut w, Vec2::new(300.0, 440.0), Vec2::new(380.0, 560.0), Tile::Wall);
        crowd(&mut w, Kind::Infantry, 0, Vec2::new(310.0, 450.0), Vec2::new(330.0, 550.0), Vec2::X);
        let mortars: Vec<Vec2> = (0..3).map(|k| Vec2::new(350.0, 470.0 + k as f32 * 30.0)).collect();
        for &m in &mortars {
            w.place(Kind::MortarNest, 0, m, Vec2::X);
        }
        blocks(&mut w, Kind::Infantry, 1, Vec2::new(470.0, 430.0), Vec2::new(520.0, 570.0), 10, -Vec2::X);
        play(&mut w, 1, 110.0, 110.0);
        let blocks_out = w.squads.iter().filter(|q| q.team == 1 && q.count > 0 && !q.broken).all(|q| q.fd == UNREACHABLE);
        assert!(blocks_out, "blue still thinks there's a way in");
        let blue = count(&w, 1, Kind::Infantry);
        let r = play(&mut w, 1, 40.0, 40.0);
        let left = count(&w, 1, Kind::Infantry);
        let reach = Kind::MortarNest.stats().range;
        let in_reach = w.units.iter().filter(|u| u.team == 1 && u.hp > 0.0 && mortars.iter().any(|m| m.distance(u.pos) < reach)).count();
        assert!(r.walled < 20.0, "{:.0} troop-s standing at the wall", r.walled);
        assert!(in_reach * 20 < left, "{in_reach} of {left} still in the mortars' reach");
        assert!(left * 10 >= blue * 9, "{} of {blue} lost waiting", blue - left);
    }

    /// Three armies in blocks, top, middle and bottom. How many times the
    /// middle one's blocks turned right round, over `secs`, looking every
    /// `every` seconds.
    fn middle_turns(secs: f32, every: f32) -> (usize, usize) {
        let mut w = fresh();
        for (team, y) in [(0u8, 250.0), (1u8, 500.0), (2u8, 750.0)] {
            for (i, kind) in [Kind::Heavy, Kind::Infantry].into_iter().enumerate() {
                let x = 360.0 + i as f32 * 70.0;
                let pv = FormationPreview { kind, team, a: Vec2::new(x, y - 15.0), b: Vec2::new(x + 60.0, y + 15.0), spacing: 2.0, block: 10, facing: Vec2::Y };
                place_formation(&mut w, &pv);
            }
        }
        w.recount();
        let mine: Vec<usize> = (0..w.squads.len()).filter(|&i| w.squads[i].team == 1).collect();
        let mut last: Vec<(Vec2, Vec2)> = mine.iter().map(|&i| (w.squads[i].pos, Vec2::ZERO)).collect();
        let mut turns = 0;
        let per = (every * 60.0) as usize;
        for s in 0..(secs * 60.0) as usize {
            w.step(1.0 / 60.0);
            if (s + 1) % per != 0 {
                continue;
            }
            for (k, &i) in mine.iter().enumerate() {
                let q = &w.squads[i];
                let mv = q.pos - last[k].0;
                let before = last[k].1;
                if mv.length() > every * 0.4 && before.length() > every * 0.4 && mv.dot(before) < 0.0 {
                    turns += 1;
                }
                last[k] = (q.pos, if mv.length() > every * 0.4 { mv } else { Vec2::ZERO });
            }
        }
        (turns, mine.len())
    }

    #[test]
    fn blocks_between_two_armies_dont_march_back_and_forth() {
        // Halfway between two enemies, the nearer one changes back and
        // forth as they come on; and a block in a crowd once found its way
        // led round itself, one side and then the other.
        let (turns, blocks) = middle_turns(40.0, 1.0);
        assert!(turns <= blocks / 4, "{turns} turns about among {blocks} blocks");
    }

    /// Every lab battle, printed. `cargo test --release lab_report -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn lab_report() {
        let only = std::env::var("LAB").unwrap_or_default();
        let want = |name: &str| only.is_empty() || name.contains(&only);
        // Blocks of each sort walk up on snipers that outrange them.
        for kind in [Kind::Swordsman, Kind::Bomber, Kind::Infantry, Kind::Heavy, Kind::Shotgunner, Kind::Flamer] {
            let name = format!("snipers vs {} blocks", kind.name());
            if !want(&name) {
                continue;
            }
            let mut w = fresh();
            crowd(&mut w, Kind::Sniper, 0, Vec2::new(300.0, 440.0), Vec2::new(312.0, 580.0), Vec2::X);
            blocks(&mut w, kind, 1, Vec2::new(410.0, 420.0), Vec2::new(470.0, 600.0), 10, -Vec2::X);
            play(&mut w, 1, 60.0, 10.0).print(&name);
        }
        if want("small fort") {
            let mut w = fresh();
            small_fort(&mut w, Vec2::new(300.0, 500.0));
            blocks(&mut w, Kind::Bomber, 1, Vec2::new(450.0, 420.0), Vec2::new(490.0, 520.0), 10, -Vec2::X);
            blocks(&mut w, Kind::Swordsman, 1, Vec2::new(450.0, 540.0), Vec2::new(490.0, 620.0), 10, -Vec2::X);
            blocks(&mut w, Kind::Infantry, 1, Vec2::new(520.0, 420.0), Vec2::new(580.0, 620.0), 10, -Vec2::X);
            blocks(&mut w, Kind::Tank, 1, Vec2::new(600.0, 460.0), Vec2::new(640.0, 560.0), 4, -Vec2::X);
            play(&mut w, 1, 120.0, 10.0).print("small fort");
        }
        if want("Orange Barraks") && crate::presets::load("Orange Barraks", &mut World::new()).is_ok() {
            let mut w = fresh();
            crate::presets::load("Orange Barraks", &mut w).unwrap();
            describe(&w);
            let teams: Vec<u8> = (0..MAX_TEAMS as u8).filter(|&t| w.units.iter().any(|u| u.team == t)).collect();
            for &t in &teams {
                for (defend, foes) in [(false, false), (true, false), (false, true), (true, true)] {
                    let mut w2 = fresh();
                    crate::presets::load("Orange Barraks", &mut w2).unwrap();
                    for u in w2.units.iter_mut().filter(|u| u.kind == Kind::Barracks) {
                        u.garrison = Kind::Infantry as u8;
                        u.defend = defend;
                    }
                    if foes {
                        blocks(&mut w2, Kind::Infantry, 1, Vec2::new(500.0, 300.0), Vec2::new(600.0, 400.0), 10, Vec2::X);
                    }
                    play(&mut w2, t, 120.0, 20.0).print(&format!("Orange Barraks of rifles, team {t}, defend {defend}, enemy {foes}"));
                }
            }
        }
        for name in ["Teeny Red Fort", "Red Fort"] {
            if !want(name) || crate::presets::load(name, &mut World::new()).is_err() {
                continue;
            }
            let mut w = fresh();
            crate::presets::load(name, &mut w).unwrap();
            w.place_intel = true;
            if std::env::var("LAB_DESCRIBE").is_ok() {
                describe(&w);
            }
            crate::scenarios::attack_east(&mut w);
            play(&mut w, 1, 120.0, 10.0).print(name);
        }
        if want("building") {
            // A walled house with its door on the far side.
            let mut w = fresh();
            for (p, q) in [((300.0, 460.0), (360.0, 460.0)), ((360.0, 460.0), (360.0, 540.0)), ((360.0, 540.0), (300.0, 540.0)), ((300.0, 540.0), (300.0, 460.0))] {
                w.walls.paint_line(Vec2::new(p.0, p.1), Vec2::new(q.0, q.1), 1.0, Tile::Wall);
            }
            w.walls.paint_line(Vec2::new(300.0, 494.0), Vec2::new(300.0, 506.0), 1.0, Tile::Empty);
            crowd(&mut w, Kind::Infantry, 0, Vec2::new(310.0, 470.0), Vec2::new(350.0, 530.0), -Vec2::X);
            blocks(&mut w, Kind::Infantry, 1, Vec2::new(420.0, 440.0), Vec2::new(480.0, 560.0), 10, -Vec2::X);
            play(&mut w, 1, 90.0, 10.0).print("building, door on the far side");
        }
        if want("mortars") {
            let mut w = fresh();
            for k in 0..6 {
                w.place(Kind::MortarNest, 0, Vec2::new(250.0, 460.0 + k as f32 * 16.0), Vec2::X);
            }
            crowd(&mut w, Kind::Infantry, 0, Vec2::new(262.0, 450.0), Vec2::new(280.0, 560.0), Vec2::X);
            blocks(&mut w, Kind::Swordsman, 1, Vec2::new(400.0, 430.0), Vec2::new(440.0, 590.0), 10, -Vec2::X);
            blocks(&mut w, Kind::Infantry, 1, Vec2::new(460.0, 430.0), Vec2::new(500.0, 590.0), 10, -Vec2::X);
            play(&mut w, 1, 90.0, 10.0).print("mortars vs blocks");
        }
        if want("carriers") {
            // After a fight: troops about their parked carriers, the next
            // enemy a long way off.
            let mut w = fresh();
            for k in 0..8 {
                let p = Vec2::new(300.0 + (k % 4) as f32 * 14.0, 300.0 + (k / 4) as f32 * 16.0);
                w.place(Kind::Carrier, 5, p, Vec2::X);
            }
            crowd(&mut w, Kind::Infantry, 5, Vec2::new(280.0, 270.0), Vec2::new(380.0, 350.0), Vec2::X);
            crowd(&mut w, Kind::Infantry, 1, Vec2::new(760.0, 700.0), Vec2::new(790.0, 760.0), -Vec2::X);
            play(&mut w, 5, 90.0, 15.0).print("carriers parked among an army");
        }
        if want("sealed") {
            // A walled yard with no way in, attacked by bombers and infantry.
            let mut w = fresh();
            for (p, q) in [((300.0, 440.0), (380.0, 440.0)), ((380.0, 440.0), (380.0, 560.0)), ((380.0, 560.0), (300.0, 560.0)), ((300.0, 560.0), (300.0, 440.0))] {
                w.walls.paint_line(Vec2::new(p.0, p.1), Vec2::new(q.0, q.1), 1.0, Tile::Wall);
            }
            crowd(&mut w, Kind::Infantry, 0, Vec2::new(310.0, 450.0), Vec2::new(370.0, 550.0), Vec2::X);
            blocks(&mut w, Kind::Bomber, 1, Vec2::new(470.0, 440.0), Vec2::new(500.0, 560.0), 10, -Vec2::X);
            blocks(&mut w, Kind::Infantry, 1, Vec2::new(520.0, 420.0), Vec2::new(580.0, 580.0), 10, -Vec2::X);
            play(&mut w, 1, 120.0, 15.0).print("sealed yard, bombers and infantry");
        }
        if want("railgun") {
            // Railgunner blocks against rifle blocks, then a Super Railgunner
            // walking into an army.
            let mut w = fresh();
            blocks(&mut w, Kind::Railgunner, 0, Vec2::new(300.0, 420.0), Vec2::new(340.0, 580.0), 10, Vec2::X);
            blocks(&mut w, Kind::Infantry, 1, Vec2::new(520.0, 420.0), Vec2::new(560.0, 580.0), 10, -Vec2::X);
            play(&mut w, 1, 90.0, 10.0).print("railgunners vs rifle blocks, watching the rifles");
            let mut w = fresh();
            blocks(&mut w, Kind::Railgunner, 0, Vec2::new(300.0, 420.0), Vec2::new(340.0, 580.0), 10, Vec2::X);
            blocks(&mut w, Kind::Infantry, 1, Vec2::new(520.0, 420.0), Vec2::new(560.0, 580.0), 10, -Vec2::X);
            play(&mut w, 0, 90.0, 10.0).print("railgunners vs rifle blocks, watching the railgunners");
            let mut w = fresh();
            for k in 0..3 {
                w.spawn(Kind::SuperRailgunner, 0, Vec2::new(300.0, 470.0 + k as f32 * 30.0), Vec2::X);
            }
            blocks(&mut w, Kind::Infantry, 1, Vec2::new(500.0, 400.0), Vec2::new(560.0, 600.0), 10, -Vec2::X);
            blocks(&mut w, Kind::Heavy, 1, Vec2::new(570.0, 440.0), Vec2::new(590.0, 560.0), 10, -Vec2::X);
            play(&mut w, 1, 90.0, 10.0).print("super railgunners vs an army");
        }
        if want("north south") {
            // Two big armies placed as boxes of loose troops, one at the
            // top of the map and one at the bottom.
            let mut w = fresh();
            for (team, y, f) in [(0u8, 180.0, Vec2::Y), (1u8, 840.0, -Vec2::Y)] {
                for (i, kind) in [Kind::Infantry, Kind::Infantry, Kind::Heavy, Kind::Swordsman, Kind::Rocket, Kind::Sniper, Kind::Medic, Kind::Railgunner].into_iter().enumerate() {
                    let x = 200.0 + i as f32 * 80.0;
                    let dy = if kind == Kind::Sniper || kind == Kind::Medic { -30.0 * f.y } else { 0.0 };
                    crowd(&mut w, kind, team, Vec2::new(x, y + dy - 15.0), Vec2::new(x + 60.0, y + dy + 15.0), f);
                }
                for k in 0..6 {
                    w.spawn(Kind::Tank, team, Vec2::new(260.0 + k as f32 * 100.0, y - 40.0 * f.y), f);
                }
            }
            play(&mut w, 1, 150.0, 10.0).print("north vs south, loose boxes");
        }
        if want("four way") {
            let mut w = fresh();
            crate::scenarios::stress(&mut w, 4000);
            w.place_intel = true;
            play(&mut w, 1, 120.0, 10.0).print("four-way, 4000 a side");
        }
        if want("sweep") {
            // Each kind on its own, top against a rifle army at the bottom,
            // the way a player drags out two formations: loose, then blocks.
            // LAB_KIND=name: only that kind.
            let only_kind = std::env::var("LAB_KIND").unwrap_or_default();
            for &kind in Kind::ALL.iter().filter(|k| (k.is_fighter() || matches!(k, Kind::Medic)) && k.name().contains(only_kind.as_str())) {
                for block in [0, 10] {
                    let mut w = fresh();
                    let n = if kind.is_vehicle() || kind.is_special() { 6 } else { 0 };
                    if n > 0 {
                        for k in 0..n {
                            w.spawn(kind, 0, Vec2::new(420.0 + k as f32 * 30.0, 300.0), Vec2::Y);
                        }
                    } else {
                        let pv = crate::scenarios::FormationPreview { kind, team: 0, a: Vec2::new(400.0, 290.0), b: Vec2::new(600.0, 320.0), spacing: 2.0, block, facing: Vec2::Y };
                        crate::scenarios::place_formation(&mut w, &pv);
                    }
                    blocks(&mut w, Kind::Infantry, 1, Vec2::new(400.0, 640.0), Vec2::new(600.0, 670.0), block, -Vec2::Y);
                    let r = play(&mut w, 0, 90.0, 10.0);
                    let per_min = if r.watched > 0.0 { r.turns as f32 * 60.0 / r.watched } else { 0.0 };
                    println!(
                        "sweep {:>16} {}: turns/min {per_min:.2} buzz {:.1}% ditherers {} | {}",
                        kind.name(),
                        if block > 0 { "blocks" } else { "loose " },
                        if r.watched > 0.0 { 100.0 * r.buzz / r.watched } else { 0.0 },
                        r.ditherers,
                        r.trace.iter().map(|(t, a, b, g)| format!("{t:.0}s {a}/{b} {g:.0}m")).collect::<Vec<_>>().join(" ")
                    );
                }
            }
        }
        if want("three") {
            // Three armies stacked top to bottom, the middle one between two.
            // LAB_CASE=n: only the n-th of them.
            let case: Option<usize> = std::env::var("LAB_CASE").ok().and_then(|v| v.parse().ok());
            for (i, (block, side)) in [(0, 1u8), (0, 0), (10, 1), (10, 0)].into_iter().enumerate() {
                if case.is_some_and(|c| c != i) {
                    continue;
                }
                let mut w = fresh();
                for (team, y) in [(0u8, 200.0), (1u8, 500.0), (2u8, 800.0)] {
                    for (i, kind) in [Kind::Infantry, Kind::Heavy, Kind::Railgunner, Kind::Sniper].into_iter().enumerate() {
                        let x = 300.0 + i as f32 * 70.0;
                        let pv = crate::scenarios::FormationPreview { kind, team, a: Vec2::new(x, y - 15.0), b: Vec2::new(x + 60.0, y + 15.0), spacing: 2.0, block, facing: Vec2::Y };
                        crate::scenarios::place_formation(&mut w, &pv);
                    }
                }
                play(&mut w, side, 120.0, 10.0).print(&format!("three armies top to bottom, blocks {block}, watching {side}"));
            }
        }
        if want("open field") {
            let mut w = fresh();
            for (i, kind) in [Kind::Infantry, Kind::Heavy, Kind::Swordsman, Kind::Sniper, Kind::Rocket, Kind::Medic].into_iter().enumerate() {
                let y = 380.0 + i as f32 * 45.0;
                blocks(&mut w, kind, 0, Vec2::new(260.0, y), Vec2::new(290.0, y + 35.0), 8, Vec2::X);
                crowd(&mut w, kind, 1, Vec2::new(520.0, y), Vec2::new(540.0, y + 35.0), -Vec2::X);
            }
            play(&mut w, 1, 90.0, 10.0).print("open field, blue loose");
        }
    }
}
