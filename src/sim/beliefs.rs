//! What each side knows of the ground. The lay of the land is on every map,
//! but walls, sandbags, half walls and wire a side hasn't laid eyes on aren't
//! on its own: it plans its routes as if they weren't there until one of its
//! troops sees them (sight goes past sandbags, wire and half walls, not walls
//! or trees). A side knows its own ground around its flags and where its
//! troops stood when the battle began. Whatever any of its troops sees, the
//! whole side knows of at once. Anything built or knocked down is news again
//! to everyone who didn't see it happen.

use super::*;

/// Anyone sees walls this far off, with nothing in between that blocks sight, m.
pub const SIGHT: f32 = 120.0;
/// Coarse cells each way that count as within sight of a troop in one.
pub(super) const SIGHT_CELLS: usize = (SIGHT / (CELL * COARSE as f32)) as usize + 1;
/// Anyone this close to a troop is certainly in a cell that counts as within
/// its sight, however far each has gone since it was worked out (up to 8 m).
pub const SURE_SIGHT: f32 = SIGHT_CELLS as f32 * CELL * COARSE as f32 - 8.0;
/// Each side knows its own ground this far around its flags, and this far
/// around where its troops stand when the battle starts, m.
const HOME: f32 = 120.0;
const SET_UP: f32 = 30.0;
/// Steps between looks around.
const LOOK_EVERY: u64 = 12;
/// How many of a side's troops near a wall it checks for a clear view, nearest first.
const LOOKS: u32 = 4;

#[derive(Default)]
pub struct Beliefs {
    /// Per nav cell: sides that have seen what stands there now.
    pub seen: Vec<u8>,
    /// Per nav cell: sides with it on their list of things to look out for.
    listed: Vec<u8>,
    /// Per side: walls, sandbags and wire it hasn't seen yet (or that have
    /// gone since).
    unseen: [Vec<u32>; MAX_TEAMS],
    /// Sides it's kept for.
    teams: u8,
    /// Bumped whenever any side learns something or stops knowing it.
    pub version: u64,
}

/// What a side doesn't know of unless it sees it: walls, sandbags, half
/// walls and wire.
#[inline]
pub fn hidden(t: u8) -> bool {
    is_defense(t)
}

impl Beliefs {
    /// What `teams` (bit each) between them believe stands in cell `i`.
    #[inline]
    pub fn tile(&self, walls: &Walls, i: usize, teams: u8) -> u8 {
        let t = walls.tile[i];
        if hidden(t) && self.seen.get(i).is_some_and(|s| s & teams == 0) { 0 } else { t }
    }

    /// The same at `p`.
    #[inline]
    pub fn at(&self, walls: &Walls, p: Vec2, teams: u8) -> u8 {
        let (x, y) = Walls::cell_of(p);
        if walls.in_bounds(x, y) { self.tile(walls, y as usize * walls.w + x as usize, teams) } else { 0 }
    }

    /// Cells side `t` has yet to see what stands in, and some it has seen
    /// meanwhile or that are empty now.
    pub fn unseen(&self, t: usize) -> &[u32] {
        &self.unseen[t]
    }

    /// Put cell `i` on the lists of `teams` to look out for.
    fn list(&mut self, i: usize, teams: u8) {
        let new = teams & !self.listed[i];
        self.listed[i] |= new;
        for t in (0..MAX_TEAMS).filter(|t| new & (1 << t) != 0) {
            self.unseen[t].push(i as u32);
        }
    }
}

/// Can someone at `eye` see what stands in cell `i`? What sight goes past,
/// if nothing in between blocks it; a wall, if any of its faces is in view:
/// the open ground in front of it is, from in front.
fn in_view(walls: &Walls, eye: Vec2, i: usize) -> bool {
    let p = cell_center(i, walls.w);
    if !blocks_los(walls.tile[i]) {
        return walls.los(eye, p);
    }
    let (x, y) = ((i % walls.w) as i32, (i / walls.w) as i32);
    [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().any(|(dx, dy)| {
        let front = Vec2::new(dx as f32, dy as f32);
        walls.in_bounds(x + dx, y + dy)
            && !blocks_los(walls.get(x + dx, y + dy))
            && front.dot(eye - p) > 0.0
            && walls.los(eye, p + front * CELL)
    })
}

impl World {
    /// Every step: what changed is news again; every so often, each side
    /// looks around.
    pub(super) fn know_ground(&mut self) {
        let n = self.walls.tile.len();
        if self.tick == 1 || self.walls.remade || self.beliefs.seen.len() != n {
            self.walls.remade = false;
            self.walls.changed.clear();
            let version = self.beliefs.version + 1;
            self.beliefs = Beliefs { seen: vec![0; n], listed: vec![0; n], version, ..Default::default() };
        } else if !self.walls.changed.is_empty() {
            let b = &mut self.beliefs;
            let teams = b.teams;
            let mut changed = std::mem::take(&mut self.walls.changed);
            for &k in &changed {
                let i = k as usize;
                if b.seen[i] != 0 {
                    b.seen[i] = 0;
                    b.version += 1;
                }
                if hidden(self.walls.tile[i]) {
                    b.list(i, teams);
                }
            }
            changed.clear();
            self.walls.changed = changed;
        }
        // Sides new to the battle start out knowing their own ground.
        let new = self.present & !self.beliefs.teams;
        if new != 0 {
            self.settle_in(new);
        }
        if self.tick % LOOK_EVERY == 0 {
            self.look_out();
        }
    }

    /// `teams` join the battle: what they know of the ground from the start.
    fn settle_in(&mut self, teams: u8) {
        let flags: Vec<(Vec2, u8)> = self.flags.iter().map(|&f| (self.units[f as usize].pos, self.units[f as usize].team)).collect();
        let (walls, tgrid, units) = (&self.walls, &self.tgrid, &self.units);
        // Per cell with something hidden in it: which of them know of it.
        let known: Vec<(u32, u8)> = walls
            .tile
            .par_iter()
            .enumerate()
            .with_min_len(4096)
            .filter(|(_, &t)| hidden(t))
            .map(|(i, _)| {
                let p = cell_center(i, walls.w);
                let mut k = 0u8;
                for t in (0..MAX_TEAMS).filter(|t| teams & (1 << t) != 0) {
                    let home = flags.iter().any(|&(f, ft)| ft as usize == t && f.distance_squared(p) < HOME * HOME);
                    if home || tgrid.nearest(units, p, SET_UP, 1 << t, false, |_, _| true).0 != NONE {
                        k |= 1 << t;
                    }
                }
                (i as u32, k)
            })
            .collect();
        let b = &mut self.beliefs;
        for (i, k) in known {
            b.seen[i as usize] |= k;
            b.list(i as usize, teams & !k);
        }
        b.teams |= teams;
        b.version += 1;
    }

    /// Each side looks around for walls and such it hasn't seen yet.
    fn look_out(&mut self) {
        let (walls, tgrid, units, brain) = (&self.walls, &self.tgrid, &self.units, &self.brain);
        let Beliefs { seen, listed, unseen, teams, version } = &mut self.beliefs;
        for t in 0..MAX_TEAMS {
            let bit = 1u8 << t;
            if *teams & self.present & bit == 0 || unseen[t].is_empty() {
                continue;
            }
            // 0: still unseen; 1: off the list (gone, or known already);
            // 2: seen just now.
            let verdicts: Vec<u8> = unseen[t]
                .par_iter()
                .with_min_len(128)
                .map(|&k| {
                    let i = k as usize;
                    if !hidden(walls.tile[i]) || seen[i] & bit != 0 {
                        return 1;
                    }
                    let p = cell_center(i, walls.w);
                    if !brain.within_sight(p, t as u8) {
                        return 0;
                    }
                    let mut looks = 0;
                    let (j, _) = tgrid.best_by(
                        units,
                        p,
                        SIGHT,
                        bit,
                        false,
                        |_, d2| d2,
                        |j, _| {
                            if looks >= LOOKS {
                                return Verdict::GiveUp;
                            }
                            looks += 1;
                            in_view(walls, units[j as usize].pos, i).into()
                        },
                    );
                    if j != NONE { 2 } else { 0 }
                })
                .collect();
            let mut k = 0;
            unseen[t].retain(|&c| {
                let v = verdicts[k];
                k += 1;
                if v == 2 {
                    seen[c as usize] |= bit;
                    *version += 1;
                }
                if v != 0 {
                    listed[c as usize] &= !bit;
                }
                v == 0
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Tile;

    fn run(w: &mut World, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            w.step(1.0 / 60.0);
        }
    }

    /// A walled box at `at`, `r` m each way, with a gap on the west.
    fn walled(w: &mut World, at: Vec2, r: f32) {
        let (a, b, c, d) = (at + Vec2::new(-r, -r), at + Vec2::new(r, -r), at + Vec2::new(r, r), at + Vec2::new(-r, r));
        w.walls.paint_line(a, b, 1.0, Tile::Wall);
        w.walls.paint_line(b, c, 1.0, Tile::Wall);
        w.walls.paint_line(c, d, 1.0, Tile::Wall);
        w.walls.paint_line(d, at + Vec2::new(-r, 4.0), 1.0, Tile::Wall);
        w.walls.paint_line(a, at + Vec2::new(-r, -4.0), 1.0, Tile::Wall);
    }

    fn cell(w: &World, p: Vec2) -> usize {
        let (x, y) = Walls::cell_of(p);
        y as usize * w.walls.w + x as usize
    }

    #[test]
    fn a_side_knows_only_the_walls_it_has_seen() {
        let mut w = World::new();
        let fort = Vec2::new(700.0, 500.0);
        walled(&mut w, fort, 40.0);
        // A wall deep inside, out of sight from outside.
        w.walls.paint_line(fort + Vec2::new(10.0, -20.0), fort + Vec2::new(10.0, 20.0), 1.0, Tile::Wall);
        w.spawn(Kind::Flag, 1, fort + Vec2::new(25.0, 0.0), -Vec2::X);
        w.spawn(Kind::Infantry, 1, fort + Vec2::new(25.0, 5.0), -Vec2::X);
        w.spawn(Kind::Infantry, 0, Vec2::new(200.0, 500.0), Vec2::X);
        for u in &mut w.units {
            u.cooldown = 1e9;
        }
        run(&mut w, 0.5);
        // (Walls two cells thick: the face toward the attackers.)
        let (outer, inner) = (cell(&w, fort + Vec2::new(-41.0, 20.0)), cell(&w, fort + Vec2::new(9.0, 0.0)));
        // The defenders know their fort; the attackers, nothing of it yet.
        assert!(w.beliefs.seen[inner] & 0b10 != 0 && w.beliefs.seen[outer] & 0b10 != 0);
        assert!(w.beliefs.seen[outer] & 1 == 0 && w.beliefs.seen[inner] & 1 == 0);
        assert_eq!(w.beliefs.tile(&w.walls, outer, 1), 0);
        // Closer, the outer wall comes into sight, not what's behind it.
        w.units.iter_mut().filter(|u| u.team == 0).for_each(|u| u.pos = fort + Vec2::new(-110.0, 20.0));
        run(&mut w, 0.5);
        assert!(w.beliefs.seen[outer] & 1 != 0, "outer wall not seen");
        assert!(w.beliefs.seen[inner] & 1 == 0, "saw through the wall");
        // Through the gap, it is.
        w.units.iter_mut().filter(|u| u.team == 0).for_each(|u| u.pos = fort + Vec2::new(-44.0, 0.0));
        run(&mut w, 0.5);
        assert!(w.beliefs.seen[inner] & 1 != 0, "inner wall not seen through the gap");
    }

    #[test]
    fn what_is_knocked_down_or_put_up_is_news_again() {
        let mut w = World::new();
        w.walls.paint_line(Vec2::new(300.0, 480.0), Vec2::new(300.0, 520.0), 1.0, Tile::Wall);
        w.spawn(Kind::Infantry, 0, Vec2::new(290.0, 500.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        for u in &mut w.units {
            u.cooldown = 1e9;
        }
        run(&mut w, 0.5);
        let c = cell(&w, Vec2::new(300.0, 500.0));
        assert!(w.beliefs.seen[c] & 1 != 0);
        // Far off, a wall goes up that nobody sees.
        let far = cell(&w, Vec2::new(900.0, 300.0));
        w.walls.build(far, Tile::Sandbag);
        run(&mut w, 0.5);
        assert_eq!(w.beliefs.seen[far], 0);
        assert_eq!(w.beliefs.tile(&w.walls, far, 1), 0);
    }

    #[test]
    fn armies_head_through_unseen_walls_and_go_around_once_they_see_them() {
        let mut w = World::new();
        // A long wall across the way, open only at its far ends, too far off to see.
        w.walls.paint_line(Vec2::new(600.0, 300.0), Vec2::new(600.0, 700.0), 1.0, Tile::Wall);
        w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 500.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(800.0, 500.0), -Vec2::X);
        for u in &mut w.units {
            u.cooldown = 1e9;
        }
        run(&mut w, 1.0);
        // Straight on: it doesn't know about the wall.
        let d = w.flow.dir(0, Vec2::new(320.0, 500.0), &w.walls).unwrap();
        assert!(d.x > 0.95, "heads {d}");
        let before = w.flow.dist_at(0, Vec2::new(500.0, 500.0));
        let wall = cell(&w, Vec2::new(599.0, 500.0));
        assert_eq!(w.beliefs.seen[wall] & 1, 0);
        // Close enough, it comes into sight, and the way goes around it.
        w.units[0].pos = Vec2::new(500.0, 500.0);
        run(&mut w, 1.5);
        assert!(w.beliefs.seen[wall] & 1 != 0);
        let after = w.flow.dist_at(0, Vec2::new(500.0, 500.0));
        // (Around the part of it in sight: the rest it doesn't know of yet.)
        assert!(after > before + 40, "{before} -> {after}");
        let d = w.flow.dir(0, Vec2::new(585.0, 525.0), &w.walls).unwrap();
        assert!(d.y > 0.7, "still heads {d}");
    }
}
