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
    /// Where the report this one brings up to date said they were. That
    /// report stands until this one is told.
    pub was: Option<Vec2>,
    /// The word it was told in (see `World::news`).
    pub gen: u16,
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

    /// Per team: the oldest word about somewhere still worth going to, which
    /// a troop must have heard to go (u16::MAX if there's nowhere).
    pub(super) fn sight_from(&self) -> [u16; MAX_TEAMS] {
        let mut from = [u16::MAX; MAX_TEAMS];
        for s in self.sightings.iter().filter(|s| s.told) {
            from[s.team as usize] = from[s.team as usize].min(s.gen);
        }
        from
    }

    /// Teams with a scout on its way back with news.
    pub(super) fn untold(&self) -> u8 {
        self.sightings.iter().filter(|s| !s.told).fold(0, |t, s| t | 1 << s.team)
    }

    pub(super) fn note_sighting(&mut self, team: u8, enemy: u8, pos: Vec2, by: u16) {
        let near = |s: &Sighting| s.team == team && s.enemy == enemy && s.pos.distance(pos) < SAME_PLACE;
        // News not told yet follows the enemy.
        if let Some(s) = self.sightings.iter_mut().find(|s| !s.told && near(s)) {
            s.pos = pos;
            return;
        }
        let mut was = None;
        if let Some(s) = self.sightings.iter().find(|s| s.told && near(s)) {
            if s.pos.distance(pos) <= MOVED_ON {
                return;
            }
            // News again. The army goes on to where they were till it's told.
            was = Some(s.pos);
        }
        if self.sightings.iter().filter(|s| s.team == team).count() >= MOST {
            // The oldest goes.
            if let Some(k) = self.sightings.iter().position(|s| s.team == team) {
                self.sightings.remove(k);
            }
        }
        self.sightings.push(Sighting { team, enemy, pos, told: false, by, was, gen: 0 });
    }

    /// Scouts with news tell it once they're back among their own, who pass
    /// it on (see `hear_news`). Places their army has been to see for itself
    /// are done with.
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
            let t = u.team as usize;
            let gen = self.news[t] + 1;
            let mut stale = Vec::new();
            for s in self.sightings.iter_mut().filter(|s| !s.told && s.team == u.team && s.by == u.seed) {
                (s.told, s.gen) = (true, gen);
                self.news_about[t] = s.enemy;
                stale.extend(s.was.take().map(|p| (s.enemy, p)));
            }
            // What the news brings up to date is done with.
            self.sightings.retain(|s| !(s.told && s.team == u.team && stale.contains(&(s.enemy, s.pos))));
            // The scout has it to tell, from those in earshot on.
            self.news[t] = gen;
            self.units[self.scouts[k] as usize].heard = gen;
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

/// Pick up the latest word of where scouts saw the enemy: from the scout
/// shouting it, or from troops close by who've heard and taken it in. Then
/// show it, and pass it on in turn.
pub(super) fn hear_news(i: usize, c: &Ctx, n: &mut Unit) {
    let u = &c.units[i];
    let team = u.team as usize;
    let latest = c.news[team];
    if n.heard >= latest || u.kind == Kind::Scout {
        return;
    }
    let earshot = YELL + u.kind.stats().radius;
    let mut best = n.heard;
    c.tgrid.nearest(c.units, u.pos, earshot, 1 << team, false, |j, d2| {
        let o = &c.units[j as usize];
        let carries = if o.kind == Kind::Scout { YELL } else { PASS_ON } + u.kind.stats().radius;
        if j as usize != i && d2 < carries * carries && o.speaks() && o.heard > best {
            best = o.heard;
        }
        best == latest
    });
    if best > n.heard {
        n.heard = best;
        n.alert = 1.0;
        n.alert_team = c.news_about[team];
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
        w.sightings.push(Sighting { team: 0, enemy: 1, pos: Vec2::new(305.0, 300.0), told: true, by: 0, was: None, gen: 1 });
        w.sightings.push(Sighting { team: 0, enemy: 1, pos: Vec2::new(600.0, 300.0), told: true, by: 0, was: None, gen: 1 });
        run(&mut w, 1.0);
        assert_eq!(w.sightings.len(), 1);
        assert_eq!(w.sightings[0].pos.x, 600.0);
    }

    /// A scout that sees the enemy again somewhere else doesn't stop its army
    /// on the way to the last place: that stands until the news is told.
    #[test]
    fn news_of_a_move_takes_over_from_the_old_report_once_told() {
        let mut w = World::new();
        w.place_intel = false;
        w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 300.0), Vec2::X);
        w.place_last_seen = true;
        w.spawn(Kind::Scout, 0, Vec2::new(700.0, 600.0), Vec2::X);
        let by = w.units[2].seed;
        w.note_sighting(0, 1, Vec2::new(600.0, 300.0), by);
        w.sightings[0].told = true;
        w.note_sighting(0, 1, Vec2::new(630.0, 300.0), by);
        w.note_sighting(0, 1, Vec2::new(660.0, 300.0), by);
        assert_eq!(w.sightings.len(), 2, "{:?}", w.sightings);
        assert_eq!(w.sighted(), 1, "still somewhere to go");
        assert_eq!(w.sightings[1].pos.x, 660.0);
        // The scout gets back: the old report goes, the new one is where to go.
        w.units[2].pos = w.units[0].pos + Vec2::new(3.0, 0.0);
        w.step(1.0 / 60.0);
        for _ in 0..12 {
            w.tick += 1;
            w.tell_sightings();
        }
        assert_eq!(w.sightings.iter().map(|s| (s.pos.x, s.told)).collect::<Vec<_>>(), [(660.0, true)]);
    }

    /// An army sent where its scout saw an enemy that's marching on it keeps
    /// going as the scout brings word of where the enemy has got to, and all
    /// of it shows it heard.
    #[test]
    fn an_army_keeps_going_as_news_of_a_marching_enemy_comes_in() {
        let mut w = World::new();
        w.place_intel = false;
        for k in 0..30 {
            w.spawn(Kind::Infantry, 0, Vec2::new(150.0 + (k % 5) as f32 * 2.0, 500.0 + (k / 5) as f32 * 2.0), Vec2::X);
        }
        w.place_last_seen = true;
        w.spawn(Kind::Scout, 0, Vec2::new(165.0, 505.0), Vec2::X);
        w.place_last_seen = false;
        w.place_intel = true;
        for k in 0..30 {
            w.spawn(Kind::Infantry, 1, Vec2::new(900.0 + (k % 5) as f32 * 2.0, 500.0 + (k / 5) as f32 * 2.0), -Vec2::X);
        }
        let army = |w: &World| {
            let xs: Vec<f32> = w.units.iter().filter(|u| u.team == 0 && u.kind == Kind::Infantry).map(|u| u.pos.x).collect();
            xs.iter().sum::<f32>() / xs.len().max(1) as f32
        };
        let enemy = |w: &World| w.units.iter().filter(|u| u.team == 1).map(|u| u.pos.x).fold(f32::MAX, f32::min);
        let mut heard = false;
        for _ in 0..300 {
            run(&mut w, 0.5);
            if w.sighted() & 1 != 0 {
                heard = true;
                break;
            }
        }
        let scout: Vec<_> = w.units.iter().filter(|u| u.kind == Kind::Scout).map(|u| (u.pos, u.hp)).collect();
        assert!(heard, "never told: army {} enemy {} scout {scout:?} {:?}", army(&w), enemy(&w), w.sightings);
        // Word spreads from the scout through the army, not to all of it at once.
        let heard = |w: &World| w.units.iter().filter(|u| u.team == 0 && u.kind == Kind::Infantry && u.heard > 0).count();
        assert!(heard(&w) < 30, "all heard at once");
        for _ in 0..40 {
            run(&mut w, 0.25);
            if heard(&w) == 30 {
                break;
            }
        }
        assert_eq!(heard(&w), 30, "some never heard");
        let mut last = army(&w);
        while enemy(&w) - army(&w) > 160.0 {
            run(&mut w, 4.0);
            let now = army(&w);
            assert!(now > last + 4.0, "stopped at {last} -> {now}, enemy at {}: {:?}", enemy(&w), w.sightings);
            last = now;
        }
    }

    /// Scouts placed together split up, and don't go and look at the same place.
    #[test]
    fn scouts_split_up() {
        let mut w = World::new();
        w.place_intel = false;
        w.place_last_seen = true;
        for k in 0..3 {
            w.spawn(Kind::Scout, 0, Vec2::new(500.0 + k as f32 * 2.0, 500.0), Vec2::X);
        }
        w.place_last_seen = false;
        w.spawn(Kind::Infantry, 0, Vec2::new(500.0, 510.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(950.0, 950.0), Vec2::X);
        for _ in 0..20 {
            run(&mut w, 1.0);
            let s: Vec<&Unit> = w.units.iter().filter(|u| u.kind == Kind::Scout).collect();
            for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                assert!(s[a].slot.distance(s[b].slot) >= SECTOR * 2.0, "{a} and {b} both off to {:?} / {:?}", s[a].slot, s[b].slot);
            }
        }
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
