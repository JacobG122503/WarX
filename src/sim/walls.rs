//! Static defenses on a coarse cell grid: walls, sandbags and barbed wire.

use super::{CELL, MAP_SIZE, NAV_W};
use glam::Vec2;

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tile {
    Empty = 0,
    /// Blocks movement and line of sight.
    Wall = 1,
    /// Blocks movement, gives cover, can be shot over.
    Sandbag = 2,
    /// Passable but very slow and costly to path through.
    Wire = 3,
    /// Chest-high concrete: like sandbags (blocks movement, can be shot over,
    /// gives cover) but nearly as tough as a full wall.
    HalfWall = 4,
}

impl Tile {
    pub fn from_u8(v: u8) -> Tile {
        match v {
            1 => Tile::Wall,
            2 => Tile::Sandbag,
            3 => Tile::Wire,
            4 => Tile::HalfWall,
            _ => Tile::Empty,
        }
    }
    pub fn max_hp(self) -> f32 {
        match self {
            Tile::Empty => 0.0,
            Tile::Wall => 4000.0,
            Tile::Sandbag => 380.0,
            Tile::Wire => 140.0,
            Tile::HalfWall => 3000.0,
        }
    }
    /// Share of a stray bullet's damage a tile takes. Masonry shrugs off
    /// small arms: it takes thousands of rounds (or a few shells) to bring down.
    pub fn bullet_mult(self) -> f32 {
        match self {
            Tile::Wall | Tile::HalfWall => 0.08,
            _ => 1.0,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Tile::Empty => "Empty",
            Tile::Wall => "Wall",
            Tile::Sandbag => "Sandbags",
            Tile::Wire => "Barbed Wire",
            Tile::HalfWall => "Half Wall",
        }
    }
}

#[inline]
pub fn blocks_move(t: u8) -> bool {
    t == 1 || t == 2 || t == 4
}
/// Low cover that can be fired over: sandbags and half walls.
#[inline]
pub fn is_low_cover(t: u8) -> bool {
    t == 2 || t == 4
}
#[inline]
pub fn blocks_los(t: u8) -> bool {
    t == 1
}

#[derive(Clone)]
pub struct Walls {
    pub tile: Vec<u8>,
    pub hp: Vec<f32>,
    /// What stood in each cell before it was brought down, for engineers to
    /// put back up.
    pub fell: Vec<u8>,
    /// Bumped whenever the layout changes (render upload + flow invalidation).
    pub version: u64,
    /// Bumped when only hit points change (damage / repair shading).
    pub hp_version: u64,
}

impl Default for Walls {
    fn default() -> Self {
        Self::new()
    }
}

impl Walls {
    pub fn new() -> Self {
        Self { tile: vec![0; NAV_W * NAV_W], hp: vec![0.0; NAV_W * NAV_W], fell: vec![0; NAV_W * NAV_W], version: 1, hp_version: 0 }
    }

    pub fn clear(&mut self) {
        self.tile.fill(0);
        self.hp.fill(0.0);
        self.fell.fill(0);
        self.version += 1;
    }

    #[inline]
    pub fn cell_of(p: Vec2) -> (i32, i32) {
        ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
    }

    #[inline]
    pub fn in_bounds(cx: i32, cy: i32) -> bool {
        cx >= 0 && cy >= 0 && (cx as usize) < NAV_W && (cy as usize) < NAV_W
    }

    #[inline]
    pub fn get(&self, cx: i32, cy: i32) -> u8 {
        if Self::in_bounds(cx, cy) {
            self.tile[cy as usize * NAV_W + cx as usize]
        } else {
            0
        }
    }

    #[inline]
    pub fn at(&self, p: Vec2) -> u8 {
        let (cx, cy) = Self::cell_of(p);
        self.get(cx, cy)
    }

    pub fn set_cell(&mut self, cx: i32, cy: i32, t: Tile) {
        if !Self::in_bounds(cx, cy) {
            return;
        }
        let i = cy as usize * NAV_W + cx as usize;
        self.fell[i] = 0;
        if self.tile[i] != t as u8 || (t != Tile::Empty && self.hp[i] < t.max_hp()) {
            self.tile[i] = t as u8;
            self.hp[i] = t.max_hp();
            self.version += 1;
        }
    }

    /// Fill all cells whose center is within `radius` meters of `center`.
    pub fn paint(&mut self, center: Vec2, radius: f32, t: Tile) {
        let r = radius.max(CELL * 0.5);
        let (x0, y0) = Self::cell_of(center - Vec2::splat(r));
        let (x1, y1) = Self::cell_of(center + Vec2::splat(r));
        let last = NAV_W as i32 - 1;
        for cy in y0.max(0)..=y1.min(last) {
            for cx in x0.max(0)..=x1.min(last) {
                let c = Vec2::new((cx as f32 + 0.5) * CELL, (cy as f32 + 0.5) * CELL);
                if c.distance_squared(center) <= r * r {
                    self.set_cell(cx, cy, t);
                }
            }
        }
    }

    /// Paint a thick straight line.
    pub fn paint_line(&mut self, a: Vec2, b: Vec2, radius: f32, t: Tile) {
        let len = a.distance(b);
        let steps = (len / (CELL * 0.5)).ceil().max(1.0) as i32;
        for i in 0..=steps {
            let p = a.lerp(b, i as f32 / steps as f32);
            self.paint(p, radius, t);
        }
    }

    /// Damage a cell; returns true if it was destroyed.
    pub fn damage(&mut self, idx: usize, amount: f32) -> bool {
        if self.tile[idx] == 0 {
            return false;
        }
        self.hp[idx] -= amount;
        self.hp_version += 1;
        if self.hp[idx] <= 0.0 {
            self.fell[idx] = self.tile[idx];
            self.tile[idx] = 0;
            self.hp[idx] = 0.0;
            self.version += 1;
            return true;
        }
        false
    }

    /// Engineers: restore hit points of an existing defense.
    pub fn repair(&mut self, idx: usize, amount: f32) {
        let t = Tile::from_u8(self.tile[idx]);
        if t != Tile::Empty && self.hp[idx] < t.max_hp() {
            // Tougher materials go up proportionally faster, so a wall takes an
            // engineer about as long as it always did.
            let amount = amount * (t.max_hp() / 900.0).max(1.0);
            self.hp[idx] = (self.hp[idx] + amount).min(t.max_hp());
            self.hp_version += 1;
        }
    }

    /// Engineers: lay the foundation of a new defense (starts weak, then gets repaired up).
    pub fn build(&mut self, idx: usize, t: Tile) {
        if self.tile[idx] == 0 && t != Tile::Empty {
            self.tile[idx] = t as u8;
            self.hp[idx] = t.max_hp() * 0.12;
            self.fell[idx] = 0;
            self.version += 1;
        }
    }

    pub fn hp_frac(&self, idx: usize) -> f32 {
        let t = Tile::from_u8(self.tile[idx]);
        if t == Tile::Empty {
            0.0
        } else {
            (self.hp[idx] / t.max_hp()).clamp(0.0, 1.0)
        }
    }

    /// Grid line-of-sight test (only full walls block).
    /// Ignores the start and end cells so units hugging a wall can still fight.
    pub fn los(&self, a: Vec2, b: Vec2) -> bool {
        let a = a / CELL;
        let b = b / CELL;
        let (mut x, mut y) = (a.x.floor() as i32, a.y.floor() as i32);
        let (ex, ey) = (b.x.floor() as i32, b.y.floor() as i32);
        if x == ex && y == ey {
            return true;
        }
        let d = b - a;
        let step_x = if d.x > 0.0 { 1 } else { -1 };
        let step_y = if d.y > 0.0 { 1 } else { -1 };
        let tdx = if d.x != 0.0 { (1.0 / d.x).abs() } else { f32::INFINITY };
        let tdy = if d.y != 0.0 { (1.0 / d.y).abs() } else { f32::INFINITY };
        let mut tmx = if d.x != 0.0 {
            let edge = if step_x > 0 { x as f32 + 1.0 } else { x as f32 };
            (edge - a.x) / d.x
        } else {
            f32::INFINITY
        };
        let mut tmy = if d.y != 0.0 {
            let edge = if step_y > 0 { y as f32 + 1.0 } else { y as f32 };
            (edge - a.y) / d.y
        } else {
            f32::INFINITY
        };
        let max_steps = ((ex - x).abs() + (ey - y).abs() + 2) as usize;
        for _ in 0..max_steps {
            if tmx < tmy {
                x += step_x;
                tmx += tdx;
            } else {
                y += step_y;
                tmy += tdy;
            }
            if x == ex && y == ey {
                return true;
            }
            if blocks_los(self.get(x, y)) {
                return false;
            }
        }
        true
    }

    /// If something stands between the shooter (direction `from_dir`, pointing
    /// shooter -> target) and a target at `p`, return that cover cell.
    pub fn cover(&self, p: Vec2, from_dir: Vec2) -> Option<usize> {
        for k in [1.1f32, 2.2] {
            let q = p - from_dir * k;
            let (cx, cy) = Self::cell_of(q);
            if Self::in_bounds(cx, cy) {
                let t = self.tile[cy as usize * NAV_W + cx as usize];
                if blocks_move(t) {
                    return Some(cy as usize * NAV_W + cx as usize);
                }
            }
        }
        None
    }

    /// Is there a sandbag / half-wall line between `p` and the enemy direction `dir`
    /// (directly ahead, within a few meters)?
    pub fn sandbag_cover(&self, p: Vec2, dir: Vec2) -> bool {
        let side = Vec2::new(-dir.y, dir.x);
        for k in [0.9f32, 1.9, 2.9] {
            for s in [0.0f32, -0.9, 0.9] {
                let q = p + dir * k + side * s;
                let (cx, cy) = Self::cell_of(q);
                if Self::in_bounds(cx, cy) && is_low_cover(self.tile[cy as usize * NAV_W + cx as usize]) {
                    return true;
                }
            }
        }
        false
    }

    /// Push a circle out of blocking cells. Returns the corrected position and
    /// the index of a cell it collided with (if any).
    /// Push a circle at `p` out of blocking tiles. `prev` is where it was
    /// last step: a center that ends up inside a tile leaves through the side
    /// it came in from, never the far side (which let crowds shove troops
    /// straight through a sandbag line).
    pub fn collide(&self, prev: Vec2, mut p: Vec2, r: f32) -> (Vec2, Option<usize>) {
        let mut hit = None;
        let (cx, cy) = Self::cell_of(p);
        for yy in (cy - 1)..=(cy + 1) {
            for xx in (cx - 1)..=(cx + 1) {
                if !Self::in_bounds(xx, yy) {
                    continue;
                }
                let idx = yy as usize * NAV_W + xx as usize;
                if !blocks_move(self.tile[idx]) {
                    continue;
                }
                let mn = Vec2::new(xx as f32 * CELL, yy as f32 * CELL);
                let mx = mn + Vec2::splat(CELL);
                let closest = p.clamp(mn, mx);
                let d = p - closest;
                let d2 = d.length_squared();
                if d2 < r * r {
                    hit = Some(idx);
                    if d2 > 1e-8 {
                        let l = d2.sqrt();
                        p = closest + d / l * r;
                    } else {
                        // Center is inside the cell: exit through the face on
                        // the side we came from (nearest face if we were
                        // already inside, e.g. a wall built on top of us).
                        let mut left = p.x - mn.x;
                        let mut right = mx.x - p.x;
                        let mut top = p.y - mn.y;
                        let mut bottom = mx.y - p.y;
                        let out = Vec2::new((mn.x - prev.x).max(prev.x - mx.x), (mn.y - prev.y).max(prev.y - mx.y));
                        if out.x > 0.0 || out.y > 0.0 {
                            let big = f32::MAX;
                            if out.x >= out.y {
                                top = big;
                                bottom = big;
                                if prev.x < mn.x { right = big } else { left = big }
                            } else {
                                left = big;
                                right = big;
                                if prev.y < mn.y { bottom = big } else { top = big }
                            }
                        }
                        let m = left.min(right).min(top).min(bottom);
                        if m == left {
                            p.x = mn.x - r;
                        } else if m == right {
                            p.x = mx.x + r;
                        } else if m == top {
                            p.y = mn.y - r;
                        } else {
                            p.y = mx.y + r;
                        }
                    }
                }
            }
        }
        p = p.clamp(Vec2::splat(r), Vec2::splat(MAP_SIZE - r));
        (p, hit)
    }
}
