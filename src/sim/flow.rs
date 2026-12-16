//! Per-team flow fields: "distance to the nearest enemy" over the nav grid,
//! computed with Dial's algorithm (bucketed Dijkstra). Units walk downhill.

use super::walls::{blocks_move, is_defense, Walls};
use super::{CELL, MAX_TEAMS, NAV_W};

/// Nav cells along a side of a coarse cell (see `Goals::cost`).
pub const COARSE: usize = 8;
use glam::Vec2;
use rayon::prelude::*;
use std::sync::{mpsc, Mutex};

pub const UNREACHABLE: u16 = u16::MAX;

/// Extra fields, after the one per team: the way to one particular team, to a
/// team's own troops still waiting for news, to ground it hasn't scouted, and
/// to its own flags.
pub const TO_TEAM: usize = MAX_TEAMS;
pub const TO_REPORT: usize = MAX_TEAMS * 2;
pub const TO_EXPLORE: usize = MAX_TEAMS * 3;
pub const TO_FLAG: usize = MAX_TEAMS * 4;
/// To where a team's scouts last saw the enemy.
pub const TO_SIGHT: usize = MAX_TEAMS * 5;
/// To where a team's commander sends its flanking group.
pub const TO_FLANK: usize = MAX_TEAMS * 6;
/// To ground out of the enemy's reach, for a team's troops who have had
/// enough: a long walk from the enemy, and nowhere near them as the crow
/// flies (see `Goals::near`).
pub const TO_SAFE: usize = MAX_TEAMS * 7;
const FIELDS: usize = MAX_TEAMS * 8;
/// Fields only ever worked out in the background: troops make do without
/// them until they're there.
pub const LAZY: u64 = 0xFF << TO_SAFE;
/// Ground this long a walk from the nearest enemy is out of its reach.
pub const SAFE: u16 = 110;

pub struct FlowFields {
    /// Nav cells along a side of the map.
    w: usize,
    /// Each field, empty until it's first computed.
    pub dist: Vec<Vec<u16>>,
    /// Extra fields that are up to date (bit per field).
    pub ready: u64,
    /// Teams present when the fields were last computed.
    present: u8,
    job: Option<Job>,
    /// Kept for the next background job.
    spare: Option<(Map, Vec<Vec<u16>>)>,
}

/// What the fields are computed from.
pub struct Goals<'a> {
    /// Which extra fields are needed (bit per field).
    pub want: u64,
    pub present: u8,
    pub tiles: &'a [u8],
    /// Per nav cell: teams with troops there.
    pub occ: &'a [u8],
    /// Per nav cell: teams with anyone there, scouts and all: who will
    /// look the way up.
    pub here: &'a [u8],
    /// Per nav cell: teams with troops there who lack news their scouts have.
    pub report: &'a [u8],
    /// Per nav cell: teams for whom this is unscouted ground.
    pub explore: &'a [u8],
    /// Per nav cell: teams with a flag there.
    pub flags: &'a [u8],
    /// Per nav cell: teams whose scouts last saw the enemy there.
    pub sight: &'a [u8],
    /// Per nav cell: teams whose flanking group goes there.
    pub flank: &'a [u8],
    /// Per team and coarse cell (`COARSE` nav cells a side): extra cost of
    /// walking through, for the team's own field; and coarse cells a side.
    pub cost: &'a [u8],
    pub cw: usize,
    /// Per coarse cell: teams with an enemy close by as the crow flies.
    pub near: &'a [u8],
    /// Per nav cell: teams that have seen the walls, sandbags and wire
    /// there. A team's fields go as if what it hasn't seen weren't there.
    pub seen: &'a [u8],
}

/// A background job's own copy of the maps in `Goals`.
#[derive(Default)]
struct Map {
    tiles: Vec<u8>,
    occ: Vec<u8>,
    here: Vec<u8>,
    report: Vec<u8>,
    explore: Vec<u8>,
    flags: Vec<u8>,
    sight: Vec<u8>,
    flank: Vec<u8>,
    cost: Vec<u8>,
    near: Vec<u8>,
    seen: Vec<u8>,
}

/// Fields being computed on other threads while the battle goes on.
struct Job {
    /// In a mutex only so that fields can be shared between threads.
    done: Mutex<mpsc::Receiver<(Map, Vec<Vec<u16>>)>>,
    /// Which fields it computes.
    fields: u64,
    /// Steps until its fields are used. Always the same number, so that a
    /// battle plays out the same however fast the computer is.
    steps: u32,
}

/// How many steps a background job gets, on a map no bigger than the least
/// one. Bigger maps give it longer, in proportion.
const JOB_STEPS: u32 = 12;

/// Background jobs get threads of their own, so the troops' thinking never
/// waits for routes to be worked out.
fn pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| rayon::ThreadPoolBuilder::new().num_threads(2).thread_name(|_| "routes".into()).build().expect("route threads"))
}

/// Between two enemies, something on its way to one keeps on until the
/// other is this much nearer, m; if going at least this fast, m/s.
pub const RIDGE: f32 = 16.0;
const KEEP_PACE: f32 = 0.5;

/// How much further a field goes than the last troop that follows it,
/// about a meter each: room to move before the next one is ready.
const MARGIN: u32 = 80;

const ORTH: u32 = 2;
const DIAG: u32 = 3;
const WIRE_MULT: u32 = 4;
const FORD_MULT: u32 = 2;
const NB: usize = 16;
/// The steps out of a cell: to its sides, then across its corners (with the
/// two sides each passes).
const SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const CORNERS: [(i32, i32, usize, usize); 4] = [(1, 1, 0, 2), (1, -1, 0, 3), (-1, 1, 1, 2), (-1, -1, 1, 3)];

impl FlowFields {
    /// For a map `w` nav cells on a side.
    pub fn new(w: usize) -> Self {
        Self {
            w,
            dist: vec![Vec::new(); FIELDS],
            ready: 0,
            present: 0,
            job: None,
            spare: None,
        }
    }

    /// A new battle: nothing computed so far counts.
    pub fn forget(&mut self) {
        (self.ready, self.present, self.job) = (0, 0, None);
    }

    /// A step went by: use the background job's fields if it's time.
    pub fn tick(&mut self) {
        let Some(job) = &mut self.job else { return };
        job.steps -= 1;
        if job.steps > 0 {
            return;
        }
        let job = self.job.take().unwrap();
        // A lost job (it panicked) just leaves the old fields in use.
        let Ok((map, mut fields)) = job.done.into_inner().unwrap().recv() else { return };
        for (i, f) in fields.iter_mut().enumerate().filter(|(i, _)| job.fields & (1 << i) != 0) {
            std::mem::swap(f, &mut self.dist[i]);
        }
        self.spare = Some((map, fields));
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Extra fields in `want` that can't be followed yet, or teams new to the battle.
    pub fn lacks(&self, want: u64, present: u8) -> bool {
        want & !LAZY & !self.ready != 0 || present & !self.present != 0
    }

    /// Compute the fields these goals call for that aren't there yet, now.
    pub fn fill(&mut self, g: &Goals) {
        // A job under way is about fields that are there already.
        let fields = wanted(g) & !(self.ready | self.present as u64) & !LAZY;
        compute(&mut self.dist, fields, g);
        self.ready |= g.want & !LAZY;
        self.present |= g.present;
    }

    /// Compute every field again in the background; `tick` picks them up.
    pub fn refresh(&mut self, g: &Goals) {
        let fields = wanted(g);
        self.ready = g.want;
        self.present = g.present;
        let (mut map, mut dist) = self.spare.take().unwrap_or_else(|| (Map::default(), vec![Vec::new(); FIELDS]));
        let copies = [
            (&mut map.tiles, g.tiles, true),
            (&mut map.occ, g.occ, true),
            (&mut map.here, g.here, true),
            (&mut map.report, g.report, (g.want >> TO_REPORT) & 0xFF != 0),
            (&mut map.explore, g.explore, (g.want >> TO_EXPLORE) & 0xFF != 0),
            (&mut map.flags, g.flags, (g.want >> TO_FLAG) & 0xFF != 0),
            (&mut map.sight, g.sight, (g.want >> TO_SIGHT) & 0xFF != 0),
            (&mut map.flank, g.flank, (g.want >> TO_FLANK) & 0xFF != 0),
            (&mut map.cost, g.cost, true),
            (&mut map.near, g.near, g.want & LAZY != 0),
            (&mut map.seen, g.seen, true),
        ];
        for (to, from, _) in copies.into_iter().filter(|c| c.2) {
            to.clear();
            to.extend_from_slice(from);
        }
        let (want, present, cw) = (g.want, g.present, g.cw);
        let (send, done) = mpsc::channel();
        pool().spawn(move || {
            let m = &map;
            let g = Goals {
                want,
                present,
                tiles: &m.tiles,
                occ: &m.occ,
                here: &m.here,
                report: &m.report,
                explore: &m.explore,
                flags: &m.flags,
                sight: &m.sight,
                flank: &m.flank,
                cost: &m.cost,
                cw,
                near: &m.near,
                seen: &m.seen,
            };
            compute(&mut dist, fields, &g);
            // Nobody is waiting if the battle was thrown away meanwhile.
            let _ = send.send((map, dist));
        });
        let steps = JOB_STEPS * (self.w * self.w).div_ceil(NAV_W * NAV_W) as u32;
        self.job = Some(Job { done: Mutex::new(done), fields, steps });
    }

    /// The field a troop of `team` follows to the nearest enemy it knows of:
    /// the team's own if it knows of them all. None if it knows of nobody.
    pub fn way(&self, team: usize, known: u8, enemies: u8, p: Vec2) -> Option<usize> {
        if known == 0 {
            None
        } else if known == enemies {
            Some(team)
        } else {
            (0..MAX_TEAMS)
                .filter(|t| known & (1 << t) != 0)
                .map(|t| TO_TEAM + t)
                .filter(|i| self.ready & (1 << i) != 0)
                .min_by_key(|i| self.dist_at(*i, p))
        }
    }

    #[inline]
    fn in_bounds(&self, cx: i32, cy: i32) -> bool {
        cx >= 0 && cy >= 0 && (cx as usize) < self.w && (cy as usize) < self.w
    }

    #[inline]
    pub fn dist_at(&self, team: usize, p: Vec2) -> u16 {
        let (cx, cy) = Walls::cell_of(p);
        if !self.in_bounds(cx, cy) {
            return UNREACHABLE;
        }
        self.dist[team].get(cy as usize * self.w + cx as usize).copied().unwrap_or(UNREACHABLE)
    }

    /// `dir` for something going `heading`. Between two enemies, the
    /// nearest one changes back and forth as they come on, and with it the
    /// way to go: so on that ridge it keeps on the way it is going until
    /// the one behind is `RIDGE` m nearer than the one ahead.
    pub fn dir_on(&self, team: usize, p: Vec2, walls: &Walls, heading: Vec2) -> Option<Vec2> {
        let d = self.dir(team, p, walls)?;
        if heading.length_squared() < KEEP_PACE * KEEP_PACE {
            return Some(d);
        }
        let h = heading.normalize();
        if d.dot(h) >= 0.0 {
            return Some(d);
        }
        // With the ridge x ahead (where the two are 2x apart), the field
        // `look` ahead is 2x - look above here: kept while x < RIDGE/2.
        // On the way, no wall.
        let here = self.dist_at(team, p);
        if here == UNREACHABLE {
            return Some(d);
        }
        let look = RIDGE * 0.75;
        let mut ahead = here;
        for k in 1..=(look / CELL) as i32 {
            ahead = self.dist_at(team, p + h * (k as f32 * CELL));
            if ahead == UNREACHABLE {
                return Some(d);
            }
        }
        if (ahead as f32) < here as f32 + RIDGE - look { Some(h) } else { Some(d) }
    }

    /// Direction to walk to get closer to the nearest enemy, if any route exists.
    pub fn dir(&self, team: usize, p: Vec2, walls: &Walls) -> Option<Vec2> {
        let d = &self.dist[team];
        let (cx, cy) = Walls::cell_of(p);
        if !self.in_bounds(cx, cy) {
            return None;
        }
        let here = *d.get(cy as usize * self.w + cx as usize)?;
        let mut best = here;
        let mut best_cell: Option<(i32, i32)> = None;
        // Smooth gradient over the reachable neighbours (avoids 8-way banding).
        let mut grad = Vec2::ZERO;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if !self.in_bounds(nx, ny) {
                continue;
            }
            if dx != 0 && dy != 0 {
                // No corner cutting.
                if blocks_move(walls.get(cx + dx, cy)) || blocks_move(walls.get(cx, cy + dy)) {
                    continue;
                }
            }
            let v = d[ny as usize * self.w + nx as usize];
            if v < best {
                best = v;
                best_cell = Some((nx, ny));
            }
            if v != UNREACHABLE && here != UNREACHABLE {
                let diff = here as f32 - v as f32;
                let w = if dx != 0 && dy != 0 { 0.5 } else { 1.0 };
                grad += Vec2::new(dx as f32, dy as f32) * diff * w;
            }
        }
        let (nx, ny) = best_cell?;
        if let Some(gd) = grad.try_normalize() {
            // Only trust the gradient if it still heads roughly toward the best cell.
            let to_best = Vec2::new(nx as f32 - cx as f32, ny as f32 - cy as f32).normalize();
            if gd.dot(to_best) > 0.3 {
                return Some(gd);
            }
        }
        let target = Vec2::new((nx as f32 + 0.5) * CELL, (ny as f32 + 0.5) * CELL);
        let v = target - p;
        let l = v.length();
        if l < 1e-4 {
            None
        } else {
            Some(v / l)
        }
    }
}

/// Every field the goals call for: one per team present, and the extra ones.
fn wanted(g: &Goals) -> u64 {
    g.want | g.present as u64
}

/// Compute `fields` (bit each) into `dist`. The ways to safety last: they go
/// by the teams' own fields.
fn compute(dist: &mut [Vec<u16>], fields: u64, g: &Goals) {
    let (head, safe) = dist.split_at_mut(TO_SAFE);
    head.par_iter_mut().enumerate().filter(|(i, _)| fields & (1 << i) != 0).for_each(|(i, d)| field(i, d, g, &[], &[]));
    if fields & LAZY != 0 {
        let head = &*head;
        let close = close_by(g.here, g.w(), CLOSE);
        safe.par_iter_mut()
            .enumerate()
            .filter(|(k, _)| fields & (1 << (TO_SAFE + k)) != 0)
            .for_each(|(k, d)| field(TO_SAFE + k, d, g, &head[k], &close));
    }
}

/// Nobody runs for safety past an enemy closer than this, in nav cells.
const CLOSE: usize = 2;

/// Per nav cell: teams with anyone within `r` cells, either way.
fn close_by(here: &[u8], w: usize, r: usize) -> Vec<u8> {
    if here.len() != w * w || w == 0 {
        return Vec::new();
    }
    let mut across = vec![0u8; w * w];
    across.par_chunks_mut(w).zip(here.par_chunks(w)).for_each(|(o, h)| {
        for x in 0..w {
            o[x] = h[x.saturating_sub(r)..(x + r + 1).min(w)].iter().fold(0, |a, b| a | b);
        }
    });
    let mut out = vec![0u8; w * w];
    out.par_chunks_mut(w).enumerate().for_each(|(y, o)| {
        for yy in y.saturating_sub(r)..(y + r + 1).min(w) {
            for (o, a) in o.iter_mut().zip(&across[yy * w..(yy + 1) * w]) {
                *o |= a;
            }
        }
    });
    out
}

/// Compute field `i`. For a way to safety: `own`, the team's own field, and
/// `close`, see `close_by`.
fn field(i: usize, d: &mut Vec<u16>, g: &Goals, own: &[u16], close: &[u8]) {
    d.resize(g.tiles.len(), UNREACHABLE);
    let t = i % MAX_TEAMS;
    let bit = 1u8 << t;
    let kind = i - t;
    // Who follows it: everyone else, for the way to one team; otherwise
    // the one team.
    let users = if kind == TO_TEAM { g.present & !bit } else { bit };
    // A team's own ways go around crowds and killing grounds.
    let cells = g.cw * g.cw;
    let extra = ((kind == 0 || kind == TO_SAFE) && g.cost.len() >= cells * MAX_TEAMS && cells > 0).then(|| (&g.cost[t * cells..(t + 1) * cells], g.cw));
    // As the team (or, for the way to one team, those after it, between
    // them) believes the ground to be.
    let ground = Ground { tiles: g.tiles, seen: g.seen, know: users };
    if kind == TO_SAFE {
        if own.len() != d.len() {
            d.fill(UNREACHABLE);
            return;
        }
        let (cw, near) = (g.cw, g.near);
        let w = g.w();
        let far = |i: usize| near.get((i / w / COARSE) * cw + (i % w) / COARSE).is_none_or(|n| n & bit == 0);
        // Not past the enemy, either.
        let past = |i: usize| close.get(i).is_some_and(|c| c & !bit != 0);
        dial(d, &ground, |i| own[i] >= SAFE && !blocks_move(ground.at(i)) && far(i), past, extra, (g.here, users));
        return;
    }
    let (to, teams) = match kind {
        0 => (g.occ, g.present & !bit),
        TO_TEAM => (g.occ, bit),
        TO_REPORT => (g.report, bit),
        TO_EXPLORE => (g.explore, bit),
        TO_FLAG => (g.flags, bit),
        TO_SIGHT => (g.sight, bit),
        _ => (g.flank, bit),
    };
    dial(d, &ground, |i| to.get(i).is_some_and(|m| m & teams != 0), |_| false, extra, (g.here, users));
}

/// The ground as some teams believe it to be.
struct Ground<'a> {
    tiles: &'a [u8],
    seen: &'a [u8],
    know: u8,
}

impl Ground<'_> {
    #[inline]
    fn at(&self, i: usize) -> u8 {
        let t = self.tiles[i];
        if is_defense(t) && self.seen.get(i).is_some_and(|s| s & self.know == 0) { 0 } else { t }
    }
}

impl Goals<'_> {
    /// Nav cells along a side of the map.
    fn w(&self) -> usize {
        (self.tiles.len() as f64).sqrt() as usize
    }
}

/// Distances out from every cell `from` picks, never into one `shut` picks, as
/// far as `MARGIN` past the last cell with any of `users` in `here` (or the
/// whole map, if some of them can't get there).
fn dial(
    d: &mut [u16],
    ground: &Ground,
    from: impl Fn(usize) -> bool,
    shut: impl Fn(usize) -> bool,
    extra: Option<(&[u8], usize)>,
    (here, users): (&[u8], u8),
) {
    d.fill(UNREACHABLE);
    let mut left = if here.len() == d.len() { here.iter().filter(|&&h| h & users != 0).count() } else { usize::MAX };
    let mut stop = u32::MAX;
    let mut buckets: [Vec<u32>; NB] = Default::default();
    let mut pending = 0usize;
    for i in 0..d.len() {
        if from(i) {
            d[i] = 0;
            buckets[0].push(i as u32);
            pending += 1;
        }
    }
    let w = (ground.tiles.len() as f64).sqrt() as i32;
    let mut cur: u32 = 0;
    while pending > 0 && cur <= stop {
        let b = cur as usize % NB;
        while let Some(c) = buckets[b].pop() {
            pending -= 1;
            if d[c as usize] as u32 != cur {
                continue;
            }
            if here.get(c as usize).is_some_and(|&h| h & users != 0) {
                left -= 1;
                if left == 0 {
                    stop = cur + MARGIN;
                }
            }
            let cx = c as i32 % w;
            let cy = c as i32 / w;
            let mut step = |nx: i32, ny: i32, t: u8, diag: bool| {
                let ni = (ny * w + nx) as usize;
                if shut(ni) {
                    return;
                }
                let mut cost = if diag { DIAG } else { ORTH };
                if t == 3 {
                    cost *= WIRE_MULT;
                } else if t == 9 {
                    cost *= FORD_MULT;
                }
                if let Some((more, cw)) = extra {
                    // (At most 3 more, so edges stay shorter than NB.)
                    cost += more[(ny as usize / COARSE) * cw + nx as usize / COARSE].min(3) as u32;
                }
                let nd = cur + cost;
                if nd < d[ni] as u32 && nd < UNREACHABLE as u32 {
                    d[ni] = nd as u16;
                    buckets[nd as usize % NB].push(ni as u32);
                    pending += 1;
                }
            };
            // The four sides first; a step across a corner takes both sides
            // it passes open (so each cell is looked at once).
            let mut open = [false; 4];
            for (k, (dx, dy)) in SIDES.into_iter().enumerate() {
                let (nx, ny) = (cx + dx, cy + dy);
                if nx < 0 || ny < 0 || nx >= w || ny >= w {
                    continue;
                }
                let t = ground.at((ny * w + nx) as usize);
                if !blocks_move(t) {
                    open[k] = true;
                    step(nx, ny, t, false);
                }
            }
            for (dx, dy, a, b) in CORNERS {
                if open[a] && open[b] {
                    let (nx, ny) = (cx + dx, cy + dy);
                    let t = ground.at((ny * w + nx) as usize);
                    if !blocks_move(t) {
                        step(nx, ny, t, true);
                    }
                }
            }
        }
        cur += 1;
    }
}
