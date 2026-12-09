//! Per-team flow fields: "distance to the nearest enemy" over the nav grid,
//! computed with Dial's algorithm (bucketed Dijkstra). Units walk downhill.

use super::walls::{blocks_move, Walls};
use super::{CELL, MAX_TEAMS, NAV_W};
use glam::Vec2;
use rayon::prelude::*;

pub const UNREACHABLE: u16 = u16::MAX;

pub struct FlowFields {
    pub dist: Vec<Vec<u16>>,
}

const ORTH: u32 = 2;
const DIAG: u32 = 3;
const WIRE_MULT: u32 = 4;
const NB: usize = 16;

impl FlowFields {
    pub fn new() -> Self {
        Self { dist: (0..MAX_TEAMS).map(|_| vec![UNREACHABLE; NAV_W * NAV_W]).collect() }
    }

    /// Recompute fields for every team present. `occ` is the per-cell team mask.
    pub fn compute(&mut self, walls: &Walls, occ: &[u8], present: u8) {
        self.dist.par_iter_mut().enumerate().for_each(|(team, d)| {
            if present & (1 << team) == 0 {
                return;
            }
            let enemies = present & !(1u8 << team);
            dial(d, walls, occ, enemies);
        });
    }

    #[inline]
    pub fn dist_at(&self, team: usize, p: Vec2) -> u16 {
        let (cx, cy) = Walls::cell_of(p);
        if !Walls::in_bounds(cx, cy) {
            return UNREACHABLE;
        }
        self.dist[team][cy as usize * NAV_W + cx as usize]
    }

    /// Direction to walk to get closer to the nearest enemy, if any route exists.
    pub fn dir(&self, team: usize, p: Vec2, walls: &Walls) -> Option<Vec2> {
        let d = &self.dist[team];
        let (cx, cy) = Walls::cell_of(p);
        if !Walls::in_bounds(cx, cy) {
            return None;
        }
        let here = d[cy as usize * NAV_W + cx as usize];
        let mut best = here;
        let mut best_cell: Option<(i32, i32)> = None;
        // Smooth gradient over the reachable neighbours (avoids 8-way banding).
        let mut grad = Vec2::ZERO;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if !Walls::in_bounds(nx, ny) {
                continue;
            }
            if dx != 0 && dy != 0 {
                // No corner cutting.
                if blocks_move(walls.get(cx + dx, cy)) || blocks_move(walls.get(cx, cy + dy)) {
                    continue;
                }
            }
            let v = d[ny as usize * NAV_W + nx as usize];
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

fn dial(d: &mut [u16], walls: &Walls, occ: &[u8], enemies: u8) {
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
    let w = NAV_W as i32;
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
                let t = walls.tile[ni];
                if blocks_move(t) {
                    continue;
                }
                let diag = dx != 0 && dy != 0;
                if diag
                    && (blocks_move(walls.tile[(cy * w + nx) as usize])
                        || blocks_move(walls.tile[(ny * w + cx) as usize]))
                {
                    continue;
                }
                let mut cost = if diag { DIAG } else { ORTH };
                if t == 3 {
                    cost *= WIRE_MULT;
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
