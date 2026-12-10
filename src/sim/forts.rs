//! Ready-made forts, drawn as text blueprints in `src/forts/`, one character
//! per cell:
//!
//! `#` wall, `H` half wall, `s` sandbags, `w` barbed wire, `.` bare ground,
//! `M` MG nest, `O` mortar nest, `F` the flag (the middle of the fort), and a
//! space for ground that is left as it is.

use super::kinds::Kind;
use super::walls::{Tile, Walls};
use super::world::World;
use super::{CELL, NAV_W};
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
}

pub struct Plan {
    /// Cells the fort covers and what goes there, relative to the flag.
    pub cells: Vec<(IVec2, Tile)>,
    pub units: Vec<(IVec2, Kind)>,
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

    /// The cells it covers with the flag at `at`, shifted to fit on the map,
    /// and the cell the flag ends up in.
    fn lay(self, at: Vec2, gate: Gate) -> (IVec2, impl Iterator<Item = (IVec2, Tile)>) {
        let plan = self.plan();
        let (mut lo, mut hi) = (IVec2::ZERO, IVec2::ZERO);
        for (c, _) in &plan.cells {
            let c = gate.turn(*c);
            (lo, hi) = (lo.min(c), hi.max(c));
        }
        let (x, y) = Walls::cell_of(at);
        let mid = IVec2::new(x, y).clamp(-lo, IVec2::splat(NAV_W as i32 - 1) - hi);
        (mid, plan.cells.iter().map(move |(c, t)| (mid + gate.turn(*c), *t)))
    }

    /// Everything solid, as squares (lowest corner) to preview it with.
    pub fn outline(self, at: Vec2, gate: Gate) -> impl Iterator<Item = (Vec2, Tile)> {
        self.lay(at, gate).1.filter(|(_, t)| *t != Tile::Empty).map(|(c, t)| (c.as_vec2() * CELL, t))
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
    let mut plan = Plan { cells: Vec::new(), units: Vec::new() };
    cells(&mut |c, ch| {
        let c = c - mid;
        plan.cells.push((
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
            'F' => plan.units.push((c, Kind::Flag)),
            'M' => plan.units.push((c, Kind::MgNest)),
            'O' => plan.units.push((c, Kind::MortarNest)),
            _ => {}
        }
    });
    plan
}

impl World {
    /// Put up a fort for `team` with its flag at `at`. Troops on the ground it
    /// covers stay; nests, barracks and flags make way for its own.
    pub fn place_fort(&mut self, fort: Fort, gate: Gate, team: u8, at: Vec2) {
        let (mid, cells) = fort.lay(at, gate);
        let mut ground = vec![false; NAV_W * NAV_W];
        for (c, t) in cells {
            ground[c.y as usize * NAV_W + c.x as usize] = true;
            self.walls.set_cell(c.x, c.y, t);
        }
        self.remove_units(|u| {
            let (x, y) = Walls::cell_of(u.pos);
            u.kind.is_static() && Walls::in_bounds(x, y) && ground[y as usize * NAV_W + x as usize]
        });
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
                    assert_eq!(fort.outline(at, gate).count(), solid);
                }
            }
        }
    }

    #[test]
    fn the_only_way_to_the_flag_is_the_gate() {
        for (fort, walk) in [(Fort::Simple, 60.0), (Fort::Advanced, 220.0)] {
            for block_gate in [false, true] {
                let mut w = World::new();
                let m = Vec2::splat(513.0);
                w.place_fort(fort, Gate::Down, 0, m);
                if block_gate {
                    let y = if fort == Fort::Simple { m.y + 24.0 } else { m.y + 51.0 };
                    w.walls.paint_line(Vec2::new(m.x - 30.0, y), Vec2::new(m.x + 30.0, y), 1.0, Tile::Wall);
                }
                w.remove_units(|u| u.kind != Kind::Flag);
                w.spawn(Kind::Tank, 1, m + Vec2::new(0.0, 100.0), -Vec2::Y);
                w.step(1.0 / 60.0);
                let d = w.flow.dist_at(1, m + Vec2::new(0.0, 80.0));
                if block_gate {
                    assert_eq!(d, crate::sim::flow::UNREACHABLE, "{fort:?}");
                } else {
                    assert!(d as f32 > 80.0 + walk - 80.0 && d < 1000, "{fort:?}: {d}");
                }
            }
        }
    }

    #[test]
    fn the_advanced_fort_holds_against_more_than_twice_its_garrison() {
        let mut w = World::new();
        crate::scenarios::fort_test(&mut w, Fort::Advanced);
        // Half of the attackers: about 600.
        let mut n = 0;
        let keep: Vec<bool> = w.units.iter().map(|u| u.team == 0 || { n += 1; n % 2 == 0 }).collect();
        let mut k = 0;
        w.units.retain(|_| { k += 1; keep[k - 1] });
        w.recount();
        let (garrison, army) = (w.team_total(0), w.team_total(1));
        assert!(army > garrison * 2, "{army} against {garrison}");
        for _ in 0..240 * 60 {
            w.step(1.0 / 60.0);
        }
        assert!(w.flags().all(|f| f.team == 0));
        assert!(w.team_total(1) < army / 4, "{} of {army} attackers left", w.team_total(1));
    }
}
