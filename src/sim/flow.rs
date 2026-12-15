//! Per-team flow fields: "distance to the nearest enemy" over the nav grid,
//! computed with Dial's algorithm (bucketed Dijkstra). Units walk downhill.

use super::walls::{blocks_move, Walls};
use super::{CELL, MAX_TEAMS, NAV_W};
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
/// Out of the battlefield, for everyone (one field, not one per team).
pub const TO_EDGE: usize = MAX_TEAMS * 6;
const FIELDS: usize = MAX_TEAMS * 6 + 1;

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
    /// Per nav cell: teams with troops there who lack news their scouts have.
    pub report: &'a [u8],
    /// Per nav cell: teams for whom this is unscouted ground.
    pub explore: &'a [u8],
    /// Per nav cell: teams with a flag there.
    pub flags: &'a [u8],
    /// Per nav cell: teams whose scouts last saw the enemy there.
    pub sight: &'a [u8],
    /// Per nav cell: 1 along the edge of the battlefield.
    pub edge: &'a [u8],
}

/// A background job's own copy of the maps in `Goals`.
#[derive(Default)]
struct Map {
    tiles: Vec<u8>,
    occ: Vec<u8>,
    report: Vec<u8>,
    explore: Vec<u8>,
    flags: Vec<u8>,
    sight: Vec<u8>,
    edge: Vec<u8>,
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
const JOB_STEPS: u32 = 4;

const ORTH: u32 = 2;
const DIAG: u32 = 3;
const WIRE_MULT: u32 = 4;
const FORD_MULT: u32 = 2;
const NB: usize = 16;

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
        want & !self.ready != 0 || present & !self.present != 0
    }

    /// Compute the fields these goals call for that aren't there yet, now.
    pub fn fill(&mut self, g: &Goals) {
        // A job under way is about fields that are there already.
        let fields = wanted(g) & !(self.ready | self.present as u64);
        self.dist.par_iter_mut().enumerate().filter(|(i, _)| fields & (1 << i) != 0).for_each(|(i, d)| field(i, d, g));
        self.ready |= g.want;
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
            (&mut map.report, g.report, (g.want >> TO_REPORT) & 0xFF != 0),
            (&mut map.explore, g.explore, (g.want >> TO_EXPLORE) & 0xFF != 0),
            (&mut map.flags, g.flags, (g.want >> TO_FLAG) & 0xFF != 0),
            (&mut map.sight, g.sight, (g.want >> TO_SIGHT) & 0xFF != 0),
            (&mut map.edge, g.edge, (g.want >> TO_EDGE) & 1 != 0),
        ];
        for (to, from, _) in copies.into_iter().filter(|c| c.2) {
            to.clear();
            to.extend_from_slice(from);
        }
        let (want, present) = (g.want, g.present);
        let (send, done) = mpsc::channel();
        rayon::spawn(move || {
            let m = &map;
            let g = Goals {
                want,
                present,
                tiles: &m.tiles,
                occ: &m.occ,
                report: &m.report,
                explore: &m.explore,
                flags: &m.flags,
                sight: &m.sight,
                edge: &m.edge,
            };
            dist.par_iter_mut().enumerate().filter(|(i, _)| fields & (1 << i) != 0).for_each(|(i, d)| field(i, d, &g));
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

/// Compute field `i`.
fn field(i: usize, d: &mut Vec<u16>, g: &Goals) {
    d.resize(g.tiles.len(), UNREACHABLE);
    let bit = 1u8 << (i % MAX_TEAMS);
    let (to, teams) = match i - i % MAX_TEAMS {
        0 => (g.occ, g.present & !bit),
        TO_TEAM => (g.occ, bit),
        TO_REPORT => (g.report, bit),
        TO_EXPLORE => (g.explore, bit),
        TO_FLAG => (g.flags, bit),
        TO_SIGHT => (g.sight, bit),
        _ => (g.edge, 1),
    };
    dial(d, g.tiles, to, teams);
}

fn dial(d: &mut [u16], tiles: &[u8], occ: &[u8], enemies: u8) {
    d.fill(UNREACHABLE);
    let mut buckets: [Vec<u32>; NB] = Default::default();
    let mut pending = 0usize;
    for (i, &m) in occ.iter().enumerate() {
        if m & enemies != 0 {
            d[i] = 0;
            buckets[0].push(i as u32);
            pending += 1;
        }
    }
    let w = (tiles.len() as f64).sqrt() as i32;
    let mut cur: u32 = 0;
    while pending > 0 {
        let b = cur as usize % NB;
        while let Some(c) = buckets[b].pop() {
            pending -= 1;
            if d[c as usize] as u32 != cur {
                continue;
            }
            let cx = c as i32 % w;
            let cy = c as i32 / w;
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let nx = cx + dx;
                let ny = cy + dy;
                if nx < 0 || ny < 0 || nx >= w || ny >= w {
                    continue;
                }
                let ni = (ny * w + nx) as usize;
                let t = tiles[ni];
                if blocks_move(t) {
                    continue;
                }
                let diag = dx != 0 && dy != 0;
                if diag
                    && (blocks_move(tiles[(cy * w + nx) as usize])
                        || blocks_move(tiles[(ny * w + cx) as usize]))
                {
                    continue;
                }
                let mut cost = if diag { DIAG } else { ORTH };
                if t == 3 {
                    cost *= WIRE_MULT;
                } else if t == 9 {
                    cost *= FORD_MULT;
                }
                let nd = cur + cost;
                if nd < d[ni] as u32 && nd < UNREACHABLE as u32 {
                    d[ni] = nd as u16;
                    buckets[nd as usize % NB].push(ni as u32);
                    pending += 1;
                }
            }
        }
        cur += 1;
    }
}
