//! What stands on the ground, on a coarse cell grid: defenses (walls, sandbags
//! and barbed wire) and terrain (water, trees, bridges).

use super::{CELL, NAV_W};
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
    /// Deep water: nobody gets across, but it can be seen and shot over.
    Water = 5,
    /// Blocks movement and sight like a wall, and falls to shells and tanks.
    Tree = 6,
    /// Over water. Bridges run east-west (H) or north-south (V).
    BridgeH = 7,
    BridgeV = 8,
    /// Shallow water: troops and vehicles wade across, slowly.
    Ford = 9,
    /// Outside the battlefield.
    Edge = 10,
}

impl Tile {
    pub fn from_u8(v: u8) -> Tile {
        match v {
            1 => Tile::Wall,
            2 => Tile::Sandbag,
            3 => Tile::Wire,
            4 => Tile::HalfWall,
            5 => Tile::Water,
            6 => Tile::Tree,
            7 => Tile::BridgeH,
            8 => Tile::BridgeV,
            9 => Tile::Ford,
            10 => Tile::Edge,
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
            Tile::Tree => 700.0,
            // Nothing can damage them; full health for anything that asks.
            Tile::Water | Tile::BridgeH | Tile::BridgeV | Tile::Ford | Tile::Edge => 1.0,
        }
    }
    /// Share of a stray bullet's damage a tile takes. Masonry shrugs off
    /// small arms: it takes thousands of rounds (or a few shells) to bring down.
    pub fn bullet_mult(self) -> f32 {
        match self {
            Tile::Wall | Tile::HalfWall => 0.08,
            Tile::Tree => 0.15,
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
            Tile::Water => "Water",
            Tile::Tree => "Trees",
            Tile::BridgeH | Tile::BridgeV => "Bridge",
            Tile::Ford => "Ford",
            Tile::Edge => "Off limits",
        }
    }
}

#[inline]
pub fn blocks_move(t: u8) -> bool {
    matches!(t, 1 | 2 | 4 | 5 | 6 | 10)
}
/// Stops bullets and gives cover: defenses that block the way, and trees.
#[inline]
pub fn is_solid(t: u8) -> bool {
    matches!(t, 1 | 2 | 4 | 6)
}
/// What players build and engineers keep up: walls, sandbags, wire.
#[inline]
pub fn is_defense(t: u8) -> bool {
    matches!(t, 1..=4)
}
/// Part of the lay of the land, which the terrain editor makes.
#[inline]
pub fn is_terrain(t: u8) -> bool {
    t >= 5
}
/// Can be shot, blown up or driven down.
#[inline]
pub fn destructible(t: u8) -> bool {
    matches!(t, 1..=4 | 6)
}
/// How fast troops go through it, compared with open ground.
#[inline]
pub fn pace(t: u8) -> f32 {
    match t {
        3 => 0.35,
        9 => 0.5,
        _ => 1.0,
    }
}
/// Low cover that can be fired over: sandbags and half walls.
#[inline]
pub fn is_low_cover(t: u8) -> bool {
    t == 2 || t == 4
}
#[inline]
pub fn blocks_los(t: u8) -> bool {
    t == 1 || t == 6
}

#[derive(Clone)]
pub struct Walls {
    /// Cells along a side of the map.
    pub w: usize,
    pub tile: Vec<u8>,
    pub hp: Vec<f32>,
    /// What stood in each cell before it was brought down, for engineers to
    /// put back up.
    pub fell: Vec<u8>,
    /// Bumped whenever the layout changes (render upload + flow invalidation).
    pub version: u64,
    /// Bumped when only hit points change (damage / repair shading).
    pub hp_version: u64,
    /// Cells whose tile changed since the battle last looked (see
    /// `World::know_ground`), unless `remade`: so much changed that it's
    /// simpler to start over.
    pub changed: Vec<u32>,
    pub remade: bool,
}

/// Past this many changes at once, the walls count as remade.
const MANY_CHANGES: usize = 50_000;

impl Default for Walls {
    fn default() -> Self {
        Self::new()
    }
}

impl Walls {
    pub fn new() -> Self {
        Self::sized(NAV_W)
    }

    /// An empty map `w` cells on a side.
    pub fn sized(w: usize) -> Self {
        Self { w, tile: vec![0; w * w], hp: vec![0.0; w * w], fell: vec![0; w * w], version: 1, hp_version: 0, changed: Vec::new(), remade: true }
    }

    /// Side of the map, m.
    #[inline]
    pub fn size(&self) -> f32 {
        self.w as f32 * CELL
    }

    pub fn clear(&mut self) {
        self.tile.fill(0);
        self.hp.fill(0.0);
        self.fell.fill(0);
        self.version += 1;
        self.remake();
    }

    /// Everything counts as changed.
    pub fn remake(&mut self) {
        self.remade = true;
        self.changed.clear();
    }

    /// Cell `i` has something else standing on it now.
    #[inline]
    fn note(&mut self, i: usize) {
        if !self.remade {
            self.changed.push(i as u32);
            if self.changed.len() > MANY_CHANGES {
                self.remake();
            }
        }
    }


    /// Replace the terrain with `tiles` (`Empty` where there is none), leaving
    /// defenses that stand on open ground. A map of another size starts empty.
    pub fn set_terrain(&mut self, tiles: &[u8]) {
        let w = (tiles.len() as f64).sqrt() as usize;
        if w != self.w {
            let v = self.version;
            *self = Self::sized(w);
            self.version = v + 1;
        }
        for (i, &t) in tiles.iter().enumerate() {
            let now = self.tile[i];
            if t != 0 {
                self.set_index(i, Tile::from_u8(t));
            } else if is_terrain(now) {
                self.set_index(i, Tile::Empty);
            }
        }
        self.remake();
    }

    fn set_index(&mut self, i: usize, t: Tile) {
        self.set_cell((i % self.w) as i32, (i / self.w) as i32, t);
    }

    #[inline]
    pub fn cell_of(p: Vec2) -> (i32, i32) {
        ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
    }

    #[inline]
    pub fn in_bounds(&self, cx: i32, cy: i32) -> bool {
        cx >= 0 && cy >= 0 && (cx as usize) < self.w && (cy as usize) < self.w
    }

    #[inline]
    pub fn get(&self, cx: i32, cy: i32) -> u8 {
        if self.in_bounds(cx, cy) {
            self.tile[cy as usize * self.w + cx as usize]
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
        if !self.in_bounds(cx, cy) {
            return;
        }
        let i = cy as usize * self.w + cx as usize;
        self.fell[i] = 0;
        if self.tile[i] != t as u8 {
            self.note(i);
        }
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
        let last = self.w as i32 - 1;
        for cy in y0.max(0)..=y1.min(last) {
            for cx in x0.max(0)..=x1.min(last) {
                let c = Vec2::new((cx as f32 + 0.5) * CELL, (cy as f32 + 0.5) * CELL);
                let under = self.tile[cy as usize * self.w + cx as usize];
                if c.distance_squared(center) <= r * r && (under == 0 || is_defense(under) || under == 6) {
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
        if !destructible(self.tile[idx]) {
            return false;
        }
        self.hp[idx] -= amount;
        self.hp_version += 1;
        if self.hp[idx] <= 0.0 {
            // Engineers put defenses back up, not trees.
            self.fell[idx] = if is_defense(self.tile[idx]) { self.tile[idx] } else { 0 };
            self.tile[idx] = 0;
            self.hp[idx] = 0.0;
            self.version += 1;
            self.note(idx);
            return true;
        }
        false
    }

    /// Engineers: restore hit points of an existing defense.
    pub fn repair(&mut self, idx: usize, amount: f32) {
        let t = Tile::from_u8(self.tile[idx]);
        if is_defense(t as u8) && self.hp[idx] < t.max_hp() {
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
            self.note(idx);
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
            if self.in_bounds(cx, cy) {
                let t = self.tile[cy as usize * self.w + cx as usize];
                if is_solid(t) {
                    return Some(cy as usize * self.w + cx as usize);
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
                if self.in_bounds(cx, cy) && is_low_cover(self.tile[cy as usize * self.w + cx as usize]) {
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
                if !self.in_bounds(xx, yy) {
                    continue;
                }
                let idx = yy as usize * self.w + xx as usize;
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
        p = p.clamp(Vec2::splat(r), Vec2::splat(self.size() - r));
        (p, hit)
    }
}
