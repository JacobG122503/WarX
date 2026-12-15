//! Scouts placed with "Realistic" checked: they tell their army where they saw the
//! enemy, not where it is. The army goes there and looks for itself.

use super::*;

/// Sightings of the same enemy closer together than this are one, m.
const SAME_PLACE: f32 = 40.0;
/// One that moved further than this is news again, m.
const MOVED_ON: f32 = 20.0;
/// Troops this close have seen for themselves what's there, m.
const LOOKED: f32 = 12.0;
/// The most a team keeps track of.
const MOST: usize = 48;

/// Enemies a scout saw somewhere.
#[derive(Clone, Copy, Debug)]
pub struct Sighting {
    /// Whose scout saw them, and which enemy.
    pub team: u8,
    pub enemy: u8,
    pub pos: Vec2,
    /// The scout has told its army. Until then, `by` is the scout.
    pub told: bool,
    pub by: u16,
}

/// Has scout `n` seen something it hasn't told yet?
pub(super) fn untold_by(c: &Ctx, n: &Unit) -> bool {
    c.sightings.iter().any(|s| !s.told && s.team == n.team && s.by == n.seed)
}

impl World {
    /// Teams (bit each) with somewhere to go and look.
    pub(super) fn sighted(&self) -> u8 {
        self.sightings.iter().filter(|s| s.told).fold(0, |t, s| t | 1 << s.team)
    }

    /// Teams with a scout on its way back with news.
    pub(super) fn untold(&self) -> u8 {
        self.sightings.iter().filter(|s| !s.told).fold(0, |t, s| t | 1 << s.team)
    }

    pub(super) fn note_sighting(&mut self, team: u8, enemy: u8, pos: Vec2, by: u16) {
        let same = self.sightings.iter_mut().find(|s| s.team == team && s.enemy == enemy && s.pos.distance(pos) < SAME_PLACE);
        if let Some(s) = same {
            if !s.told {
                s.pos = pos;
            } else if s.pos.distance(pos) > MOVED_ON {
                (s.pos, s.told, s.by) = (pos, false, by);
            }
            return;
        }
        if self.sightings.iter().filter(|s| s.team == team).count() >= MOST {
            // The oldest goes.
            if let Some(k) = self.sightings.iter().position(|s| s.team == team) {
                self.sightings.remove(k);
            }
        }
        self.sightings.push(Sighting { team, enemy, pos, told: false, by });
    }

    /// Scouts with news tell it once they're back among their own, who all
    /// hear of it. Places their army has been to see for itself are done with.
    pub(super) fn tell_sightings(&mut self) {
        if self.sightings.is_empty() || self.tick % 6 != 0 {
            return;
        }
        for k in 0..self.scouts.len() {
            let Some(&u) = self.units.get(self.scouts[k] as usize) else { continue };
            if !u.last_seen || u.kind != Kind::Scout || !self.sightings.iter().any(|s| !s.told && s.team == u.team && s.by == u.seed) {
                continue;
            }
            let earshot = YELL + u.kind.stats().radius;
            let units = &self.units;
            let (j, _) = self.tgrid.nearest(units, u.pos, earshot, 1 << u.team, false, |j, _| units[j as usize].kind != Kind::Scout);
            if j == NONE {
                continue;
            }
            let mut about = None;
            for s in self.sightings.iter_mut().filter(|s| !s.told && s.team == u.team && s.by == u.seed) {
                s.told = true;
                about = Some(s.enemy);
            }
            // Those in earshot show they heard.
            if let Some(enemy) = about {
                let at = u.pos;
                for o in self.units.iter_mut() {
                    if o.team == u.team && o.kind != Kind::Scout && o.pos.distance_squared(at) < earshot * earshot {
                        o.alert = 1.0;
                        o.alert_team = enemy;
                    }
                }
            }
        }
        if self.tick % 30 != 0 {
            return;
        }
        let present = self.present;
        let units = &self.units;
        let tgrid = &self.tgrid;
        self.sightings.retain(|s| {
            if present & (1 << s.enemy) == 0 {
                return false;
            }
            if !s.told {
                return true;
            }
            let (j, _) = tgrid.nearest(units, s.pos, LOOKED, 1 << s.team, false, |j, _| units[j as usize].kind != Kind::Scout);
            j == NONE
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(w: &mut World, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            w.step(1.0 / 60.0);
        }
    }

    /// An army without intel, its scout, and an enemy that stays where it is
    /// (and can't hurt the scout).
    fn setup(last_seen: bool) -> World {
        let mut w = World::new();
        w.place_intel = false;
        for k in 0..20 {
            w.spawn(Kind::Infantry, 0, Vec2::new(200.0 + (k % 5) as f32 * 2.0, 300.0 + (k / 5) as f32 * 2.0), Vec2::X);
        }
        w.place_last_seen = last_seen;
        w.spawn(Kind::Scout, 0, Vec2::new(215.0, 305.0), Vec2::X);
        w.place_last_seen = false;
        for k in 0..6 {
            w.spawn(Kind::MgNest, 1, Vec2::new(520.0, 290.0 + k as f32 * 4.0), -Vec2::X);
        }
        w
    }

    #[test]
    fn a_last_seen_scout_tells_where_not_who() {
        let mut w = setup(true);
        let mut told = false;
        for _ in 0..90 {
            run(&mut w, 1.0);
            if w.sightings.iter().any(|s| s.told && s.team == 0 && s.enemy == 1) {
                told = true;
                break;
            }
        }
        assert!(told, "never told: {:?}", w.sightings);
        // The army heads there without knowing of the enemy as such.
        let army = |w: &World| w.units.iter().filter(|u| u.team == 0 && u.kind == Kind::Infantry).map(|u| u.pos.x).sum::<f32>() / 20.0;
        assert!(w.units.iter().filter(|u| u.team == 0 && u.kind == Kind::Infantry).all(|u| u.intel == 0));
        let before = army(&w);
        run(&mut w, 15.0);
        assert!(army(&w) > before + 20.0, "{before} -> {}", army(&w));
    }

    #[test]
    fn sightings_are_done_with_once_the_army_has_been_there() {
        let mut w = World::new();
        w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 900.0), Vec2::X);
        w.sightings.push(Sighting { team: 0, enemy: 1, pos: Vec2::new(305.0, 300.0), told: true, by: 0 });
        w.sightings.push(Sighting { team: 0, enemy: 1, pos: Vec2::new(600.0, 300.0), told: true, by: 0 });
        run(&mut w, 1.0);
        assert_eq!(w.sightings.len(), 1);
        assert_eq!(w.sightings[0].pos.x, 600.0);
    }

    /// The ordinary kind of scout still gives away where everyone is.
    #[test]
    fn an_ordinary_scout_still_tells_all() {
        let mut w = setup(false);
        for _ in 0..90 {
            run(&mut w, 1.0);
            if w.units.iter().any(|u| u.team == 0 && u.kind == Kind::Infantry && u.intel & 2 != 0) {
                break;
            }
        }
        assert!(w.units.iter().any(|u| u.team == 0 && u.kind == Kind::Infantry && u.intel & 2 != 0));
        assert!(w.sightings.is_empty());
    }
}
