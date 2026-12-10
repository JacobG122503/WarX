//! What of the ground cache has to be drawn again.
//!
//! Terrain and walls cost a lot per pixel and rarely change, so they are kept
//! in a screen-sized texture that wraps around: the map pixel at `(x, y)` from
//! the map's corner is always at `(x, y)` modulo the screen size. Moving the
//! camera leaves everything already drawn where it is.

use crate::camera::Camera;
use crate::sim::walls::Walls;
use crate::sim::{CELL, NAV_W};
use glam::{I64Vec2, Vec2};
use rayon::prelude::*;

/// Walls are compared in blocks this many cells across.
const BLOCK: usize = 8;
/// Walls change the look of the ground this far away (shadows), in meters.
const REACH: f32 = 3.0;

/// Wall cells from `min` up to, not including, `max`.
pub struct Cells {
    pub min: (usize, usize),
    pub max: (usize, usize),
}

/// On-screen pixels from `min` up to, not including, `max`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    min: I64Vec2,
    max: I64Vec2,
}

/// A piece of the cache texture to draw. `wrap`: which side of the
/// wrap-around it is on (bit 0 across, bit 1 down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub wrap: u32,
}

#[derive(Default)]
pub struct Cache {
    /// The view the cache holds: center in pixels from the map's corner,
    /// zoom, and how visible the placement grid is.
    view: Option<(I64Vec2, f32, f32)>,
    size: I64Vec2,
    stale: Vec<Area>,
}

impl Cache {
    /// The texture is new: nothing in it counts.
    pub fn forget(&mut self) {
        self.view = None;
    }

    /// Point the cache at this view. Returns where the screen's top-left
    /// pixel is in it.
    pub fn look(&mut self, center: I64Vec2, zoom: f32, grid: f32, size: (u32, u32)) -> (u32, u32) {
        self.size = I64Vec2::new(size.0.max(1) as i64, size.1.max(1) as i64);
        let moved = match self.view {
            Some((from, z, g)) if z == zoom && g == grid => center - from,
            _ => self.size,
        };
        self.view = Some((center, zoom, grid));
        let all = Area { min: I64Vec2::ZERO, max: self.size };
        if moved.abs().cmpge(self.size).any() {
            self.stale = vec![all];
        } else {
            // The strips that came into view: a full-height one at the side,
            // then what it leaves of the top or bottom.
            let mut rest = all;
            if moved.x != 0 {
                let mut side = all;
                if moved.x > 0 {
                    side.min.x = self.size.x - moved.x;
                    rest.max.x = side.min.x;
                } else {
                    side.max.x = -moved.x;
                    rest.min.x = side.max.x;
                }
                self.stale.push(side);
            }
            if moved.y > 0 {
                rest.min.y = self.size.y - moved.y;
                self.stale.push(rest);
            } else if moved.y < 0 {
                rest.max.y = -moved.y;
                self.stale.push(rest);
            }
        }
        let corner = self.corner();
        (corner.x as u32, corner.y as u32)
    }

    fn corner(&self) -> I64Vec2 {
        self.view.map_or(I64Vec2::ZERO, |v| v.0.rem_euclid(self.size))
    }

    /// These walls look different now.
    pub fn walls_changed(&mut self, cells: &Cells, cam: &Camera) {
        let at = |c: (usize, usize), by: f32| cam.world_to_screen(Vec2::new(c.0 as f32, c.1 as f32) * CELL + by);
        let min = at(cells.min, -REACH).floor().as_i64vec2().max(I64Vec2::ZERO);
        let max = at(cells.max, REACH).ceil().as_i64vec2().min(self.size);
        if min.cmplt(max).all() {
            self.stale.push(Area { min, max });
        }
    }

    /// What to draw now, cut up where the cache wraps around.
    pub fn take_stale(&mut self) -> Vec<Piece> {
        let mut stale = std::mem::take(&mut self.stale);
        let px = |a: &Area| (a.max - a.min).element_product();
        if stale.iter().map(px).sum::<i64>() > self.size.element_product() {
            stale = vec![Area { min: I64Vec2::ZERO, max: self.size }];
        }
        let corner = self.corner();
        let mut out = Vec::new();
        for a in &stale {
            for wrap in 0..4u32 {
                let shift = corner - I64Vec2::new((wrap & 1) as i64, (wrap >> 1) as i64) * self.size;
                let min = (a.min + shift).max(I64Vec2::ZERO);
                let max = (a.max + shift).min(self.size);
                if min.cmplt(max).all() {
                    out.push(Piece {
                        x: min.x as u32,
                        y: min.y as u32,
                        w: (max.x - min.x) as u32,
                        h: (max.y - min.y) as u32,
                        wrap,
                    });
                }
            }
        }
        out
    }
}

/// Copy the walls (tile and hit points) into the texture's pixels; returns
/// the areas that differ.
pub fn wall_changes(pixels: &mut [u8], walls: &Walls) -> Vec<Cells> {
    let per_row = NAV_W.div_ceil(BLOCK);
    pixels
        .par_chunks_mut(NAV_W * 4 * BLOCK)
        .enumerate()
        .flat_map_iter(|(by, rows)| {
            let mut changed = vec![false; per_row];
            for (r, row) in rows.chunks_exact_mut(NAV_W * 4).enumerate() {
                let start = (by * BLOCK + r) * NAV_W;
                for (x, px) in row.chunks_exact_mut(4).enumerate() {
                    let new = [walls.tile[start + x], (walls.hp_frac(start + x) * 255.0) as u8];
                    if px[..2] != new {
                        px[..2].copy_from_slice(&new);
                        changed[x / BLOCK] = true;
                    }
                }
            }
            // Neighbors go together.
            let (y0, y1) = (by * BLOCK, ((by + 1) * BLOCK).min(NAV_W));
            let mut out: Vec<Cells> = Vec::new();
            for bx in (0..per_row).filter(|&b| changed[b]) {
                let (x0, x1) = (bx * BLOCK, ((bx + 1) * BLOCK).min(NAV_W));
                match out.last_mut() {
                    Some(c) if c.max.0 == x0 => c.max.0 = x1,
                    _ => out.push(Cells { min: (x0, y0), max: (x1, y1) }),
                }
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Follow the camera around, drawing only what the cache asks for, and
    /// check every pixel on the screen is the one that belongs there.
    #[test]
    fn the_ground_cache_always_shows_the_right_place() {
        let size = (37u32, 23u32);
        let mut cache = Cache::default();
        let mut held = vec![None; (size.0 * size.1) as usize];
        let mut drawn = 0;
        let mut at = I64Vec2::new(5, -3);
        let steps = [(0, 0), (4, 0), (0, 6), (-9, 2), (-30, -20), (36, 22), (1, -1), (200, 3), (0, 0), (-7, -11)];
        for (dx, dy) in steps {
            at += I64Vec2::new(dx, dy);
            let corner = cache.look(at, 8.0, 0.0, size);
            for p in cache.take_stale() {
                assert!(p.x + p.w <= size.0 && p.y + p.h <= size.1, "{p:?}");
                for y in p.y..p.y + p.h {
                    for x in p.x..p.x + p.w {
                        // As in vs_terrain.
                        let sx = (x + (p.wrap & 1) * size.0) as i64 - corner.0 as i64;
                        let sy = (y + (p.wrap >> 1) * size.1) as i64 - corner.1 as i64;
                        held[(y * size.0 + x) as usize] = Some(at + I64Vec2::new(sx, sy));
                        drawn += 1;
                    }
                }
            }
            for sy in 0..size.1 {
                for sx in 0..size.0 {
                    let (cx, cy) = ((sx + corner.0) % size.0, (sy + corner.1) % size.1);
                    let want = at + I64Vec2::new(sx as i64, sy as i64);
                    assert_eq!(held[(cy * size.0 + cx) as usize], Some(want), "after moving {dx},{dy}");
                }
            }
        }
        assert!(drawn < size.0 * size.1 * 7, "nearly everything was drawn again: {drawn}");
        assert!(cache.take_stale().is_empty());
    }
}
