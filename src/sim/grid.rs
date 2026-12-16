//! Spatial acceleration structures rebuilt every tick with counting sorts.
//! A rebuild only visits cells someone is in, however big the map.

use super::kinds::Kind;
use super::world::Unit;
use super::{CELL, MAX_TEAMS, NONE};
use glam::Vec2;
use rayon::prelude::*;

/// Buckets of unit indices by key, filled by a counting sort that only ever
/// touches the keys in use.
struct Buckets {
    /// Per key: its place in `spans`, 0 (always empty) if nobody has it.
    slot: Vec<u32>,
    /// Where each key's units start in `items`, and how many there are.
    spans: Vec<[u32; 2]>,
    items: Vec<u32>,
    /// Keys with anyone in them.
    used: Vec<u32>,
}

/// The key of a unit in no bucket.
const LEFT_OUT: u32 = u32::MAX;

impl Buckets {
    fn new(keys: usize) -> Self {
        Self { slot: vec![0; keys], spans: vec![[0; 2]], items: Vec::new(), used: Vec::new() }
    }

    /// Empty the keys in use, calling `gone` with each.
    fn clear(&mut self, mut gone: impl FnMut(usize)) {
        for &k in &self.used {
            self.slot[k as usize] = 0;
            gone(k as usize);
        }
        self.used.clear();
        self.spans.truncate(1);
    }

    /// Counts a unit with `key`.
    #[inline]
    fn count(&mut self, key: u32) {
        let slot = &mut self.slot[key as usize];
        if *slot == 0 {
            *slot = self.spans.len() as u32;
            self.spans.push([0; 2]);
            self.used.push(key);
        }
        self.spans[*slot as usize][1] += 1;
    }

    /// Puts unit `i` in the bucket for `keys[i]`, in order, once all are
    /// counted. Leaves out the ones with key `LEFT_OUT`.
    fn fill(&mut self, keys: &[u32]) {
        let mut end = 0;
        for s in &mut self.spans[1..] {
            end += s[1];
            s[0] = end;
        }
        self.items.resize(end as usize, 0);
        for (i, &k) in keys.iter().enumerate().rev() {
            if k == LEFT_OUT {
                continue;
            }
            let s = &mut self.spans[self.slot[k as usize] as usize][0];
            *s -= 1;
            self.items[*s as usize] = i as u32;
        }
    }

    /// Where `key`'s units are in `items`.
    #[inline]
    fn span(&self, key: usize) -> std::ops::Range<usize> {
        let [s, n] = self.spans[self.slot[key] as usize];
        s as usize..(s + n) as usize
    }

    #[inline]
    fn get(&self, key: usize) -> &[u32] {
        let [s, n] = self.spans[self.slot[key] as usize];
        &self.items[s as usize..(s + n) as usize]
    }
}

/// Fine grid (same resolution as the nav grid) used for collision /
/// separation. Also records which teams occupy each nav cell.
pub struct CollisionGrid {
    w: usize,
    buckets: Buckets,
    keys: Vec<u32>,
    /// What crowding needs of each unit, packed in the same order as the
    /// buckets: pushing through a crowd reads these one after another
    /// instead of hopping all over the unit list.
    bodies: Vec<Body>,
    /// Team bitmask per nav cell: where armies march to.
    pub occ: Vec<u8>,
    /// Team bitmask per nav cell: anyone at all, scouts and empty carriers
    /// too.
    pub here: Vec<u8>,
    /// Per nav cell: the widest body in it, in tenths of a meter (rounded up).
    pub widest: Vec<u8>,
}

impl CollisionGrid {
    /// For a map `w` nav cells on a side.
    pub fn new(w: usize) -> Self {
        Self { w, buckets: Buckets::new(w * w), keys: Vec::new(), bodies: Vec::new(), occ: vec![0; w * w], here: vec![0; w * w], widest: vec![0; w * w] }
    }

    #[inline]
    pub fn cell_index(&self, p: Vec2) -> usize {
        let last = self.w as i32 - 1;
        let cx = ((p.x / CELL) as i32).clamp(0, last) as usize;
        let cy = ((p.y / CELL) as i32).clamp(0, last) as usize;
        cy * self.w + cx
    }

    /// `scouts`: whether they count as occupying their cell.
    pub fn build(&mut self, units: &[Unit], scouts: bool) {
        let (occ, here, widest) = (&mut self.occ, &mut self.here, &mut self.widest);
        self.buckets.clear(|k| (occ[k], here[k], widest[k]) = (0, 0, 0));
        self.keys.clear();
        for u in units {
            let k = self.cell_index(u.pos) as u32;
            self.keys.push(k);
            self.buckets.count(k);
            self.here[k as usize] |= 1 << u.team;
            let r = &mut self.widest[k as usize];
            *r = (*r).max((u.kind.stats().radius * 10.0).ceil() as u8);
            // Nor is an empty carrier anywhere to march on.
            if (scouts || u.kind != Kind::Scout) && !u.empty_carrier() {
                self.occ[k as usize] |= 1 << u.team;
            }
        }
        self.buckets.fill(&self.keys);
        let items = &self.buckets.items;
        self.bodies.resize(items.len(), Body::default());
        self.bodies.par_chunks_mut(4096).zip(items.par_chunks(4096)).for_each(|(b, is)| {
            for (b, &i) in b.iter_mut().zip(is) {
                *b = Body::of(i as usize, &units[i as usize]);
            }
        });
    }

    #[inline]
    pub fn cell(&self, idx: usize) -> &[u32] {
        self.buckets.get(idx)
    }

    /// The bodies in nav cell `idx`.
    #[inline]
    pub fn bodies(&self, idx: usize) -> &[Body] {
        &self.bodies[self.buckets.span(idx)]
    }

    /// The units in nav cell (`x`, `y`), which must be on the map.
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> &[u32] {
        self.buckets.get(y as usize * self.w + x as usize)
    }
}

/// One unit, as far as bumping into it goes.
#[derive(Clone, Copy, Default)]
pub struct Body {
    pub pos: Vec2,
    pub vel: Vec2,
    pub radius: f32,
    /// How hard it is to push aside (see `firmness`).
    pub firm: f32,
    pub index: u32,
    pub team: u8,
    /// `VEHICLE` | `FIXED`.
    pub bits: u8,
}

impl Body {
    pub const VEHICLE: u8 = 1;
    /// A nest, a flag, barracks: never moves.
    pub const FIXED: u8 = 2;

    fn of(i: usize, u: &Unit) -> Self {
        let k = u.kind;
        Self {
            pos: u.pos,
            vel: u.vel,
            radius: k.stats().radius,
            firm: super::world::firmness(u),
            index: i as u32,
            team: u.team,
            bits: if k.is_vehicle() { Self::VEHICLE } else { 0 } | if k.is_static() { Self::FIXED } else { 0 },
        }
    }

    /// Standing still (see `stands`).
    #[inline]
    pub fn stands(&self) -> bool {
        self.vel.length_squared() < 0.2
    }
}

/// Coarse grid bucketed by (cell, team) for fast enemy / ally lookups.
pub struct TargetGrid {
    tw: usize,
    buckets: Buckets,
    keys: Vec<u32>,
    /// Team bitmask per coarse cell.
    pub mask: Vec<u8>,
    /// Bitmask of teams that have a wounded unit in the cell.
    pub injured: Vec<u8>,
    /// Per cell and team: enemy teams anyone there could tell others about.
    news: Vec<u8>,
}

/// What `TargetGrid::best_by` makes of a candidate.
#[derive(Clone, Copy, PartialEq)]
pub enum Verdict {
    Yes,
    No,
    /// No, and neither will anyone further out than the cells next door.
    GiveUp,
}

impl From<bool> for Verdict {
    fn from(yes: bool) -> Self {
        if yes { Self::Yes } else { Self::No }
    }
}

pub const TCELL: f32 = 8.0;

impl TargetGrid {
    /// For a map `w` nav cells on a side.
    pub fn new(w: usize) -> Self {
        let tw = (w as f32 * CELL / TCELL).ceil() as usize;
        Self {
            tw,
            buckets: Buckets::new(tw * tw * MAX_TEAMS),
            keys: Vec::new(),
            mask: vec![0; tw * tw],
            injured: vec![0; tw * tw],
            news: vec![0; tw * tw * MAX_TEAMS],
        }
    }

    #[inline]
    fn cell_xy(&self, p: Vec2) -> (i32, i32) {
        let last = self.tw as i32 - 1;
        (((p.x / TCELL) as i32).clamp(0, last), ((p.y / TCELL) as i32).clamp(0, last))
    }

    pub fn build(&mut self, units: &[Unit]) {
        let (mask, injured, news) = (&mut self.mask, &mut self.injured, &mut self.news);
        self.buckets.clear(|k| {
            news[k] = 0;
            mask[k / MAX_TEAMS] = 0;
            injured[k / MAX_TEAMS] = 0;
        });
        self.keys.clear();
        for u in units {
            // Nobody's after an empty carrier, nor hears anything from it.
            if u.empty_carrier() {
                self.keys.push(LEFT_OUT);
                continue;
            }
            let (cx, cy) = self.cell_xy(u.pos);
            let k = ((cy as usize * self.tw + cx as usize) * MAX_TEAMS + u.team as usize) as u32;
            self.keys.push(k);
            self.buckets.count(k);
            let cell = k as usize / MAX_TEAMS;
            self.mask[cell] |= 1 << u.team;
            if u.speaks() {
                self.news[k as usize] |= u.intel;
            }
            if u.hp < u.kind.stats().hp * 0.97 {
                self.injured[cell] |= 1 << u.team;
            }
        }
        self.buckets.fill(&self.keys);
    }

    /// The teams with anyone in the cell at `p`.
    #[inline]
    pub fn teams_at(&self, p: Vec2) -> u8 {
        let (x, y) = self.cell_xy(p);
        self.mask[y as usize * self.tw + x as usize]
    }

    #[inline]
    pub fn slice(&self, cell: usize, team: usize) -> &[u32] {
        self.buckets.get(cell * MAX_TEAMS + team)
    }

    /// Like `nearest`, but ranks candidates by `cost(j, d2)` (which must be
    /// at least `d2`, so the ring search can still stop early) and only runs
    /// the (expensive) `accept` check on a candidate that would win.
    /// Returns (index, cost).
    pub fn best_by<C: FnMut(u32, f32) -> f32, V: Into<Verdict>, F: FnMut(u32, f32) -> V>(
        &self,
        units: &[Unit],
        pos: Vec2,
        radius: f32,
        want: u8,
        use_injured: bool,
        mut cost: C,
        mut accept: F,
    ) -> (u32, f32) {
        let (cx, cy) = self.cell_xy(pos);
        let bits = if use_injured { &self.injured } else { &self.mask };
        let rings = (radius / TCELL).ceil() as i32 + 1;
        let r2 = radius * radius;
        let mut best = NONE;
        let mut best_c = f32::INFINITY;
        let mut gave_up = false;
        for ring in 0..=rings {
            let min_d = (ring as f32 - 1.0) * TCELL;
            if min_d > radius || gave_up && ring > 1 || (best != NONE && min_d > 0.0 && min_d * min_d > best_c) {
                break;
            }
            let mut visit = |x: i32, y: i32, best: &mut u32, best_c: &mut f32| {
                if x < 0 || y < 0 || x >= self.tw as i32 || y >= self.tw as i32 || gave_up && ring > 1 {
                    return;
                }
                let cell = y as usize * self.tw + x as usize;
                let m = bits[cell] & want;
                if m == 0 {
                    return;
                }
                let mut mm = m;
                while mm != 0 {
                    let t = mm.trailing_zeros() as usize;
                    mm &= mm - 1;
                    for &j in self.slice(cell, t) {
                        let d2 = units[j as usize].pos.distance_squared(pos);
                        if d2 >= r2 || d2 >= *best_c {
                            continue;
                        }
                        let k = cost(j, d2);
                        if k >= *best_c {
                            continue;
                        }
                        match accept(j, d2).into() {
                            Verdict::Yes => {
                                *best = j;
                                *best_c = k;
                            }
                            Verdict::No => {}
                            Verdict::GiveUp => {
                                gave_up = true;
                                if ring > 1 {
                                    return;
                                }
                            }
                        }
                    }
                }
            };
            if ring == 0 {
                visit(cx, cy, &mut best, &mut best_c);
                continue;
            }
            let (x0, x1, y0, y1) = (cx - ring, cx + ring, cy - ring, cy + ring);
            for x in x0..=x1 {
                visit(x, y0, &mut best, &mut best_c);
                visit(x, y1, &mut best, &mut best_c);
            }
            for y in (y0 + 1)..y1 {
                visit(x0, y, &mut best, &mut best_c);
                visit(x1, y, &mut best, &mut best_c);
            }
        }
        (best, best_c)
    }

    /// Everything anyone of `team` in the cells around `p` could tell.
    pub fn news_near(&self, p: Vec2, radius: f32, team: usize) -> u8 {
        let ((x0, y0), (x1, y1)) = (self.cell_xy(p - radius), self.cell_xy(p + radius));
        let tw = self.tw;
        (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| y as usize * tw + x as usize)).fold(0, |news, c| news | self.news[c * MAX_TEAMS + team])
    }

    /// How many of `team`'s units share the coarse cell around `p`.
    #[inline]
    pub fn crowd(&self, p: Vec2, team: usize) -> usize {
        let (cx, cy) = self.cell_xy(p);
        self.slice(cy as usize * self.tw + cx as usize, team).len()
    }

    /// Ring search outward for the nearest unit matching `want` (a team mask
    /// tested against `bits`, which is either the occupancy or injured mask).
    /// `accept` filters candidates (e.g. line of sight, wounded check).
    /// Returns (index, distance²).
    pub fn nearest<F: FnMut(u32, f32) -> bool>(
        &self,
        units: &[Unit],
        pos: Vec2,
        radius: f32,
        want: u8,
        use_injured: bool,
        mut accept: F,
    ) -> (u32, f32) {
        let (cx, cy) = self.cell_xy(pos);
        let rings = (radius / TCELL).ceil() as i32 + 1;
        let mut best = NONE;
        let mut best_d2 = radius * radius;
        let bits = if use_injured { &self.injured } else { &self.mask };
        for ring in 0..=rings {
            if best != NONE {
                let min_d = (ring as f32 - 1.0) * TCELL;
                if min_d > 0.0 && min_d * min_d > best_d2 {
                    break;
                }
            } else if (ring as f32 - 1.0) * TCELL > radius {
                break;
            }
            let x0 = cx - ring;
            let x1 = cx + ring;
            let y0 = cy - ring;
            let y1 = cy + ring;
            let mut visit = |x: i32, y: i32, best: &mut u32, best_d2: &mut f32| {
                if x < 0 || y < 0 || x >= self.tw as i32 || y >= self.tw as i32 {
                    return;
                }
                let cell = y as usize * self.tw + x as usize;
                let m = bits[cell] & want;
                if m == 0 {
                    return;
                }
                let mut mm = m;
                while mm != 0 {
                    let t = mm.trailing_zeros() as usize;
                    mm &= mm - 1;
                    for &j in self.slice(cell, t) {
                        let d2 = units[j as usize].pos.distance_squared(pos);
                        if d2 < *best_d2 && accept(j, d2) {
                            *best = j;
                            *best_d2 = d2;
                        }
                    }
                }
            };
            if ring == 0 {
                visit(cx, cy, &mut best, &mut best_d2);
                continue;
            }
            for x in x0..=x1 {
                visit(x, y0, &mut best, &mut best_d2);
                visit(x, y1, &mut best, &mut best_d2);
            }
            for y in (y0 + 1)..y1 {
                visit(x0, y, &mut best, &mut best_d2);
                visit(x1, y, &mut best, &mut best_d2);
            }
        }
        (best, best_d2)
    }
}
