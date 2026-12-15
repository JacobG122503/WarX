//! Lay of the land: rivers with their bridges and fords, lakes and forests,
//! made at random from a few settings by the terrain editor.

use super::walls::{blocks_move, Tile, Walls};
use super::{map_cells, CELL, MAP_SIZE};
use rayon::prelude::*;
use glam::Vec2;

/// What the terrain editor asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Side of the square battlefield, m; the rest of the map is off limits.
    pub size: f32,
    pub seed: u64,
    /// How much of the ground is forest, 0 to 1.
    pub trees: f32,
    pub rivers: u32,
    /// Per river.
    pub bridges: u32,
    pub fords: u32,
    pub lakes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { size: MAP_SIZE, seed: 1, trees: 0.35, rivers: 1, bridges: 2, fords: 1, lakes: 2 }
    }
}

/// Corners of a battlefield `size` across, in the middle of the map.
pub fn arena(size: f32) -> (Vec2, Vec2) {
    let map = map_cells(size) as f32 * CELL;
    let half = size.clamp(CELL * 8.0, map) * 0.5;
    let mid = Vec2::splat(map * 0.5);
    // On whole cells, so the edge runs along the grid.
    let snap = |v: Vec2| (v / CELL).round() * CELL;
    (snap(mid - half), snap(mid + half))
}

/// Ground no troop may be on: off the map, or outside the battlefield.
pub fn outside(size: f32, p: Vec2) -> bool {
    let (mn, mx) = arena(size);
    p.cmplt(mn).any() || p.cmpge(mx).any()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn f32(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f32()
    }
}

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ seed.wrapping_mul(0xCB1A_B31F);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5BD1_E995);
    h ^= h >> 15;
    (h & 0xFF_FFFF) as f32 / 0xFF_FFFF as f32
}

/// Smooth noise, 0 to 1.
fn noise(p: Vec2, seed: u32) -> f32 {
    let (i, f) = (p.floor(), p - p.floor());
    let (x, y) = (i.x as i32, i.y as i32);
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let a = hash(x, y, seed);
    let b = hash(x + 1, y, seed);
    let c = hash(x, y + 1, seed);
    let d = hash(x + 1, y + 1, seed);
    let top = a + (b - a) * u.x;
    let bottom = c + (d - c) * u.x;
    top + (bottom - top) * u.y
}

fn fbm(p: Vec2, seed: u32) -> f32 {
    let (mut sum, mut amp, mut q, mut total) = (0.0, 1.0, p, 0.0);
    for k in 0..4 {
        sum += noise(q, seed.wrapping_add(k * 7919)) * amp;
        total += amp;
        amp *= 0.5;
        q *= 2.03;
    }
    sum / total
}

/// Middle of cell `i` of a map `w` cells on a side.
fn center(i: usize, w: usize) -> Vec2 {
    Vec2::new((i % w) as f32 + 0.5, (i / w) as f32 + 0.5) * CELL
}

fn in_bounds(x: i32, y: i32, w: usize) -> bool {
    x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < w
}

/// Every cell within `r` of `p`, on a map `w` cells on a side.
fn disc(p: Vec2, r: f32, w: usize, mut f: impl FnMut(usize)) {
    let (x0, y0) = Walls::cell_of(p - Vec2::splat(r));
    let (x1, y1) = Walls::cell_of(p + Vec2::splat(r));
    for y in y0.max(0)..=y1.min(w as i32 - 1) {
        for x in x0.max(0)..=x1.min(w as i32 - 1) {
            let i = y as usize * w + x as usize;
            if center(i, w).distance_squared(p) <= r * r {
                f(i);
            }
        }
    }
}

/// Meanders every river has, scaled by how much it wanders: (height, length), m.
const WAVES: [(f32, f32); 3] = [(35.0, 700.0), (12.0, 260.0), (4.0, 110.0)];
/// Width swells and narrows over this length, m.
const SWELL: f32 = 400.0;
/// Ponds out in the scenery keep at least this far from the battlefield, m.
const POND_CLEAR: f32 = 150.0;

/// A river: a curve that winds across the battlefield and on past it,
/// forever. The same numbers draw it in the shader beyond the map.
#[derive(Clone, Copy, Debug)]
pub struct Course {
    /// A point on its general line, and the way that line runs.
    pub o: Vec2,
    pub d: Vec2,
    pub wide: f32,
    /// How much it meanders, and where along each wave (and the swell) it starts.
    pub wander: f32,
    pub phase: [f32; 4],
}

impl Course {
    /// How far it strays from its line `s` m along it, and how steeply.
    fn bend(&self, s: f32) -> (f32, f32) {
        let (mut m, mut slope) = (0.0, 0.0);
        for (k, (h, len)) in WAVES.into_iter().enumerate() {
            let f = std::f32::consts::TAU / len;
            m += h * (s * f + self.phase[k]).sin();
            slope += h * f * (s * f + self.phase[k]).cos();
        }
        (m * self.wander, slope * self.wander)
    }

    fn width(&self, s: f32) -> f32 {
        self.wide * (0.85 + 0.2 * (s * std::f32::consts::TAU / SWELL + self.phase[3]).sin())
    }

    fn point(&self, s: f32) -> Vec2 {
        self.o + self.d * s + self.d.perp() * self.bend(s).0
    }

    fn flow(&self, s: f32) -> Vec2 {
        (self.d + self.d.perp() * self.bend(s).1).normalize()
    }

    /// Is `q` in it?
    pub fn wets(&self, q: Vec2) -> bool {
        let r = q - self.o;
        let s = r.dot(self.d);
        let (m, slope) = self.bend(s);
        (r.dot(self.d.perp()) - m).abs() / (1.0 + slope * slope).sqrt() < self.width(s) * 0.5
    }
}

/// The rivers the settings ask for.
pub fn courses(s: &Settings) -> Vec<Course> {
    let mut rng = Rng(s.seed ^ 0x0071_7E25);
    let (mn, mx) = arena(s.size);
    let (mid, size) = ((mn + mx) * 0.5, mx - mn);
    (0..s.rivers)
        .map(|_| {
            let o = mid + Vec2::new(rng.range(-0.25, 0.25), rng.range(-0.25, 0.25)) * size;
            let d = Vec2::from_angle(rng.range(0.0, std::f32::consts::PI));
            let wide = rng.range(7.0, 13.0);
            let wander = rng.range(0.6, 1.2);
            let phase = [0; 4].map(|_| rng.range(0.0, std::f32::consts::TAU));
            Course { o, d, wide, wander, phase }
        })
        .collect()
}

fn seed32(s: &Settings) -> u32 {
    (s.seed as u32) ^ ((s.seed >> 32) as u32)
}

/// Seeds of the forests and of the ponds out in the scenery.
fn forest_seed(s: &Settings) -> u32 {
    seed32(s) ^ 0x7EE5
}

fn pond_seed(s: &Settings) -> u32 {
    seed32(s) ^ 0x90_4D
}

/// How wooded the land is at `p`: forest where this is over the cut.
fn wood(p: Vec2, fs: u32) -> f32 {
    fbm(p * 0.011, fs) + (fbm(p * 0.05, fs ^ 99) - 0.5) * 0.12
}

/// Woodiness over which there's forest: `trees` of the land is.
fn forest_cut(s: &Settings) -> f32 {
    let share = s.trees.min(1.0);
    if share >= 1.0 {
        return f32::MIN;
    }
    let fs = forest_seed(s);
    // About as many samples whatever the map's size.
    let w = map_cells(s.size);
    let step = (w * w / 52_000).max(5);
    let mut sample: Vec<f32> = (0..w * w).step_by(step).map(|i| wood(center(i, w), fs)).collect();
    let k = ((1.0 - share.max(0.0)) * (sample.len() - 1) as f32) as usize;
    *sample.select_nth_unstable_by(k, |a, b| a.total_cmp(b)).1
}

/// A tree in cell (x, y), where the woodiness is `w`?
fn tree_in(x: i32, y: i32, w: f32, cut: f32, s: &Settings) -> bool {
    let roll = hash(x, y, forest_seed(s) ^ 0x51);
    // Thinner toward the forest's edge.
    let thick = ((w - cut) * 14.0 + 0.35).clamp(0.0, 1.0);
    s.trees > 0.0 && (roll < thick * 0.3 || roll < 0.004 * s.trees)
}

/// How far `p` is outside the battlefield, m.
fn beyond(p: Vec2, mn: Vec2, mx: Vec2) -> f32 {
    (mn - p).max(p - mx).max(Vec2::ZERO).length()
}

/// Out in the scenery, a pond at `p` above 0.5.
fn pond(p: Vec2, s: &Settings, mn: Vec2, mx: Vec2) -> f32 {
    if s.lakes == 0 {
        return 0.0;
    }
    let near = (1.0 - beyond(p, mn, mx) / POND_CLEAR).max(0.0);
    let cut = 0.74 - s.lakes.min(12) as f32 * 0.008 + near * 0.4;
    0.5 + (fbm(p * 0.0035, pond_seed(s)) - cut) * 12.0
}

/// What the land beyond the battlefield has in cell (x, y), which may be
/// off the map: what the shader draws there (see ground.wgsl).
fn scenery_cell(x: i32, y: i32, s: &Settings, rivers: &[Course], cut: f32) -> u8 {
    let p = (Vec2::new(x as f32, y as f32) + 0.5) * CELL;
    let (mn, mx) = arena(s.size);
    if rivers.iter().any(|r| r.wets(p)) || pond(p, s, mn, mx) > 0.5 {
        Tile::Water as u8
    } else if pond(p, s, mn, mx) < 0.4 && tree_in(x, y, wood(p, forest_seed(s)), cut, s) {
        Tile::Tree as u8
    } else {
        0
    }
}

/// The map as the terrain editor pictures it: the battlefield, and the land
/// around it that nobody goes into.
pub fn picture(s: &Settings) -> Vec<u8> {
    let mut tiles = generate(s);
    let (rivers, cut, w) = (courses(s), forest_cut(s), map_cells(s.size));
    tiles.par_iter_mut().enumerate().for_each(|(i, t)| {
        if *t == Tile::Edge as u8 {
            *t = scenery_cell((i % w) as i32, (i / w) as i32, s, &rivers, cut);
        }
    });
    tiles
}

/// Most rivers drawn beyond the battlefield.
pub const DRAWN_RIVERS: usize = 16;

/// What the ground shader needs to draw the land beyond the battlefield
/// (`Land` in ground.wgsl).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Scenery {
    /// Battlefield corners.
    pub arena: [f32; 4],
    /// Forest cut, how wooded, forests at all (1 or 0), ponds (how many lakes).
    pub forest: [f32; 4],
    /// Forest seed, pond seed, rivers.
    pub seeds: [u32; 4],
    /// Three each: (o, d), (wide, wander, phase 0, phase 1), (phase 2, phase 3).
    pub rivers: [[f32; 4]; DRAWN_RIVERS * 3],
}

/// The scenery `land` makes; open ground around the whole map if none.
pub fn scenery(land: Option<&Settings>) -> Scenery {
    let blank = Settings { trees: 0.0, rivers: 0, lakes: 0, ..Default::default() };
    let s = land.unwrap_or(&blank);
    let (mn, mx) = arena(s.size);
    let rivers = courses(s);
    let mut out = Scenery {
        arena: [mn.x, mn.y, mx.x, mx.y],
        forest: [forest_cut(s), s.trees, (s.trees > 0.0) as u32 as f32, s.lakes as f32],
        seeds: [forest_seed(s), pond_seed(s), rivers.len().min(DRAWN_RIVERS) as u32, 0],
        rivers: [[0.0; 4]; DRAWN_RIVERS * 3],
    };
    for (k, r) in rivers.iter().take(DRAWN_RIVERS).enumerate() {
        out.rivers[k * 3] = [r.o.x, r.o.y, r.d.x, r.d.y];
        out.rivers[k * 3 + 1] = [r.wide, r.wander, r.phase[0], r.phase[1]];
        out.rivers[k * 3 + 2] = [r.phase[2], r.phase[3], 0.0, 0.0];
    }
    out
}

/// The battlefield the settings describe: a tile for every cell of the map,
/// `map_cells(s.size)` on a side.
pub fn generate(s: &Settings) -> Vec<u8> {
    let w = map_cells(s.size);
    let center = |i: usize| center(i, w);
    let mut tiles = vec![0u8; w * w];
    let mut rng = Rng(s.seed ^ 0x5EED_0F_1A2D);
    let seed = seed32(s);
    let (mn, mx) = arena(s.size);
    // Ground kept clear of trees: the ends of bridges and fords.
    let mut clear = vec![false; w * w];

    // ---- lakes, well inside, so none runs off the battlefield's edge
    for k in 0..s.lakes {
        let r = rng.range(12.0, 42.0).min((mx - mn).min_element() * 0.2);
        let lo = mn + Vec2::splat(r * 1.5);
        let hi = (mx - Vec2::splat(r * 1.5)).max(lo);
        let c = Vec2::new(rng.range(lo.x, hi.x), rng.range(lo.y, hi.y));
        let ls = seed.wrapping_add(k * 131);
        disc(c, r * 1.4, w, |i| {
            let p = center(i);
            let d = p.distance(c) / r + (fbm(p * 0.045, ls) - 0.5) * 0.9;
            if d < 1.0 {
                tiles[i] = Tile::Water as u8;
            }
        });
    }

    // ---- rivers, then their crossings
    let rivers = courses(s);
    tiles.par_iter_mut().enumerate().for_each(|(i, t)| {
        if rivers.iter().any(|r| r.wets(center(i))) {
            *t = Tile::Water as u8;
        }
    });
    for rv in &rivers {
        // Where its line crosses the battlefield.
        let (mut s0, mut s1) = (f32::MIN, f32::MAX);
        for axis in 0..2 {
            let (o, d) = (rv.o[axis], rv.d[axis]);
            if d.abs() < 1e-6 {
                continue;
            }
            let (a, b) = ((mn[axis] - o) / d, (mx[axis] - o) / d);
            s0 = s0.max(a.min(b));
            s1 = s1.min(a.max(b));
        }
        if s1 <= s0 {
            continue;
        }
        let crossings = s.bridges + s.fords;
        let mut order: Vec<bool> = (0..crossings).map(|c| c < s.bridges).collect();
        // Bridges and fords mixed along the river.
        for i in (1..order.len()).rev() {
            order.swap(i, (rng.next() % (i as u64 + 1)) as usize);
        }
        for (c, bridge) in order.into_iter().enumerate() {
            let t = (c as f32 + 0.5 + rng.range(-0.25, 0.25)) / crossings as f32;
            let at = s0 + (s1 - s0) * (0.08 + 0.84 * t);
            let (p, dir, rw) = (rv.point(at), rv.flow(at), rv.width(at));
            if bridge {
                // Straight across, as wide as a road.
                let along = if dir.x.abs() > dir.y.abs() { Vec2::Y } else { Vec2::X };
                let tile = if along == Vec2::X { Tile::BridgeH } else { Tile::BridgeV } as u8;
                let side = along.perp();
                for lane in -1..=1 {
                    for sign in [-1.0f32, 1.0] {
                        let mut q = p + side * lane as f32 * CELL;
                        for _ in 0..(rw as i32 * 4 + 60) {
                            let (x, y) = Walls::cell_of(q);
                            if !in_bounds(x, y, w) {
                                break;
                            }
                            let i = y as usize * w + x as usize;
                            if tiles[i] != Tile::Water as u8 && tiles[i] != Tile::Ford as u8 && tiles[i] != tile {
                                disc(q, 9.0, w, |i| clear[i] = true);
                                break;
                            }
                            tiles[i] = tile;
                            q += along * sign * CELL * 0.5;
                        }
                    }
                }
            } else {
                for k in -6..=6 {
                    let q = rv.point(at + k as f32);
                    disc(q, rw * 0.75 + 1.0, w, |i| {
                        if tiles[i] == Tile::Water as u8 {
                            tiles[i] = Tile::Ford as u8;
                        }
                    });
                    disc(q, rw * 0.5 + 9.0, w, |i| clear[i] = true);
                }
            }
        }
    }

    // ---- forests, and a tree here and there
    if s.trees > 0.0 {
        let (cut, fs) = (forest_cut(s), forest_seed(s));
        tiles.par_iter_mut().zip(&clear).enumerate().for_each(|(i, (t, &clear))| {
            if *t == 0 && !clear && tree_in((i % w) as i32, (i / w) as i32, wood(center(i), fs), cut, s) {
                *t = Tile::Tree as u8;
            }
        });
    }

    // ---- outside the battlefield
    let (mn, mx) = arena(s.size);
    tiles.par_iter_mut().enumerate().for_each(|(i, t)| {
        let p = center(i);
        if p.cmplt(mn).any() || p.cmpge(mx).any() {
            *t = Tile::Edge as u8;
        }
    });

    fill_pockets(&mut tiles);
    tiles
}

/// Ground walled in by trees, too small to fight in, becomes forest too, so
/// nobody ends up stuck there.
fn fill_pockets(tiles: &mut [u8]) {
    let w = (tiles.len() as f64).sqrt() as usize;
    const NO: u32 = u32::MAX;
    // Which patch of open ground each cell is in; each patch's size, and
    // whether it reaches water.
    let mut group = vec![NO; tiles.len()];
    let mut groups: Vec<(usize, bool)> = Vec::new();
    let mut stack = Vec::new();
    for start in 0..tiles.len() {
        if group[start] != NO || blocks_move(tiles[start]) {
            continue;
        }
        let id = groups.len() as u32;
        let (mut size, mut by_water) = (0, false);
        stack.push(start);
        group[start] = id;
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if !in_bounds(nx, ny, w) {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if blocks_move(tiles[j]) {
                    by_water |= tiles[j] == Tile::Water as u8;
                    continue;
                }
                if group[j] == NO {
                    group[j] = id;
                    stack.push(j);
                }
            }
        }
        groups.push((size, by_water));
    }
    // Islands and riverbanks stay; ground walled in by trees alone is forest.
    let most = groups.iter().map(|g| g.0).max().unwrap_or(0);
    tiles.par_iter_mut().zip(&group).for_each(|(t, &g)| {
        if g != NO && !groups[g as usize].1 && groups[g as usize].0 < most {
            *t = Tile::Tree as u8;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(t: &[u8], tile: Tile) -> usize {
        t.iter().filter(|&&x| x == tile as u8).count()
    }

    /// Cells reachable on foot from `from`.
    fn reach(t: &[u8], from: usize) -> Vec<bool> {
        let mut seen = vec![false; t.len()];
        let mut stack = vec![from];
        seen[from] = true;
        let w = (t.len() as f64).sqrt() as usize;
        while let Some(i) = stack.pop() {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if in_bounds(nx, ny, w) {
                    let j = ny as usize * w + nx as usize;
                    if !seen[j] && !blocks_move(t[j]) {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        seen
    }

    #[test]
    fn the_same_settings_make_the_same_land() {
        let s = Settings { seed: 42, ..Default::default() };
        assert_eq!(generate(&s), generate(&s));
        assert_ne!(generate(&s), generate(&Settings { seed: 43, ..s }));
    }

    #[test]
    fn nothing_asked_for_is_open_ground() {
        let s = Settings { trees: 0.0, rivers: 0, lakes: 0, ..Default::default() };
        assert!(generate(&s).iter().all(|&t| t == 0));
        let small = generate(&Settings { size: 300.0, ..s });
        let (mn, mx) = arena(300.0);
        assert!((mx - mn - Vec2::splat(300.0)).abs().max_element() <= CELL);
        let edge = count(&small, Tile::Edge);
        let open = small.len() - edge;
        assert!((open as f32 - (300.0 / CELL).powi(2)).abs() < 600.0, "{open} open cells");
    }

    #[test]
    fn more_trees_and_rivers_when_asked_for() {
        let few = generate(&Settings { seed: 7, trees: 0.15, ..Default::default() });
        let many = generate(&Settings { seed: 7, trees: 0.9, ..Default::default() });
        assert!(count(&many, Tile::Tree) > count(&few, Tile::Tree) * 2, "{} {}", count(&many, Tile::Tree), count(&few, Tile::Tree));
        let one = generate(&Settings { seed: 7, rivers: 1, lakes: 0, trees: 0.0, ..Default::default() });
        let three = generate(&Settings { seed: 7, rivers: 3, lakes: 0, trees: 0.0, ..Default::default() });
        assert!(count(&three, Tile::Water) > count(&one, Tile::Water) * 2);
    }

    /// A river with bridges and fords can be crossed; one without, can't.
    #[test]
    fn rivers_are_crossed_at_bridges_and_fords_only() {
        for seed in 1..12 {
            for (bridges, fords) in [(1, 0), (0, 1), (2, 2), (0, 0)] {
                let s = Settings { seed, trees: 0.0, rivers: 1, lakes: 0, bridges, fords, ..Default::default() };
                let t = generate(&s);
                assert_eq!(count(&t, Tile::BridgeH) + count(&t, Tile::BridgeV) > 0, bridges > 0, "seed {seed}");
                assert_eq!(count(&t, Tile::Ford) > 0, fords > 0, "seed {seed}");
                // Open ground on both banks reaches the other bank.
                let start = (0..t.len()).find(|&i| t[i] == 0).unwrap();
                let seen = reach(&t, start);
                let cut_off = (0..t.len()).filter(|&i| t[i] == 0 && !seen[i]).count();
                if bridges + fords > 0 {
                    assert!(cut_off < 400, "seed {seed}: {cut_off} cells can't be reached");
                } else {
                    assert!(cut_off > 5000, "seed {seed}: the river doesn't divide the land");
                }
            }
        }
    }

    /// Forests have room to walk through, and nobody is boxed in by trees.
    #[test]
    fn forests_leave_no_pockets() {
        let t = generate(&Settings { seed: 3, trees: 1.0, rivers: 0, lakes: 0, ..Default::default() });
        let trees = count(&t, Tile::Tree) as f32 / t.len() as f32;
        assert!(trees > 0.12 && trees < 0.5, "{trees}");
        let start = (0..t.len()).find(|&i| t[i] == 0).unwrap();
        let seen = reach(&t, start);
        let cut_off = (0..t.len()).filter(|&i| t[i] == 0 && !seen[i]).count();
        assert_eq!(cut_off, 0);
    }
}
