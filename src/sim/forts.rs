//! Ready-made forts, drawn as text blueprints in `src/forts/`, one character
//! per cell:
//!
//! `#` wall, `H` half wall, `s` sandbags, `w` barbed wire, `.` bare ground,
//! `M` MG nest, `O` mortar nest, `F` the flag (the middle of the fort), and a
//! space for ground that is left as it is.

use super::kinds::Kind;
use super::walls::{Tile, Walls};
use super::world::World;
use super::CELL;
use glam::{IVec2, Vec2};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fort {
    Simple,
    Advanced,
}

/// Which way the gate looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gate {
    Up,
    Right,
    Down,
    Left,
}

impl Gate {
    /// Blueprints have their gate at the bottom.
    fn turn(self, p: IVec2) -> IVec2 {
        match self {
            Gate::Down => p,
            Gate::Left => IVec2::new(-p.y, p.x),
            Gate::Up => -p,
            Gate::Right => IVec2::new(p.y, -p.x),
        }
    }

    fn turn_back(self, p: IVec2) -> IVec2 {
        match self {
            Gate::Left => Gate::Right.turn(p),
            Gate::Right => Gate::Left.turn(p),
            _ => self.turn(p),
        }
    }
}

pub struct Plan {
    /// Cells the fort covers and what goes there, relative to the flag.
    pub cells: Vec<(IVec2, Tile)>,
    pub units: Vec<(IVec2, Kind)>,
    /// The solid cells joined into rectangles (lowest and highest cell).
    blocks: Vec<(IVec2, IVec2, Tile)>,
    /// Lowest and highest cell of all.
    lo: IVec2,
    hi: IVec2,
    /// Is this cell part of the fort? Row by row from `lo`.
    ground: Vec<bool>,
}

impl Plan {
    fn covers(&self, c: IVec2) -> bool {
        let (d, w) = (c - self.lo, self.hi.x - self.lo.x + 1);
        c.cmpge(self.lo).all() && c.cmple(self.hi).all() && self.ground[(d.y * w + d.x) as usize]
    }
}

impl Fort {
    pub fn plan(self) -> &'static Plan {
        static PLANS: [OnceLock<Plan>; 2] = [const { OnceLock::new() }; 2];
        let text = match self {
            Fort::Simple => include_str!("../forts/simple.txt"),
            Fort::Advanced => include_str!("../forts/advanced.txt"),
        };
        PLANS[self as usize].get_or_init(|| parse(text))
    }

    /// The cell its flag goes in to have it at `at`, shifted so that all of
    /// the fort fits on the map.
    fn middle(self, at: Vec2, gate: Gate, w: usize) -> IVec2 {
        let plan = self.plan();
        let (a, b) = (gate.turn(plan.lo), gate.turn(plan.hi));
        let (x, y) = Walls::cell_of(at);
        IVec2::new(x, y).clamp(-a.min(b), IVec2::splat(w as i32 - 1) - a.max(b))
    }

    /// Everything solid, as rectangles (two corners) to preview it with.
    pub fn outline(self, at: Vec2, gate: Gate, w: usize) -> impl Iterator<Item = (Vec2, Vec2, Tile)> {
        let mid = self.middle(at, gate, w);
        self.plan().blocks.iter().map(move |(a, b, t)| {
            let (a, b) = (mid + gate.turn(*a), mid + gate.turn(*b));
            (a.min(b).as_vec2() * CELL, (a.max(b) + 1).as_vec2() * CELL, *t)
        })
    }
}

fn parse(text: &str) -> Plan {
    let cells = |f: &mut dyn FnMut(IVec2, char)| {
        for (y, line) in text.lines().enumerate() {
            for (x, ch) in line.chars().enumerate().filter(|(_, ch)| *ch != ' ') {
                f(IVec2::new(x as i32, y as i32), ch);
            }
        }
    };
    let mut mid = IVec2::ZERO;
    cells(&mut |c, ch| {
        if ch == 'F' {
            mid = c;
        }
    });
    let (mut tiles, mut units) = (Vec::new(), Vec::new());
    let (mut lo, mut hi) = (IVec2::ZERO, IVec2::ZERO);
    cells(&mut |c, ch| {
        let c = c - mid;
        (lo, hi) = (lo.min(c), hi.max(c));
        tiles.push((
            c,
            match ch {
                '#' => Tile::Wall,
                'H' => Tile::HalfWall,
                's' => Tile::Sandbag,
                'w' => Tile::Wire,
                _ => Tile::Empty,
            },
        ));
        match ch {
            'F' => units.push((c, Kind::Flag)),
            'M' => units.push((c, Kind::MgNest)),
            'O' => units.push((c, Kind::MortarNest)),
            _ => {}
        }
    });

    let w = hi.x - lo.x + 1;
    let at = |c: IVec2| ((c.y - lo.y) * w + c.x - lo.x) as usize;
    let size = at(hi) + 1;
    let mut ground = vec![false; size];
    let mut left = vec![Tile::Empty; size];
    for (c, t) in &tiles {
        ground[at(*c)] = true;
        left[at(*c)] = *t;
    }
    let mut blocks = Vec::new();
    for (a, t) in &tiles {
        if *t == Tile::Empty || left[at(*a)] != *t {
            continue;
        }
        let mut b = *a;
        while b.x < hi.x && left[at(b + IVec2::X)] == *t {
            b.x += 1;
        }
        while b.y < hi.y && (a.x..=b.x).all(|x| left[at(IVec2::new(x, b.y + 1))] == *t) {
            b.y += 1;
        }
        for y in a.y..=b.y {
            for x in a.x..=b.x {
                left[at(IVec2::new(x, y))] = Tile::Empty;
            }
        }
        blocks.push((*a, b, *t));
    }
    Plan { cells: tiles, units, blocks, lo, hi, ground }
}

impl World {
    /// Put up a fort for `team` with its flag at `at`. Troops on the ground it
    /// covers stay; nests, barracks and flags make way for its own.
    pub fn place_fort(&mut self, fort: Fort, gate: Gate, team: u8, at: Vec2) {
        let mid = fort.middle(at, gate, self.walls.w);
        for (c, t) in &fort.plan().cells {
            let c = mid + gate.turn(*c);
            self.walls.set_cell(c.x, c.y, *t);
        }
        let covered = |p| fort.plan().covers(gate.turn_back(IVec2::from(Walls::cell_of(p)) - mid));
        self.remove_units(|u| u.kind.is_static() && covered(u.pos));
        for (c, kind) in &fort.plan().units {
            let pos = ((mid + gate.turn(*c)).as_vec2() + 0.5) * CELL;
            let out = gate.turn(*c).as_vec2().normalize_or(Vec2::Y);
            self.spawn(*kind, team, pos, out);
        }
        self.rev += 1;
        self.recount();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Kind, MAP_SIZE};

    const GATES: [Gate; 4] = [Gate::Up, Gate::Right, Gate::Down, Gate::Left];

    #[test]
    fn forts_go_up_whole_whichever_way_they_face() {
        for fort in [Fort::Simple, Fort::Advanced] {
            for gate in GATES {
                for at in [Vec2::splat(513.0), Vec2::splat(3.0), Vec2::new(MAP_SIZE - 1.0, 500.0)] {
                    let mut w = World::new();
                    // Placed twice: the second replaces the first.
                    w.place_fort(fort, gate, 1, at);
                    w.place_fort(fort, gate, 2, at);
                    let plan = fort.plan();
                    assert_eq!(w.units.len(), plan.units.len());
                    assert!(w.units.iter().all(|u| u.team == 2));
                    assert_eq!(w.flags().count(), 1);
                    let solid = plan.cells.iter().filter(|(_, t)| *t != Tile::Empty).count();
                    assert_eq!(w.walls.tile.iter().filter(|t| **t != 0).count(), solid);
                    let drawn: f32 = fort.outline(at, gate, w.walls.w).map(|(a, b, _)| (b - a).element_product()).sum();
                    assert_eq!(drawn, solid as f32 * CELL * CELL);
                }
            }
        }
    }

    #[test]
    fn the_only_way_to_the_flag_is_the_gate() {
        for (fort, wall, walk) in [(Fort::Simple, 24.0, 80.0), (Fort::Advanced, 51.0, 240.0)] {
            for block_gate in [false, true] {
                let mut w = World::new();
                let m = Vec2::splat(513.0);
                w.place_fort(fort, Gate::Down, 0, m);
                if block_gate {
                    let y = m.y + wall;
                    w.walls.paint_line(Vec2::new(m.x - 36.0, y), Vec2::new(m.x + 36.0, y), 1.0, Tile::Wall);
                }
                w.remove_units(|u| u.kind != Kind::Flag);
                let start = m + Vec2::new(0.0, wall + 80.0);
                w.spawn(Kind::Tank, 1, start, -Vec2::Y);
                w.step(1.0 / 60.0);
                // As the side that built it knows it: from its flag to the tank.
                let flag = w.units.iter().find(|u| u.kind == Kind::Flag).unwrap().pos;
                let d = w.flow.dist_at(0, flag);
                if block_gate {
                    assert_eq!(d, crate::sim::flow::UNREACHABLE, "{fort:?}");
                } else {
                    assert!((walk..1000.0).contains(&(d as f32)), "{fort:?}: {d}");
                }
            }
        }
    }

    #[test]
    fn the_advanced_fort_holds_against_a_much_bigger_army() {
        let mut w = World::new();
        crate::scenarios::fort_test(&mut w, Fort::Advanced);
        // Three in ten of the attackers: about 365. (Attackers that keep their
        // spacing, take cover and fall back to rally take a fort that held
        // against 600 of the old ones.)
        let mut n = 0;
        let keep: Vec<bool> = w.units.iter().map(|u| u.team == 0 || { n += 1; n % 10 < 3 }).collect();
        let mut k = 0;
        w.units.retain(|_| { k += 1; keep[k - 1] });
        w.recount();
        let (garrison, army) = (w.team_total(0), w.team_total(1));
        assert!(army * 10 > garrison * 14, "{army} against {garrison}");
        for _ in 0..240 * 60 {
            w.step(1.0 / 60.0);
        }
        assert!(w.flags().all(|f| f.team == 0));
        assert!(w.team_total(1) < army / 4, "{} of {army} attackers left", w.team_total(1));
    }
}
