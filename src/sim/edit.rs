//! The Edit tool: troops already on the field, changed as if they were being
//! placed for the first time.

use super::*;

/// One thing to change about every troop in the selection.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    Team(u8),
    Kind(Kind),
    Intel(bool),
    Defend(bool),
    Realistic(bool),
    /// Barracks: troops a second, and the most alive at once.
    Rate(f32),
    Cap(u32),
    /// Troop carriers: how many they carry.
    Load(u32),
}

impl Change {
    /// The same kind of change, whatever it changes to.
    pub fn same_sort(self, other: Change) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

impl World {
    /// Select the troops in the box from `a` to `b`, and the mines.
    pub fn select_rect(&mut self, a: Vec2, b: Vec2) -> usize {
        let (mn, mx) = (a.min(b), a.max(b));
        let inside = |p: Vec2| p.cmpge(mn).all() && p.cmple(mx).all();
        self.selected = (0..self.units.len() as u32).filter(|&i| inside(self.units[i as usize].pos)).collect();
        self.selected_mines = self.mines.iter().map(|m| m.pos).filter(|&p| inside(p)).collect();
        self.selected.len() + self.selected_mines.len()
    }

    /// The troops selected that are still there.
    pub fn selection(&self) -> impl Iterator<Item = &Unit> {
        self.selected.iter().filter_map(|&i| self.units.get(i as usize))
    }

    /// Change every troop selected (and for a team, the mines); returns how many changed.
    pub fn edit(&mut self, change: Change) -> usize {
        let sel: Vec<usize> = self.selected.iter().map(|&i| i as usize).filter(|&i| i < self.units.len()).collect();
        let mut n = 0;
        match change {
            Change::Team(team) => {
                for m in self.mines.iter_mut().filter(|m| m.team != team && self.selected_mines.contains(&m.pos)) {
                    m.team = team;
                    n += 1;
                }
                n += self.convert(&sel, team);
            }
            Change::Kind(kind) => {
                for &i in &sel {
                    let u = self.units[i];
                    if u.kind == kind {
                        continue;
                    }
                    // Made afresh where it stands, keeping its side and orders.
                    let fresh = self.make_unit(kind, u.team, u.pos, u.dir);
                    self.units[i] = Unit {
                        omni: kind == Kind::Flag || (u.omni && kind != Kind::Scout) || (u.kind == Kind::Scout && self.place_intel),
                        defend: u.defend,
                        last_seen: u.last_seen && kind == Kind::Scout,
                        ..fresh
                    };
                    n += 1;
                }
            }
            Change::Intel(on) => {
                for &i in &sel {
                    let u = &mut self.units[i];
                    if !matches!(u.kind, Kind::Scout | Kind::Flag | Kind::Carrier | Kind::Barracks) && u.omni != on {
                        u.omni = on;
                        if !on {
                            u.intel = 0;
                        }
                        n += 1;
                    }
                }
            }
            Change::Defend(on) => {
                for &i in &sel {
                    let u = &mut self.units[i];
                    if !u.kind.is_static() && u.kind != Kind::Carrier && u.defend != on {
                        u.defend = on;
                        u.flag = NONE;
                        n += 1;
                    }
                }
            }
            Change::Realistic(on) => {
                for &i in &sel {
                    let u = &mut self.units[i];
                    if u.kind == Kind::Scout && u.last_seen != on {
                        u.last_seen = on;
                        n += 1;
                    }
                }
            }
            Change::Rate(rate) => {
                for &i in &sel {
                    let u = &mut self.units[i];
                    if u.kind == Kind::Barracks && u.rate != rate {
                        (u.rate, u.special) = (rate, 0.0);
                        n += 1;
                    }
                }
            }
            Change::Cap(cap) | Change::Load(cap) => {
                let kind = if matches!(change, Change::Cap(_)) { Kind::Barracks } else { Kind::Carrier };
                let cap = if kind == Kind::Carrier { cap.min(super::HOLDS) } else { cap };
                for &i in &sel {
                    let u = &mut self.units[i];
                    if u.kind == kind && u.cap != cap {
                        u.cap = cap;
                        n += 1;
                    }
                }
            }
        }
        if n > 0 {
            self.rev += 1;
            self.recount();
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let mut w = World::new();
        for k in 0..10 {
            w.spawn(Kind::Infantry, 0, Vec2::new(100.0 + k as f32 * 2.0, 100.0), Vec2::X);
        }
        w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.place_mine(Vec2::new(105.0, 104.0), 0);
        w
    }

    #[test]
    fn a_box_selects_whats_in_it_and_edits_change_only_that() {
        let mut w = world();
        assert_eq!(w.select_rect(Vec2::new(95.0, 95.0), Vec2::new(125.0, 110.0)), 11);
        assert_eq!(w.edit(Change::Team(2)), 11);
        assert_eq!(w.units.iter().filter(|u| u.team == 2).count(), 10);
        assert_eq!((w.units[10].team, w.mines[0].team), (0, 2));
        assert_eq!(w.edit(Change::Kind(Kind::Heavy)), 10);
        assert!(w.selection().all(|u| u.kind == Kind::Heavy && u.team == 2 && u.hp == Kind::Heavy.stats().hp));
        assert_eq!(w.counts[2][Kind::Heavy as usize], 10);
        assert_eq!(w.edit(Change::Intel(false)), 10);
        assert!(w.selection().all(|u| !u.omni));
        assert_eq!(w.edit(Change::Defend(true)), 10);
        // Nothing to change: nothing changes.
        assert_eq!(w.edit(Change::Defend(true)), 0);
        assert_eq!(w.edit(Change::Realistic(true)), 0);
    }

    #[test]
    fn made_into_buildings_and_scouts_they_get_what_those_have() {
        let mut w = world();
        w.select_rect(Vec2::new(95.0, 95.0), Vec2::new(103.0, 110.0));
        assert_eq!(w.selected.len(), 2);
        w.edit(Change::Kind(Kind::Scout));
        w.edit(Change::Realistic(true));
        assert!(w.selection().all(|u| u.kind == Kind::Scout && u.last_seen && !u.omni));
        w.edit(Change::Kind(Kind::Barracks));
        assert!(w.selection().all(|u| u.kind == Kind::Barracks && !u.last_seen && u.garrison == EMPTY_GARRISON));
        w.edit(Change::Rate(3.0));
        w.edit(Change::Cap(5));
        assert!(w.selection().all(|u| (u.rate, u.cap) == (3.0, 5)));
        assert_eq!(w.barracks.len(), 2);
        w.edit(Change::Kind(Kind::Carrier));
        w.edit(Change::Load(4));
        assert!(w.selection().all(|u| u.cap == 4) && w.barracks.is_empty() && w.carriers.len() == 2);
    }

    #[test]
    fn the_selection_follows_troops_as_others_die() {
        let mut w = world();
        w.select_rect(Vec2::new(113.0, 95.0), Vec2::new(125.0, 110.0));
        let picked: Vec<Vec2> = w.selection().map(|u| u.pos).collect();
        assert_eq!(picked.len(), 3);
        w.units[0].hp = 0.0;
        w.units[1].hp = 0.0;
        w.step(1.0 / 60.0);
        assert_eq!(w.selection().count(), 3);
        assert!(w.selection().all(|u| u.pos.x >= 113.0));
    }
}
