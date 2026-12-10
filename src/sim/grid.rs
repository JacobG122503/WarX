//! Spatial acceleration structures rebuilt every tick with counting sorts.

use super::kinds::Kind;
use super::world::Unit;
use super::{CELL, MAP_SIZE, MAX_TEAMS, NAV_W, NONE};
use glam::Vec2;

/// Fine grid (same resolution as the nav grid) used for collision /
/// separation. Also records which teams occupy each nav cell.
pub struct CollisionGrid {
    pub starts: Vec<u32>,
    pub items: Vec<u32>,
    keys: Vec<u32>,
    /// Team bitmask per nav cell: where armies march to.
    pub occ: Vec<u8>,
}

impl CollisionGrid {
    pub fn new() -> Self {
        Self {
            starts: vec![0; NAV_W * NAV_W + 1],
            items: Vec::new(),
            keys: Vec::new(),
            occ: vec![0; NAV_W * NAV_W],
        }
    }

    #[inline]
    pub fn cell_index(p: Vec2) -> usize {
        let cx = ((p.x / CELL) as i32).clamp(0, NAV_W as i32 - 1) as usize;
        let cy = ((p.y / CELL) as i32).clamp(0, NAV_W as i32 - 1) as usize;
        cy * NAV_W + cx
    }

    /// `scouts`: whether they count as occupying their cell.
    pub fn build(&mut self, units: &[Unit], scouts: bool) {
        let n = units.len();
        self.keys.clear();
        self.keys.extend(units.iter().map(|u| Self::cell_index(u.pos) as u32));
        self.starts.fill(0);
        self.occ.fill(0);
        for (k, u) in self.keys.iter().zip(units) {
            self.starts[*k as usize + 1] += 1;
            if scouts || u.kind != Kind::Scout {
                self.occ[*k as usize] |= 1 << u.team;
            }
        }
        running_total(&mut self.starts);
        self.items.resize(n, 0);
        // Use a scratch cursor copy so `starts` keeps the bucket offsets.
        let mut cursor: Vec<u32> = self.starts[..NAV_W * NAV_W].to_vec();
        for (i, k) in self.keys.iter().enumerate() {
            let c = &mut cursor[*k as usize];
            self.items[*c as usize] = i as u32;
            *c += 1;
        }
    }

    #[inline]
    pub fn cell(&self, idx: usize) -> &[u32] {
        &self.items[self.starts[idx] as usize..self.starts[idx + 1] as usize]
    }
}

fn running_total(counts: &mut [u32]) {
    let mut sum = 0;
    for c in counts {
        sum += *c;
        *c = sum;
    }
}

/// Coarse grid bucketed by (cell, team) for fast enemy / ally lookups.
pub struct TargetGrid {
    pub starts: Vec<u32>,
    pub items: Vec<u32>,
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
pub const TW: usize = (MAP_SIZE / TCELL) as usize;

impl TargetGrid {
    pub fn new() -> Self {
        Self {
            starts: vec![0; TW * TW * MAX_TEAMS + 1],
            items: Vec::new(),
            keys: Vec::new(),
            mask: vec![0; TW * TW],
            injured: vec![0; TW * TW],
            news: vec![0; TW * TW * MAX_TEAMS],
        }
    }

    #[inline]
    fn cell_xy(p: Vec2) -> (i32, i32) {
        (
            ((p.x / TCELL) as i32).clamp(0, TW as i32 - 1),
            ((p.y / TCELL) as i32).clamp(0, TW as i32 - 1),
        )
    }

    pub fn build(&mut self, units: &[Unit]) {
        let n = units.len();
        self.keys.clear();
        self.keys.extend(units.iter().map(|u| {
            let (cx, cy) = Self::cell_xy(u.pos);
            ((cy as usize * TW + cx as usize) * MAX_TEAMS + u.team as usize) as u32
        }));
        self.starts.fill(0);
        self.mask.fill(0);
        self.injured.fill(0);
        self.news.fill(0);
        for (k, u) in self.keys.iter().zip(units) {
            self.starts[*k as usize + 1] += 1;
            let cell = *k as usize / MAX_TEAMS;
            self.mask[cell] |= 1 << u.team;
            if u.speaks() {
                self.news[*k as usize] |= u.intel;
            }
            if u.hp < u.kind.stats().hp * 0.97 {
                self.injured[cell] |= 1 << u.team;
            }
        }
        running_total(&mut self.starts);
        self.items.resize(n, 0);
        let mut cursor: Vec<u32> = self.starts[..TW * TW * MAX_TEAMS].to_vec();
        for (i, k) in self.keys.iter().enumerate() {
            let c = &mut cursor[*k as usize];
            self.items[*c as usize] = i as u32;
            *c += 1;
        }
    }

    #[inline]
    pub fn slice(&self, cell: usize, team: usize) -> &[u32] {
        let k = cell * MAX_TEAMS + team;
        &self.items[self.starts[k] as usize..self.starts[k + 1] as usize]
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
        let (cx, cy) = Self::cell_xy(pos);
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
                if x < 0 || y < 0 || x >= TW as i32 || y >= TW as i32 || gave_up && ring > 1 {
                    return;
                }
                let cell = y as usize * TW + x as usize;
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
        let ((x0, y0), (x1, y1)) = (Self::cell_xy(p - radius), Self::cell_xy(p + radius));
        (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| y as usize * TW + x as usize)).fold(0, |news, c| news | self.news[c * MAX_TEAMS + team])
    }

    /// How many of `team`'s units share the coarse cell around `p`.
    #[inline]
    pub fn crowd(&self, p: Vec2, team: usize) -> usize {
        let (cx, cy) = Self::cell_xy(p);
        self.slice(cy as usize * TW + cx as usize, team).len()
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
        let (cx, cy) = Self::cell_xy(pos);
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
                if x < 0 || y < 0 || x >= TW as i32 || y >= TW as i32 {
                    return;
                }
                let cell = y as usize * TW + x as usize;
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
