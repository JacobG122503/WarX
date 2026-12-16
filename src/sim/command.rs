//! The army's own brain. Every side has an unseen commander who holds the
//! leaders back until the rest has caught up, spreads the army over the whole
//! enemy line, sends a group around a flank while the rest pins the enemy down,
//! and keeps the tanks with the infantry. Loose troops far from the fighting
//! fall into marching blocks. Troops get scared: near misses pin them down,
//! losses all around break them and they fall back, then rally. Badly hurt ones
//! go to a medic. And the General: a troop who steadies everyone around him,
//! stays behind the line with a bodyguard, and is the enemy's first target.

use super::*;


/// What the army has a troop do.
pub const ROLE_LINE: u8 = 0;
/// On its way around the enemy's flank.
pub const ROLE_FLANK: u8 = 1;
/// Bodyguard of a General (see `Unit::lead`).
pub const ROLE_GUARD: u8 = 2;
/// Went around the flank already; not sent again.
pub const ROLE_FLANKED: u8 = 3;
/// Kept back in reserve until the army needs it.
pub const ROLE_RESERVE: u8 = 4;

/// How a troop is holding up.
pub const MOOD_STEADY: u8 = 0;
pub const MOOD_PINNED: u8 = 1;
pub const MOOD_BROKEN: u8 = 2;
pub const MOOD_WOUNDED: u8 = 3;
/// Broken, but with nowhere to run: fights it out for a while (see `Unit::nerve`).
pub const MOOD_DESPERATE: u8 = 4;

/// `Unit::spot` when it has none.
pub const NO_SPOT: Vec2 = Vec2::splat(-1000.0);

/// Fear from which a troop is pinned down, and runs. A broken troop rallies once
/// it's back down to `RALLIED`.
pub const PINNED: f32 = 0.5;
pub const BROKEN: f32 = 1.0;
const RALLIED: f32 = 0.3;
/// Fear lost per second, alone and near a General of its own.
const CALM: f32 = 0.15;
const CALM_LED: f32 = 0.4;
const CALM_BROKEN: f32 = 0.07;
/// Share of fear a troop dug in behind sandbags takes.
const DUG_IN_FEAR: f32 = 0.3;
/// Share of fear a troop near its General takes.
const LED_FEAR: f32 = 0.4;
/// Fear from a shot landing this close, a blast, and a friend killed this close.
pub const MISS_REACH: f32 = 3.0;
pub const MISS_FEAR: f32 = 0.03;
/// Near misses pin troops down, but it takes losses to break them.
pub const MISS_MOST: f32 = 0.8;
pub const MOST: f32 = 2.0;
pub const BLAST_FEAR: f32 = 0.35;
pub const DEATH_REACH: f32 = 5.0;
pub const DEATH_FEAR: f32 = 0.08;
/// A broken troop getting nowhere (under this share of its pace) for this
/// long turns and fights for so long, however scared.
const STUCK_PACE: f32 = 0.35;
const CORNERED: f32 = 1.5;
const FIGHT_ON: f32 = 8.0;
/// A block in good order takes this share of a scare, and holds together
/// until its troops are this scared on the whole; then it breaks all at once,
/// everyone pinned down or worse running with the rest.
const BLOCK_FEAR: f32 = 0.75;
pub const BLOCK_BREAKS: f32 = 0.8;
/// A side keeps its way to safety this long after anyone of it was last
/// shaken.
const SHAKEN_KEEP: f32 = 20.0;
/// Coarse cells each way that count as near an enemy (with the 2 the
/// strength is spread over): about 70 m, as far as most guns reach.
const NEAR_CELLS: usize = 2;
/// Hurt this badly (share of health left), a troop goes to a medic this close;
/// it goes back once patched up to `MENDED`.
const WOUNDED: f32 = 0.35;
const MENDED: f32 = 0.75;
const MEDIC_REACH: f32 = 80.0;
const GUARD_MEDIC: f32 = 30.0;
/// Pinned troops move this much slower.
const PINNED_PACE: f32 = 0.7;
/// Cover a troop looks for within this far.
const COVER_REACH: f32 = 8.0;

/// A General steadies everyone of his side this close.
pub const AURA: f32 = 30.0;
/// A General falling shakes friends this close…
const LOSS_REACH: f32 = 60.0;
const LOSS_FEAR: f32 = 0.8;
/// …and his whole side for this long, fading: fear comes up to twice as
/// fast and goes away at less than half the pace.
pub const GRIEF: f32 = 25.0;
/// He stays this much further from the enemy than the front of his army.
const GENERAL_BACK: f32 = 35.0;
/// Bodyguards each General keeps, and how far around him they stand.
const GUARDS: usize = 6;
const GUARD_RING: f32 = 6.0;
const GUARD_PICK: f32 = 45.0;

/// Fewer fighters than this aren't an army to lead.
const ARMY: usize = 12;
/// Gathering: when the leaders are this far ahead of the middle of the army,
/// m of walking (this far once the battle has gone quiet for so long), they
/// wait where they are, as do the rest once level with them, give or take
/// `LINE_DEPTH`, but not closer to the enemy than `GATHER_FROM`. Until most of
/// the army is within `GATHERED` of that line, or for `GATHER_MAX` s at most.
const LEADS_BY: u16 = 40;
const STRUNG_OUT: u16 = 100;
const REGATHER_QUIET: f32 = 10.0;
const LINE_DEPTH: u16 = 15;
const GATHER_FROM: u16 = 90;
const GATHERED: u16 = 25;
const GATHER_MAX: f32 = 25.0;
/// Its leaders this close to the enemy, the fight is on.
const CONTACT: u16 = 55;
/// So it is once the enemy hits any of its troops, however far off its guns:
/// an army, or a block, counts as under fire this long after the last hit, s.
/// Nobody gathers, waits in reserve or regroups standing in fire.
pub const UNDER_FIRE: f32 = 4.0;
/// Gathering and regrouping, it keeps this far outside the longest reach of
/// the enemy's direct fire it has felt, m; which it forgets this fast, m/s.
const OUT_OF_FIRE: f32 = 15.0;
const FORGET_REACH: f32 = 0.5;
/// A side keeps in mind where it was fired on from this long, s: guns it
/// can't see, behind walls, still reach as far as they did.
const FIRED_MEMORY: f32 = 60.0;
/// Walled off from the enemy, troops wait for a way in this far back from
/// the wall, m; closer than half that, they step back.
pub const STAND_OFF: f32 = 10.0;
/// A flanking group: one in this many of an army this big, sent this far past
/// the end of the enemy line, and done once this close to the point.
const FLANK_ONE_IN: u16 = 5;
const FLANK_ARMY: usize = 40;
const FLANK_WIDE: f32 = 70.0;
const FLANK_REACHED: u16 = 14;
/// Troops spread over the enemy line until this close, m of walking.
const LANES_UNTIL: u16 = 45;

/// Route cost added where many of its own troops crowd (this many to a
/// coarse cell), and per so much danger.
const CROWDED: u16 = 30;
const DANGER_STEP: u8 = 10;
/// Danger left where a troop dies, and how fast it fades (per half second).
const DEATH_DANGER: u8 = 8;

/// Auto blocks: loose troops this long a walk from the enemy, this many of a
/// kind together, form blocks of at most so many.
const FORM_FAR: u16 = 150;
const FORM_MIN: usize = 10;
const FORM_MAX: usize = 60;
const FORM_CELL: f32 = 30.0;

/// Troops at a time for passes over the whole army split between threads.
const CHUNK: usize = 8192;

/// What a side saw of the enemy somewhere it can't see now fades from its
/// picture of the battle (half of it gone in this long), s.
const REMEMBER: f32 = 40.0;
/// Its picture stops counting what's this faint.
const FAINT: f32 = 0.05;

/// The reserve: an army with this many troops in line keeps about this share
/// of them (one in so many loose ones, and the blocks furthest back) this far
/// behind its front, m of walking, and sends it in once the fight has gone on
/// this long, the line is breaking (this share of it running) or worn down to
/// this share of the most it had. Once quiet for so long it keeps a new one.
const RESERVE_ARMY: usize = 80;
/// Only against an enemy it has seen to be worth it: this strong, and at
/// least this share of its own strength.
const RESERVE_FOE: f32 = 15.0;
const RESERVE_MATCH: f32 = 0.5;
const RESERVE_SHARE: f32 = 0.18;
const RESERVE_ONE_IN: u16 = 6;
pub const RESERVE_BACK: u16 = 70;
const COMMIT_AFTER: f32 = 35.0;
const COMMIT_BROKEN: f32 = 0.2;
const COMMIT_WORN: f32 = 0.6;
const RESERVE_AGAIN: f32 = 30.0;

/// An attack that fails, this share of the line running and no reserve left
/// to send, falls back this far behind its front to regroup (not closer to
/// the enemy than `GATHER_FROM`), at most once in so long; and goes again
/// once this share of the line is back and steady, or after so long.
const REGROUP_BROKEN: f32 = 0.3;
const REGROUP_BACK: u16 = 45;
const REGROUP_EVERY: f32 = 50.0;
const REGROUPED: f32 = 0.75;
const REGROUP_MAX: f32 = 25.0;

/// A commander turns to another enemy army only once it is this much
/// nearer than the one it is going for, m.
const SWITCH_FOE: f32 = 40.0;

/// One side's commander.
#[derive(Clone, Copy, Default)]
pub struct Command {
    /// Enough of an army to lead.
    pub led: bool,
    /// Gathering: troops this short a walk from the enemy wait there.
    pub hold: u16,
    waited: f32,
    quiet: f32,
    /// Walk to the enemy from the front of its army, and the middle.
    pub front: u16,
    pub body: u16,
    /// From its army toward the enemy's, and their middles.
    pub axis: Vec2,
    pub own_mid: Vec2,
    pub foe_mid: Vec2,
    /// The enemy army it goes for, plus one (0: none yet).
    foe: u8,
    /// How far each line reaches to either side, about.
    pub own_half: f32,
    pub foe_half: f32,
    /// Where its flanking group goes, if anywhere.
    pub flank: Option<Vec2>,
    side: f32,
    /// Seconds until it stops keeping a way to safety for shaken troops.
    pub shaken: f32,
    /// Keeps a reserve back for now; sent it in already.
    pub reserve: bool,
    committed: bool,
    /// Seconds the fight has been on, and the most troops its line had
    /// since it began.
    fighting: f32,
    line_most: usize,
    /// Falling back to `hold` to regroup after an attack that failed; and
    /// seconds since it last did, or since the battle began.
    pub regroup: bool,
    since_regroup: f32,
    /// The enemy it goes for is behind walls, as far as it has seen: its
    /// tanks go first and make ways in.
    pub siege: bool,
    /// Seconds it still counts as under fire.
    pub fire: f32,
}

impl Command {
    pub fn gathering(&self) -> bool {
        self.hold > 0
    }
}

/// Everything the commanders keep.
#[derive(Default)]
pub struct Brain {
    pub command: [Command; MAX_TEAMS],
    /// Coarse cells on a side.
    pub cw: usize,
    /// Per coarse cell: sides with a General close enough to steady troops there.
    pub aura: Vec<u8>,
    aura_cells: Vec<u32>,
    /// Indices of every General.
    pub generals: Vec<u32>,
    /// Sides with medics (bit each).
    pub medics: u8,
    /// Per side: seconds still shaken by losing a General.
    pub grief: [f32; MAX_TEAMS],
    /// Per side and coarse cell: how deadly it has been lately.
    danger: Vec<u8>,
    /// Per side and coarse cell: what walking through costs extra.
    pub cost: Vec<u8>,
    /// Per nav cell: sides whose flanking group goes there.
    pub flank_occ: Vec<u8>,
    /// Per side and coarse cell: what its troops there count for in a
    /// fight, and the same summed over the cells around (`power`), for all
    /// sides (`all`).
    raw: Vec<f32>,
    power: Vec<f32>,
    all: Vec<f32>,
    tmp: Vec<f32>,
    /// Sides weighed last time.
    weighed: u8,
    /// Per coarse cell: sides with an enemy near, as the crow flies, and
    /// sides with anyone close enough to see what stands there.
    pub near: Vec<u8>,
    sight: Vec<u8>,
    /// Per side: how far its longest direct-fire gun reaches, snipers aside, m.
    pub reach: [f32; MAX_TEAMS],
    /// Sides with engineers (bit each).
    pub engineers: u8,
    /// Per side: the enemies any of its troops know of.
    pub aware: [u8; MAX_TEAMS],
    /// Per side and coarse cell: the enemy's strength there as far as the
    /// side knows: as it is where any of its troops can see it, and as it
    /// was when last seen elsewhere, fading.
    pub picture: Vec<f32>,
    /// Per side and coarse cell: one of its troops there (or NONE), to see
    /// from; and to see, for the enemy.
    eye: Vec<u32>,
    /// Per side: what all of it counts for, and the enemy it knows of.
    pub strength: [f32; MAX_TEAMS],
    pub foe_seen: [f32; MAX_TEAMS],
    /// Per side: the furthest the enemy's direct fire has hit it from
    /// lately, m.
    pub felt: [f32; MAX_TEAMS],
    /// Per side: how far the guns shelling it lately reach, m. Troops know
    /// a mortar shell when one lands, and how far mortars reach. That's a
    /// long way: only troops with no way in keep out of it.
    pub shelled: [f32; MAX_TEAMS],
    /// Per side, per coarse cell: when it was last hit or shelled from
    /// there, s of battle time.
    fired_from: Vec<f32>,
    /// Per coarse cell: sides that know the enemy's fire, shells and all,
    /// reaches there, that far around where they last saw the enemy or were
    /// fired on from (plus `OUT_OF_FIRE`).
    in_fire: Vec<u8>,
}

impl Brain {
    fn fit(&mut self, w: usize) {
        let cw = w.div_ceil(COARSE);
        if self.cw != cw || self.aura.len() != cw * cw {
            self.cw = cw;
            self.aura = vec![0; cw * cw];
            self.aura_cells.clear();
            self.danger = vec![0; cw * cw * MAX_TEAMS];
            self.cost = vec![0; cw * cw * MAX_TEAMS];
            self.raw = vec![0.0; cw * cw * MAX_TEAMS];
            self.power = vec![0.0; cw * cw * MAX_TEAMS];
            self.all = vec![0.0; cw * cw];
            self.tmp = vec![0.0; cw * cw];
            self.near = vec![0; cw * cw];
            self.sight = vec![0; cw * cw];
            self.picture = vec![0.0; cw * cw * MAX_TEAMS];
            self.eye = vec![NONE; cw * cw * MAX_TEAMS];
            self.in_fire = vec![0; cw * cw];
            self.fired_from = vec![f32::NEG_INFINITY; cw * cw * MAX_TEAMS];
            self.weighed = 0xFF;
        }
    }

    /// Per coarse cell: sides with anyone close enough to see what stands there.
    pub fn sight(&self) -> &[u8] {
        &self.sight
    }

    /// Per coarse cell: sides that know the enemy's fire reaches there.
    pub fn fire_map(&self) -> &[u8] {
        &self.in_fire
    }

    /// `team` is hit, or has a shell land among its troops, fired from
    /// `from`: it knows the enemy's guns reach `d` m, and from where.
    pub fn fired_on(&mut self, team: u8, from: Vec2, d: f32, shell: bool, now: f32) {
        let t = team as usize;
        let reach = if shell { &mut self.shelled[t] } else { &mut self.felt[t] };
        *reach = reach.max(d);
        let at = t * self.cw * self.cw + self.coarse(from);
        if let Some(when) = self.fired_from.get_mut(at) {
            *when = now;
        }
    }

    /// Does `team` know the enemy's fire reaches `p`?
    #[inline]
    pub fn in_fire(&self, p: Vec2, team: u8) -> bool {
        self.in_fire.get(self.coarse(p)).is_some_and(|s| s & (1 << team) != 0)
    }

    /// Has `team` anyone close enough to `p` to see it?
    #[inline]
    pub fn within_sight(&self, p: Vec2, team: u8) -> bool {
        self.sight.get(self.coarse(p)).is_none_or(|s| s & (1 << team) != 0)
    }

    /// Might anyone of `teams` (bit each) be within `SURE_SIGHT` of `p`? (It
    /// may be further, but never closer when not.)
    #[inline]
    pub fn any_in_sight(&self, p: Vec2, teams: u8) -> bool {
        self.sight.get(self.coarse(p)).is_none_or(|s| s & teams != 0)
    }

    /// The strength of `team` around `p` over the enemy's, if any enemy is
    /// around at all.
    #[inline]
    pub fn odds(&self, p: Vec2, team: u8) -> Option<f32> {
        let c = self.coarse(p);
        let all = *self.all.get(c)?;
        let own = self.power[team as usize * self.cw * self.cw + c];
        let foe = all - own;
        (foe > 0.5).then(|| own.max(0.5) / foe)
    }

    #[inline]
    fn coarse(&self, p: Vec2) -> usize {
        let last = self.cw as i32 - 1;
        let k = CELL * COARSE as f32;
        let x = ((p.x / k) as i32).clamp(0, last.max(0)) as usize;
        let y = ((p.y / k) as i32).clamp(0, last.max(0)) as usize;
        y * self.cw + x
    }

    /// Is a General of `team` close enough to `p` to steady troops there?
    #[inline]
    pub fn steadied(&self, p: Vec2, team: u8) -> bool {
        !self.generals.is_empty() && self.aura.get(self.coarse(p)).is_some_and(|b| b & (1 << team) != 0)
    }

    /// How shaken `team` still is by losing a General, 0 to 1.
    #[inline]
    pub fn grieving(&self, team: u8) -> f32 {
        self.grief[team as usize] / GRIEF
    }
}

/// How much a scare counts at these odds: less with friends all around,
/// more when outnumbered.
#[inline]
fn dread(odds: Option<f32>) -> f32 {
    match odds {
        None => 1.0,
        Some(o) if o >= 1.0 => (1.0 / (1.0 + 0.5 * o.log2())).max(0.3),
        Some(o) => (1.0 - 0.3 * o.log2()).min(1.6),
    }
}

/// How much faster than usual a troop calms down at these odds.
#[inline]
fn heart(odds: Option<f32>) -> f32 {
    match odds {
        None => 1.0,
        Some(o) if o >= 1.0 => (1.0 + 0.5 * o.log2()).min(3.0),
        Some(_) => 0.7,
    }
}

/// What a troop counts for in a fight, about: a rifleman 1. Less hurt, and
/// much less running away.
fn worth(u: &Unit) -> f32 {
    let base = match u.kind {
        Kind::Infantry | Kind::Sniper => 1.0,
        Kind::Swordsman | Kind::Shotgunner | Kind::Flamer | Kind::Rocket => 1.3,
        Kind::Heavy | Kind::Bomber => 1.6,
        Kind::Medic | Kind::Engineer | Kind::Scout => 0.3,
        Kind::General => 2.0,
        Kind::Railgunner => 2.5,
        Kind::SuperRailgunner => 25.0,
        Kind::Tank => 8.0,
        Kind::MgNest => 5.0,
        Kind::MortarNest => 3.0,
        Kind::MgTruck => 4.0,
        Kind::MortarTruck => 2.5,
        Kind::Shardbearer => 20.0,
        Kind::Flash => 30.0,
        Kind::Zeus => 40.0,
        Kind::Carrier => u.load() as f32 * 0.6,
        Kind::Barracks | Kind::Flag => 0.0,
    };
    let health = 0.5 + 0.5 * (u.hp / u.kind.stats().hp).clamp(0.0, 1.0);
    let heart = match u.mood {
        MOOD_BROKEN => 0.25,
        MOOD_PINNED => 0.7,
        _ => 1.0,
    };
    base * health * heart
}

/// Per cell of a grid `w` cells a side: every bit set in `src` within `r`
/// cells of it, either way.
fn spread(src: &[u8], w: usize, r: usize) -> Vec<u8> {
    let mut across = vec![0u8; w * w];
    across.par_chunks_mut(w).zip(src.par_chunks(w)).with_min_len(8).for_each(|(o, s)| {
        for x in 0..w {
            o[x] = s[x.saturating_sub(r)..(x + r + 1).min(w)].iter().fold(0, |a, b| a | b);
        }
    });
    let mut out = vec![0u8; w * w];
    out.par_chunks_mut(w).enumerate().with_min_len(8).for_each(|(y, o)| {
        for yy in y.saturating_sub(r)..(y + r + 1).min(w) {
            for (o, a) in o.iter_mut().zip(&across[yy * w..(yy + 1) * w]) {
                *o |= a;
            }
        }
    });
    out
}

/// Cells within about `r` cells, as the crow flies, of any for which `src`
/// holds, on a grid `w` cells a side (a two-pass 3-4 chamfer distance).
fn within(src: impl Fn(usize) -> bool, w: usize, r: f32) -> Vec<bool> {
    let mut d: Vec<u16> = (0..w * w).map(|c| if src(c) { 0 } else { u16::MAX }).collect();
    for y in 0..w {
        for x in 0..w {
            let c = y * w + x;
            let mut v = d[c];
            if x > 0 {
                v = v.min(d[c - 1].saturating_add(3));
            }
            if y > 0 {
                v = v.min(d[c - w].saturating_add(3));
                if x > 0 {
                    v = v.min(d[c - w - 1].saturating_add(4));
                }
                if x + 1 < w {
                    v = v.min(d[c - w + 1].saturating_add(4));
                }
            }
            d[c] = v;
        }
    }
    for y in (0..w).rev() {
        for x in (0..w).rev() {
            let c = y * w + x;
            let mut v = d[c];
            if x + 1 < w {
                v = v.min(d[c + 1].saturating_add(3));
            }
            if y + 1 < w {
                v = v.min(d[c + w].saturating_add(3));
                if x + 1 < w {
                    v = v.min(d[c + w + 1].saturating_add(4));
                }
                if x > 0 {
                    v = v.min(d[c + w - 1].saturating_add(4));
                }
            }
            d[c] = v;
        }
    }
    let lim = (r * 3.0).min(u16::MAX as f32 - 1.0) as u16;
    d.into_iter().map(|v| v <= lim).collect()
}

/// `out`: the sum of `src` over the (2r+1)² cells around each, on a grid `w`
/// cells a side.
fn box_sum(src: &[f32], tmp: &mut [f32], out: &mut [f32], w: usize, r: usize) {
    tmp.par_chunks_mut(w).zip(src.par_chunks(w)).with_min_len(8).for_each(|(t, s)| {
        let mut run: f32 = s[..r.min(w)].iter().sum();
        for x in 0..w {
            if x + r < w {
                run += s[x + r];
            }
            if x > r {
                run -= s[x - r - 1];
            }
            t[x] = run;
        }
    });
    out.par_chunks_mut(w).enumerate().with_min_len(8).for_each(|(y, o)| {
        o.fill(0.0);
        for yy in y.saturating_sub(r)..(y + r + 1).min(w) {
            for (o, t) in o.iter_mut().zip(&tmp[yy * w..(yy + 1) * w]) {
                *o += t;
            }
        }
    });
}

/// Does it get scared at all? Not machines, heroes, bombers or Generals.
#[inline]
pub fn fears(kind: Kind) -> bool {
    !kind.is_machine() && !matches!(kind, Kind::Flash | Kind::Shardbearer | Kind::Zeus | Kind::SuperRailgunner | Kind::Bomber | Kind::General)
}

/// Can it form a marching block on its own?
fn forms(kind: Kind) -> bool {
    matches!(kind, Kind::Infantry | Kind::Sniper | Kind::Railgunner | Kind::Swordsman | Kind::Heavy | Kind::Rocket | Kind::Shotgunner | Kind::Flamer)
}

/// Counts as the army's line, for where its front is.
fn in_line(u: &Unit) -> bool {
    u.kind.is_fighter() && !u.kind.is_vehicle() && u.flag == NONE && u.role == ROLE_LINE && u.ride == NONE
}

/// What the commanders count of their armies each time they look.
#[derive(Default)]
struct Roll {
    /// Per side: how far each line troop has to walk to the enemy, and line
    /// troops who know of an enemy, whether there's a way to it or not.
    fds: [Vec<u16>; MAX_TEAMS],
    line: [u32; MAX_TEAMS],
    /// Per side: the enemies its line knows of, and anyone of it.
    known: [u8; MAX_TEAMS],
    aware: [u8; MAX_TEAMS],
    /// Per side: line troops running (of those in `fds`), and troops kept
    /// in reserve.
    broken: [u32; MAX_TEAMS],
    reserves: [u32; MAX_TEAMS],
    /// Per side: troops hit just now, and of those, ones in reserve.
    hit: [u32; MAX_TEAMS],
    reserve_hit: [u32; MAX_TEAMS],
    /// Sides with anyone shaken (bit each).
    scared: u8,
}

/// Rays from the enemy's middle toward its attackers, and how many of them
/// have to meet a wall the attackers have seen within so far for the enemy
/// to count as behind walls.
const SIEGE_RAYS: [f32; 5] = [-0.8, -0.4, 0.0, 0.4, 0.8];
const SIEGE_WALLS: usize = 2;
const SIEGE_REACH: f32 = 150.0;

/// Is the enemy at `foe` behind walls, as `t` (attacking from `from`) has
/// seen them?
/// Can any of a side's troops near coarse cell `c` (`eyes`: one of them per
/// coarse cell, if any) see `at`? The nearest few have a look.
fn sees(walls: &Walls, units: &[Unit], eyes: &[u32], cw: usize, c: usize, at: Vec2) -> bool {
    let (cx, cy) = ((c % cw) as i32, (c / cw) as i32);
    let mut looks = 0;
    for &(dx, dy) in around() {
        let (x, y) = (cx + dx, cy + dy);
        if x < 0 || y < 0 || x >= cw as i32 || y >= cw as i32 {
            continue;
        }
        let Some(u) = units.get(eyes[y as usize * cw + x as usize] as usize) else { continue };
        if walls.los(u.pos, at) {
            return true;
        }
        looks += 1;
        if looks == EYES {
            return false;
        }
    }
    false
}

/// How many of a side's troops look before it counts as out of sight.
const EYES: u32 = 4;

/// Coarse cells within sight of one, nearest first.
fn around() -> &'static [(i32, i32)] {
    static AROUND: std::sync::OnceLock<Vec<(i32, i32)>> = std::sync::OnceLock::new();
    AROUND.get_or_init(|| {
        let r = SIGHT_CELLS as i32;
        let mut v: Vec<(i32, i32)> = (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y))).collect();
        v.sort_by_key(|&(x, y)| x * x + y * y);
        v
    })
}

fn walled_in(walls: &Walls, beliefs: &Beliefs, t: usize, foe: Vec2, from: Vec2) -> bool {
    let Some(dir) = (from - foe).try_normalize() else { return false };
    let reach = foe.distance(from).min(SIEGE_REACH);
    let hits = SIEGE_RAYS
        .iter()
        .filter(|&&a| {
            let d = Vec2::from_angle(a).rotate(dir);
            (1..(reach / CELL) as i32).any(|k| matches!(beliefs.at(walls, foe + d * (k as f32 * CELL), 1 << t), 1 | 4))
        })
        .count();
    hits >= SIEGE_WALLS
}

/// Kinds a reserve is made of: troops to throw into a fight.
fn reserve_kind(kind: Kind) -> bool {
    forms(kind) && kind != Kind::Sniper
}

fn pct(v: &mut [u16], p: f32) -> u16 {
    let k = ((v.len() as f32 * p) as usize).min(v.len() - 1);
    *v.select_nth_unstable(k).1
}

impl World {
    /// Every step, after `recount`: how far the Generals reach.
    pub(super) fn rally(&mut self) {
        let b = &mut self.brain;
        b.fit(self.walls.w);
        for &k in &b.aura_cells {
            b.aura[k as usize] = 0;
        }
        b.aura_cells.clear();
        (b.medics, b.engineers) = (0, 0);
        for (t, c) in self.counts.iter().enumerate() {
            b.medics |= ((c[Kind::Medic as usize] > 0) as u8) << t;
            b.engineers |= ((c[Kind::Engineer as usize] > 0) as u8) << t;
        }
        let k = CELL * COARSE as f32;
        for &g in &b.generals {
            let u = &self.units[g as usize];
            let (x0, y0) = (((u.pos.x - AURA) / k).floor() as i32, ((u.pos.y - AURA) / k).floor() as i32);
            let (x1, y1) = (((u.pos.x + AURA) / k).floor() as i32, ((u.pos.y + AURA) / k).floor() as i32);
            for y in y0.max(0)..=y1.min(b.cw as i32 - 1) {
                for x in x0.max(0)..=x1.min(b.cw as i32 - 1) {
                    // Any of the coarse cell within reach.
                    let near = Vec2::new(u.pos.x.clamp(x as f32 * k, (x + 1) as f32 * k), u.pos.y.clamp(y as f32 * k, (y + 1) as f32 * k));
                    if near.distance_squared(u.pos) > AURA * AURA {
                        continue;
                    }
                    let c = y as usize * b.cw + x as usize;
                    if b.aura[c] == 0 {
                        b.aura_cells.push(c as u32);
                    }
                    b.aura[c] |= 1 << u.team;
                }
            }
        }
    }

    /// Scare the troops of `teams` (bit each) within `reach` of `at`, but not
    /// beyond `most`.
    pub(super) fn scare(&mut self, at: Vec2, reach: f32, teams: u8, amount: f32, most: f32) {
        self.scare_as(at, reach, teams, amount, most, true);
    }

    /// `scare`, with a General's steadying counted or not.
    fn scare_as(&mut self, at: Vec2, reach: f32, teams: u8, amount: f32, most: f32, steadying: bool) {
        if teams == 0 || self.cgrid.occ.is_empty() {
            return;
        }
        let ((x0, y0), (x1, y1)) = (Walls::cell_of(at - reach), Walls::cell_of(at + reach));
        let last = self.walls.w as i32 - 1;
        let (xs, ys) = (x0.max(0)..=x1.min(last), y0.max(0)..=y1.min(last));
        let w = self.walls.w;
        let shaken = |u: &Unit| teams & (1 << u.team) != 0 && fears(u.kind) && u.hp > 0.0 && u.pos.distance_squared(at) <= reach * reach;
        // How many of each side it shakes: in a crowd, each takes less of it.
        let mut seen = [0u16; MAX_TEAMS];
        for y in ys.clone() {
            for x in xs.clone() {
                let cell = y as usize * w + x as usize;
                if self.cgrid.occ[cell] & teams == 0 {
                    continue;
                }
                for &j in self.cgrid.cell(cell) {
                    if let Some(u) = self.units.get(j as usize).filter(|u| shaken(u)) {
                        seen[u.team as usize] += 1;
                    }
                }
            }
        }
        // And how the fight goes around here.
        let share: [f32; MAX_TEAMS] =
            std::array::from_fn(|t| if seen[t] == 0 { 0.0 } else { (4.0 / seen[t].max(4) as f32).sqrt() * dread(self.brain.odds(at, t as u8)) });
        for y in ys {
            for x in xs.clone() {
                let cell = y as usize * w + x as usize;
                if self.cgrid.occ[cell] & teams == 0 {
                    continue;
                }
                for &j in self.cgrid.cell(cell) {
                    let Some(u) = self.units.get(j as usize).filter(|u| shaken(u)) else { continue };
                    let near = 1.0 - u.pos.distance(at) / reach * 0.5;
                    let led = if steadying && self.brain.steadied(u.pos, u.team) { LED_FEAR } else { 1.0 };
                    let led = led * (1.0 + self.brain.grieving(u.team)) * share[u.team as usize];
                    // Behind sandbags, or holding a place, it takes a lot more
                    // to rattle anyone; and a block in good order keeps its nerve.
                    let led = if u.flags & F_HOLD != 0 || u.flag != NONE { led * DUG_IN_FEAR } else { led };
                    let led = if self.squads.get(u.squad as usize).is_some_and(|q| !q.broken) { led * BLOCK_FEAR } else { led };
                    let u = &mut self.units[j as usize];
                    u.fear = u.fear.max((u.fear + amount * near * led).min(most));
                }
            }
        }
    }

    /// A General of `team` fell at `at`: a blow to everyone near, and his
    /// whole side is shaken for a while.
    pub(super) fn general_fell(&mut self, at: Vec2, team: u8) {
        self.brain.grief[team as usize] = GRIEF;
        // His own steadying went with him.
        self.scare_as(at, LOSS_REACH, 1 << team, LOSS_FEAR, MOST, false);
    }

    /// A troop of `team` died at `at`: the place is deadly for its side.
    pub(super) fn mark_danger(&mut self, at: Vec2, team: u8) {
        let b = &mut self.brain;
        if b.cw == 0 {
            return;
        }
        let k = team as usize * b.cw * b.cw + b.coarse(at);
        b.danger[k] = b.danger[k].saturating_add(DEATH_DANGER);
    }

    /// Every so often: what each side's commander makes of the battle.
    pub(super) fn command(&mut self, dt: f32) {
        // Danger fades, every other time.
        if (self.tick / 15) % 2 == 0 {
            self.brain.danger.iter_mut().for_each(|d| *d = d.saturating_sub(1));
        }
        self.brain.grief.iter_mut().for_each(|g| *g = (*g - dt).max(0.0));
        self.weigh(dt);
        // How far each line troop has to go, a chunk of the army at a time;
        // and whether anyone is shaken.
        let (flow, foes) = (&self.flow, self.foes);
        let Roll { mut fds, line: lines, known, aware, broken, reserves, hit, reserve_hit, scared } = self
            .units
            .par_chunks(CHUNK)
            .map(|units| {
                let mut w = Roll::default();
                for u in units {
                    let t = u.team as usize;
                    w.scared |= ((u.fear >= RALLIED || u.mood == MOOD_BROKEN) as u8) << t;
                    w.aware[t] |= u.known() & foes[t];
                    w.reserves[t] += (u.role == ROLE_RESERVE) as u32;
                    let shot = (u.hit > 0.0 && !u.kind.is_static()) as u32;
                    w.hit[t] += shot;
                    w.reserve_hit[t] += shot * (u.role == ROLE_RESERVE) as u32;
                    if !in_line(u) {
                        continue;
                    }
                    let k = u.known() & foes[t];
                    w.known[t] |= k;
                    if k == 0 || flow.dist[t].is_empty() {
                        continue;
                    }
                    w.line[t] += 1;
                    let fd = flow.dist_at(t, u.pos);
                    if fd != UNREACHABLE {
                        w.fds[t].push(fd);
                        w.broken[t] += matches!(u.mood, MOOD_BROKEN | MOOD_DESPERATE) as u32;
                    }
                }
                w
            })
            .reduce(Roll::default, |mut a, b| {
                for t in 0..MAX_TEAMS {
                    a.fds[t].extend_from_slice(&b.fds[t]);
                    a.line[t] += b.line[t];
                    a.known[t] |= b.known[t];
                    a.aware[t] |= b.aware[t];
                    a.broken[t] += b.broken[t];
                    a.reserves[t] += b.reserves[t];
                    a.hit[t] += b.hit[t];
                    a.reserve_hit[t] += b.reserve_hit[t];
                }
                a.scared |= b.scared;
                a
            });
        self.brain.aware = aware;
        for t in 0..MAX_TEAMS {
            let cmd = &mut self.brain.command[t];
            cmd.shaken = if scared & (1 << t) != 0 { SHAKEN_KEEP } else { (cmd.shaken - dt).max(0.0) };
            cmd.fire = if hit[t] > 0 { UNDER_FIRE } else { (cmd.fire - dt).max(0.0) };
            self.brain.felt[t] = (self.brain.felt[t] - FORGET_REACH * dt).max(0.0);
            self.brain.shelled[t] = (self.brain.shelled[t] - FORGET_REACH * dt).max(0.0);
            // How far its guns reach, for carriers to stay out of.
            let c = &self.counts[t];
            self.brain.reach[t] = Kind::ALL
                .iter()
                .filter(|&&k| c[k as usize] > 0)
                .map(|&k| (k, k.stats()))
                .filter(|(k, s)| !s.melee && !s.indirect && *k != Kind::Sniper)
                .map(|(_, s)| s.range)
                .fold(0.0, f32::max);
        }
        // Where each army is and which way it faces.
        let mut aim = [None::<usize>; MAX_TEAMS];
        let mut reserve_blocks = Vec::new();
        for t in 0..MAX_TEAMS {
            let cmd = &mut self.brain.command[t];
            let Some(own) = self.centroids[t] else {
                *cmd = Command { shaken: cmd.shaken, fire: cmd.fire, ..Command::default() };
                continue;
            };
            cmd.since_regroup += dt;
            // The nearest enemy army; between two about as near, the one it
            // went for already, or it turns from one to the other and back
            // as they come on.
            let dist = |e: usize| self.centroids[e].map_or(f32::MAX, |p| p.distance(own));
            let foe = (0..MAX_TEAMS)
                .filter(|&e| known[t] & (1 << e) != 0)
                .filter_map(|e| self.centroids[e].map(|p| (e, p)))
                .min_by(|a, b| {
                    let d = |e: usize| if cmd.foe as usize == e + 1 { dist(e) - SWITCH_FOE } else { dist(e) };
                    d(a.0).total_cmp(&d(b.0))
                });
            cmd.foe = foe.map_or(0, |(e, _)| e as u8 + 1);
            // An army walled off from the enemy is still an army.
            let led = lines[t] as usize >= ARMY && foe.is_some();
            cmd.led = led;
            if self.present & (1 << t) == 0 {
                cmd.shaken = 0.0;
            }
            if !led {
                (cmd.hold, cmd.flank, cmd.waited, cmd.reserve, cmd.regroup, cmd.siege) = (0, None, 0.0, false, false, false);
                continue;
            }
            let (e, foe) = foe.unwrap();
            aim[t] = Some(e);
            cmd.own_mid = own;
            cmd.foe_mid = foe;
            cmd.axis = (foe - own).try_normalize().unwrap_or(cmd.axis);
            // Once it has seen the enemy is behind walls, it stays a siege
            // until the fighting is over.
            cmd.siege = cmd.siege || walled_in(&self.walls, &self.beliefs, t, foe, own);
            let v = &mut fds[t];
            if v.is_empty() {
                // No way to the enemy at all: no line, nobody to gather or
                // keep back, until the wall is open.
                (cmd.front, cmd.body, cmd.hold, cmd.regroup, cmd.reserve) = (0, 0, 0, false, false);
                continue;
            }
            let lead = pct(v, 0.1);
            let front = pct(v, 0.15);
            let body = pct(v, 0.5);
            let most = pct(v, 0.7);
            (cmd.front, cmd.body) = (front, body);
            let contact = lead < CONTACT || cmd.fire > 0.0;
            // Where it gathers or regroups: out of the fire it has felt.
            let clear = (self.brain.felt[t] + OUT_OF_FIRE).min(u16::MAX as f32) as u16;
            let line = v.len();
            let running = broken[t] as f32 / line as f32;
            if cmd.regroup {
                // Back on the line it regroups on, steady: at them again.
                cmd.waited += dt;
                let back = v.iter().filter(|&&f| f.saturating_add(LINE_DEPTH) >= cmd.hold).count() as f32 / line as f32;
                // Shot at where it stands, it goes again as soon as it's back.
                if (back >= REGROUPED && (running < 0.1 || cmd.fire > 0.0)) || cmd.waited > REGROUP_MAX {
                    (cmd.regroup, cmd.hold, cmd.quiet, cmd.since_regroup) = (false, 0, 0.0, 0.0);
                }
            } else if contact && !cmd.reserve && running >= REGROUP_BROKEN && cmd.since_regroup > REGROUP_EVERY {
                // The attack has failed: everyone back, to go again together.
                (cmd.regroup, cmd.hold, cmd.waited, cmd.since_regroup) = (true, front.saturating_add(REGROUP_BACK).max(GATHER_FROM).max(clear), 0.0, 0.0);
            } else if cmd.gathering() {
                // Gather: the leaders wait where they are, out of reach, and
                // the rest come up level with them.
                cmd.waited += dt;
                if contact || most < cmd.hold + GATHERED || cmd.waited > GATHER_MAX {
                    (cmd.hold, cmd.quiet) = (0, 0.0);
                }
            } else {
                cmd.quiet = if contact { 0.0 } else { cmd.quiet + dt };
                let fresh = self.tick < 20;
                let strung = body.saturating_sub(lead);
                if (fresh || cmd.quiet > REGATHER_QUIET) && strung > if fresh { LEADS_BY } else { STRUNG_OUT } {
                    (cmd.hold, cmd.waited) = ((lead + LINE_DEPTH).max(GATHER_FROM).max(clear), 0.0);
                }
            }
            // The reserve: kept back until the fight needs it, then sent in.
            if contact {
                cmd.fighting += dt;
                cmd.line_most = cmd.line_most.max(line);
            } else if cmd.quiet > RESERVE_AGAIN {
                (cmd.fighting, cmd.line_most, cmd.committed, cmd.siege) = (0.0, 0, false, false);
            }
            let kept = reserves[t] as usize;
            if cmd.reserve {
                let worn = (line as f32) < cmd.line_most as f32 * COMMIT_WORN;
                // A reserve under fire is better in the fight than shot where it waits.
                if cmd.fighting > COMMIT_AFTER || running >= COMMIT_BROKEN || worn || kept == 0 || reserve_hit[t] > 0 {
                    (cmd.reserve, cmd.committed) = (false, true);
                }
            } else if !cmd.committed
                && cmd.fighting < 5.0
                && !cmd.regroup
                && line + kept >= RESERVE_ARMY
                && self.brain.foe_seen[t] >= RESERVE_FOE.max(self.brain.strength[t] * RESERVE_MATCH)
            {
                cmd.reserve = true;
                reserve_blocks.push(t);
            }
        }
        for t in reserve_blocks {
            self.keep_blocks_back(t);
        }
        // How wide each line is, across the way it faces.
        type Widths = [[(f32, u32); MAX_TEAMS]; 2];
        let cmds = self.brain.command;
        let [own_w, foe_w] = self
            .units
            .par_chunks(CHUNK)
            .map(|units| {
                let [mut own_w, mut foe_w]: Widths = Default::default();
                for u in units.iter().filter(|u| u.kind.is_fighter() || u.kind == Kind::General) {
                    let ut = u.team as usize;
                    if aim[ut].is_some() {
                        let c = &cmds[ut];
                        own_w[ut].0 += (u.pos - c.own_mid).perp_dot(c.axis).abs();
                        own_w[ut].1 += 1;
                    }
                    for t in 0..MAX_TEAMS {
                        if aim[t] == Some(ut) {
                            let c = &cmds[t];
                            foe_w[t].0 += (u.pos - c.foe_mid).perp_dot(c.axis).abs();
                            foe_w[t].1 += 1;
                        }
                    }
                }
                [own_w, foe_w]
            })
            .reduce(Widths::default, |mut a, b| {
                for (a, b) in a.iter_mut().flatten().zip(b.iter().flatten()) {
                    (a.0, a.1) = (a.0 + b.0, a.1 + b.1);
                }
                a
            });
        for t in 0..MAX_TEAMS {
            if aim[t].is_none() {
                continue;
            }
            // Mean distance from the middle, to about the end of the line.
            let half = |(s, n): (f32, u32)| if n == 0 { 0.0 } else { s / n as f32 * 1.8 };
            let (oh, fh) = (half(own_w[t]), half(foe_w[t]));
            let (arena, size) = (self.arena, self.walls.size());
            let cmd = &mut self.brain.command[t];
            (cmd.own_half, cmd.foe_half) = (oh, fh);
            // Around the end of their line, on whichever side is open.
            let big = fds[t].len() >= FLANK_ARMY;
            if cmd.side == 0.0 {
                cmd.side = if t % 2 == 0 { 1.0 } else { -1.0 };
            }
            let (across, foe_mid, mut side) = (cmd.axis.perp(), cmd.foe_mid, cmd.side);
            let at = |side: f32| foe_mid + across * side * (fh + FLANK_WIDE);
            // As far as it knows.
            let open = |p: Vec2| {
                p.cmpge(Vec2::ZERO).all()
                    && p.cmplt(Vec2::splat(size)).all()
                    && !super::super::terrain::outside(arena, p)
                    && !blocks_move(self.beliefs.at(&self.walls, p, 1 << t))
            };
            let mut flank = None;
            if big {
                // Around the end it knows to be weaker, if it's clearly so.
                let held = |side: f32| self.believed_strength(t, at(side), 2);
                if held(-side) * 1.5 < held(side) {
                    side = -side;
                }
                if let Some(s) = [side, -side].into_iter().find(|&s| open(at(s))) {
                    (side, flank) = (s, Some(at(s)));
                }
            }
            let cmd = &mut self.brain.command[t];
            (cmd.side, cmd.flank) = (side, flank);
        }
        self.give_roles();
    }

    /// `t` keeps a reserve: its blocks furthest from the enemy, of those to
    /// throw into a fight, until they make up its share of the army's blocks.
    fn keep_blocks_back(&mut self, t: usize) {
        let mine = |q: &Squad| q.team as usize == t && !q.broken && q.count > 0;
        let all: u32 = self.squads.iter().filter(|q| mine(q)).map(|q| q.count).sum();
        let mut back: Vec<(u16, usize)> = self.squads.iter().enumerate().filter(|(_, q)| mine(q) && reserve_kind(q.kind)).map(|(k, q)| (q.fd, k)).collect();
        // Furthest back first (the same every run).
        back.sort_unstable_by(|a, b| b.cmp(a));
        let mut kept = 0;
        for (_, k) in back {
            let q = &mut self.squads[k];
            if (kept + q.count) as f32 > all as f32 * RESERVE_SHARE * 1.3 {
                continue;
            }
            kept += q.count;
            q.reserve = true;
            if kept as f32 >= all as f32 * RESERVE_SHARE {
                break;
            }
        }
    }

    /// What each side has where, for the odds, and where each has enemies
    /// near; and what each makes of the enemy (`dt`: since it last looked).
    pub(super) fn weigh(&mut self, dt: f32) {
        let w = self.walls.w;
        self.brain.fit(w);
        let b = &mut self.brain;
        let (cw, cells) = (b.cw, b.cw * b.cw);
        if cells == 0 {
            return;
        }
        let teams = self.present;
        for t in (0..MAX_TEAMS).filter(|t| (teams | b.weighed) & (1 << t) != 0) {
            b.raw[t * cells..(t + 1) * cells].fill(0.0);
            b.power[t * cells..(t + 1) * cells].fill(0.0);
            b.eye[t * cells..(t + 1) * cells].fill(NONE);
        }
        b.weighed = teams;
        // Who's in each cell at all (flags and barracks too, but not an
        // empty carrier, which is nothing to anyone).
        let mut here = vec![0u8; cells];
        for (i, u) in self.units.iter().enumerate() {
            let c = b.coarse(u.pos);
            let k = u.team as usize * cells + c;
            b.raw[k] += worth(u);
            if !u.empty_carrier() {
                here[c] |= 1 << u.team;
                if u.kind != Kind::Flag {
                    b.eye[k] = i as u32;
                }
            }
        }
        for t in (0..MAX_TEAMS).filter(|t| teams & (1 << t) != 0) {
            let s = t * cells..(t + 1) * cells;
            box_sum(&b.raw[s.clone()], &mut b.tmp, &mut b.power[s], cw, 2);
        }
        let (raw, power, all) = (&b.raw, &b.power, &mut b.all);
        // Everyone around each cell, and who in it can fight.
        let mut armed = vec![0u8; cells];
        all.par_iter_mut().zip(armed.par_iter_mut()).enumerate().with_min_len(256).for_each(|(c, (a, h))| {
            *a = 0.0;
            for t in (0..MAX_TEAMS).filter(|t| teams & (1 << t) != 0) {
                *a += power[t * cells + c];
                *h |= ((raw[t * cells + c] > 0.0) as u8) << t;
            }
        });
        // Each side has enemies near if any other side is.
        b.near = spread(&armed, cw, NEAR_CELLS + 2);
        b.near.par_iter_mut().with_min_len(1024).for_each(|n| {
            *n = match n.count_ones() {
                0 => 0,
                1 => !*n,
                _ => 0xFF,
            }
        });
        b.sight = spread(&here, cw, SIGHT_CELLS);
        // Each side's picture of the enemy: as it is wherever its troops can
        // see it (close enough, with no wall or forest in the way), as it was
        // elsewhere, fading.
        let fade = 0.5f32.powf(dt / REMEMBER);
        let forget = |p: &mut f32| *p = if *p * fade < FAINT { 0.0 } else { *p * fade };
        let (units, walls, foes) = (&self.units, &self.walls, &self.foes);
        let Brain { raw, sight, aware, eye, picture, strength, foe_seen, .. } = b;
        let k = CELL * COARSE as f32;
        for t in 0..MAX_TEAMS {
            let pic = &mut picture[t * cells..(t + 1) * cells];
            if teams & (1 << t) == 0 {
                pic.fill(0.0);
                (strength[t], foe_seen[t]) = (0.0, 0.0);
                continue;
            }
            let enemies = aware[t] & foes[t];
            let (eye, eyes) = (&*eye, &eye[t * cells..(t + 1) * cells]);
            pic.par_iter_mut().enumerate().with_min_len(512).for_each(|(c, p)| {
                if sight[c] & (1 << t) == 0 {
                    forget(p);
                    return;
                }
                // What's there now, and someone there to look at.
                let mut now = 0.0;
                let mut at = None;
                for e in (0..MAX_TEAMS).filter(|e| enemies & (1 << e) != 0) {
                    now += raw[e * cells + c];
                    at = at.or(units.get(eye[e * cells + c] as usize).map(|u| u.pos));
                }
                if now == 0.0 && *p == 0.0 {
                    return;
                }
                let at = at.unwrap_or_else(|| (Vec2::new((c % cw) as f32, (c / cw) as f32) + 0.5) * k);
                if sees(walls, units, eyes, cw, c, at) {
                    *p = now;
                } else {
                    forget(p);
                }
            });
            (strength[t], foe_seen[t]) = (raw[t * cells..(t + 1) * cells].iter().sum(), pic.iter().sum());
        }
        // Where each side knows the enemy's fire reaches: as far as it has
        // been hit or shelled from, around wherever it has seen the enemy
        // or been fired on from.
        b.in_fire.fill(0);
        let lately = self.time - FIRED_MEMORY;
        for t in (0..MAX_TEAMS).filter(|&t| teams & (1 << t) != 0 && b.felt[t].max(b.shelled[t]) > 0.0) {
            let pic = &b.picture[t * cells..(t + 1) * cells];
            let from = &b.fired_from[t * cells..(t + 1) * cells];
            let near = within(|c| pic[c] > 0.0 || from[c] > lately, cw, (b.felt[t].max(b.shelled[t]) + OUT_OF_FIRE) / k);
            for (o, n) in b.in_fire.iter_mut().zip(near) {
                *o |= (n as u8) << t;
            }
        }
    }

    /// How strong `t` believes the enemy to be within `r` coarse cells of `p`.
    pub fn believed_strength(&self, t: usize, p: Vec2, r: i32) -> f32 {
        let b = &self.brain;
        let cells = b.cw * b.cw;
        if b.picture.len() < cells * MAX_TEAMS || cells == 0 {
            return 0.0;
        }
        let c = b.coarse(p);
        let (cx, cy) = ((c % b.cw) as i32, (c / b.cw) as i32);
        let last = b.cw as i32 - 1;
        let mut sum = 0.0;
        for y in (cy - r).max(0)..=(cy + r).min(last) {
            for x in (cx - r).max(0)..=(cx + r).min(last) {
                sum += b.picture[t * cells + y as usize * b.cw + x as usize];
            }
        }
        sum
    }

    /// Flankers and bodyguards.
    fn give_roles(&mut self) {
        // Bodyguards whose General is gone, and flankers with nowhere to go,
        // back in line; one in so many loose line troops of a big army goes
        // around the flank.
        let flanks: [bool; MAX_TEAMS] = std::array::from_fn(|t| self.brain.command[t].flank.is_some());
        let reserve: [bool; MAX_TEAMS] = std::array::from_fn(|t| self.brain.command[t].reserve);
        let (generals, squads) = (&self.brain.generals, &self.squads);
        self.units.par_chunks_mut(CHUNK).for_each(|units| {
            for u in units {
                let (flank, reserve) = (flanks[u.team as usize], reserve[u.team as usize]);
                if u.role == ROLE_GUARD && !generals.contains(&u.lead) {
                    (u.role, u.lead) = (ROLE_LINE, NONE);
                }
                if u.role == ROLE_FLANK && !flank {
                    u.role = ROLE_LINE;
                }
                // Sent in, or its block was.
                if u.role == ROLE_RESERVE && (!reserve || squads.get(u.squad as usize).is_some_and(|q| !q.reserve)) {
                    u.role = ROLE_LINE;
                }
                if reserve && in_line(u) {
                    let kept = match squads.get(u.squad as usize) {
                        Some(q) => q.reserve,
                        None => (u.seed / 7) % RESERVE_ONE_IN == 0 && reserve_kind(u.kind),
                    };
                    if kept {
                        u.role = ROLE_RESERVE;
                    }
                }
                if flank && u.seed % FLANK_ONE_IN == 0 && u.squad == NONE && in_line(u) && (!u.kind.stats().melee || u.kind == Kind::Swordsman) {
                    u.role = ROLE_FLANK;
                }
            }
        });
        // Blocks of a side that has sent its reserve in.
        for q in &mut self.squads {
            if q.reserve && !self.brain.command[q.team as usize].reserve {
                q.reserve = false;
            }
        }
        if self.brain.generals.is_empty() {
            return;
        }
        // Bodyguards still with their General.
        let mut kept: HashMap<u32, usize> = HashMap::new();
        for u in self.units.iter().filter(|u| u.role == ROLE_GUARD) {
            *kept.entry(u.lead).or_default() += 1;
        }
        for g in self.brain.generals.clone() {
            let gu = self.units[g as usize];
            let mut have = kept.get(&g).copied().unwrap_or(0);
            if have >= GUARDS {
                continue;
            }
            let mut picks = Vec::new();
            self.tgrid.best_by(
                &self.units,
                gu.pos,
                GUARD_PICK,
                1 << gu.team,
                false,
                |_, d2| d2,
                |j, _| {
                    let o = &self.units[j as usize];
                    let ok = o.kind.is_fighter() && !o.kind.stats().melee && !o.kind.is_vehicle() && o.role != ROLE_GUARD && o.squad == NONE && o.flag == NONE && o.ride == NONE;
                    if ok && have + picks.len() < GUARDS {
                        picks.push(j);
                    }
                    if have + picks.len() >= GUARDS { Verdict::GiveUp } else { Verdict::No }
                },
            );
            for j in picks {
                let o = &mut self.units[j as usize];
                (o.role, o.lead) = (ROLE_GUARD, g);
                have += 1;
            }
        }
    }

    /// Where flanking groups head, for their flow field; and the extra route
    /// costs: where the army crowds, and where it has been dying.
    pub(super) fn mark_brain_goals(&mut self, want: u64) {
        let w = self.walls.w;
        if (want >> TO_FLANK) & 0xFF != 0 {
            self.brain.flank_occ.clear();
            self.brain.flank_occ.resize(w * w, 0);
            for t in 0..MAX_TEAMS {
                let Some(p) = self.brain.command[t].flank else { continue };
                let (cx, cy) = Walls::cell_of(p);
                for dy in -3..=3 {
                    for dx in -3..=3 {
                        let (x, y) = (cx + dx, cy + dy);
                        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < w && dx * dx + dy * dy <= 9 {
                            self.brain.flank_occ[y as usize * w + x as usize] |= 1 << t;
                        }
                    }
                }
            }
        }
        let b = &mut self.brain;
        b.fit(w);
        let cells = b.cw * b.cw;
        let mut crowd = vec![0u16; cells * MAX_TEAMS];
        for u in &self.units {
            if !u.kind.is_static() {
                let k = u.team as usize * cells + b.coarse(u.pos);
                crowd[k] = crowd[k].saturating_add(1);
            }
        }
        for t in 0..MAX_TEAMS {
            let base = t * cells;
            if self.present & (1 << t) == 0 {
                continue;
            }
            for k in 0..cells {
                let crowded = (crowd[base + k] >= CROWDED) as u8;
                let deadly = (b.danger[base + k] / DANGER_STEP).min(2);
                b.cost[base + k] = crowded + deadly;
            }
        }
    }

    /// Fields the commanders need (bit each).
    pub(super) fn brain_fields(&self) -> u64 {
        let mut want = 0u64;
        for t in 0..MAX_TEAMS {
            let cmd = &self.brain.command[t];
            if cmd.flank.is_some() {
                want |= 1 << (TO_FLANK + t);
            }
            if (cmd.shaken > 0.0 || cmd.regroup) && self.present & (1 << t) != 0 {
                want |= 1 << (TO_SAFE + t);
            }
        }
        want
    }

    /// Loose troops far from the fighting fall in with others of their kind
    /// nearby, in blocks that march on together.
    pub(super) fn form_blocks(&mut self) {
        let mut buckets: HashMap<(u8, u8, i32, i32), Vec<u32>> = HashMap::new();
        for (i, u) in self.units.iter().enumerate() {
            let t = u.team as usize;
            if u.squad != NONE
                || !forms(u.kind)
                || u.flag != NONE
                || u.ride != NONE
                || u.target != NONE
                || u.idle < 3.0
                || !matches!(u.role, ROLE_LINE | ROLE_FLANKED)
                || u.mood != MOOD_STEADY
                || u.hp < u.kind.stats().hp * 0.5
            {
                continue;
            }
            let known = u.known() & self.foes[t];
            let Some(way) = self.flow.way(t, known, self.foes[t], u.pos) else { continue };
            let fd = self.flow.dist_at(way, u.pos);
            if fd == UNREACHABLE || fd < FORM_FAR {
                continue;
            }
            let key = (u.team, u.kind as u8, (u.pos.x / FORM_CELL).floor() as i32, (u.pos.y / FORM_CELL).floor() as i32);
            buckets.entry(key).or_default().push(i as u32);
        }
        let mut keys: Vec<_> = buckets.keys().copied().filter(|k| buckets[k].len() >= FORM_MIN).collect();
        if keys.is_empty() {
            return;
        }
        // The same every run.
        keys.sort_unstable();
        let first = self.next_group();
        for key in keys {
            let members = &buckets[&key];
            for chunk in members.chunks(FORM_MAX) {
                if chunk.len() >= FORM_MIN {
                    self.form_block(chunk, first + key.0 as u32);
                }
            }
        }
        // Blocks of a side formed together march as one, about their middle.
        let mut mids: HashMap<u32, (Vec2, u32)> = HashMap::new();
        for q in self.squads.iter().filter(|q| q.group >= first && !q.broken) {
            let m = mids.entry(q.group).or_default();
            (m.0, m.1) = (m.0 + q.pos, m.1 + 1);
        }
        for q in self.squads.iter_mut().filter(|q| q.group >= first && !q.broken) {
            let (sum, n) = mids[&q.group];
            q.station = q.pos - sum / n as f32;
        }
    }

    fn form_block(&mut self, members: &[u32], group: u32) {
        let u0 = self.units[members[0] as usize];
        let t = u0.team as usize;
        let mid = members.iter().map(|&i| self.units[i as usize].pos).sum::<Vec2>() / members.len() as f32;
        let known = members.iter().fold(0u8, |k, &i| k | self.units[i as usize].known()) & self.foes[t];
        let Some(way) = self.flow.way(t, known, self.foes[t], mid) else { return };
        let Some(facing) = self.flow.dir(way, mid, &self.walls) else { return };
        // Square to the army's front, unless the way there turns off it.
        let cmd = &self.brain.command[t];
        let facing = if cmd.led && facing.dot(cmd.axis) > 0.5 { cmd.axis } else { facing };
        let n = members.len();
        let sp = u0.kind.stats().radius * 3.2;
        // Wider than deep.
        let cols = ((n as f32 * 2.5).sqrt().ceil() as usize).clamp(1, n);
        let rows = n.div_ceil(cols);
        let right = -facing.perp();
        // Front row to the troops furthest forward, each row left to right.
        let mut order: Vec<u32> = members.to_vec();
        order.sort_by(|&a, &b| {
            let (pa, pb) = (self.units[a as usize].pos, self.units[b as usize].pos);
            pb.dot(facing).total_cmp(&pa.dot(facing)).then(a.cmp(&b))
        });
        let id = match self.squads.iter().position(|q| q.broken && q.count == 0) {
            Some(k) => k,
            None => {
                self.squads.push(Squad::default());
                self.squads.len() - 1
            }
        };
        let mut half = Vec2::ZERO;
        let r = u0.kind.stats().radius;
        for (row, line) in order.chunks_mut(cols).enumerate() {
            line.sort_by(|&a, &b| {
                let (pa, pb) = (self.units[a as usize].pos, self.units[b as usize].pos);
                pa.dot(right).total_cmp(&pb.dot(right)).then(a.cmp(&b))
            });
            let k = line.len();
            for (col, &i) in line.iter().enumerate() {
                let slot = right * (col as f32 - (k as f32 - 1.0) * 0.5) * sp - facing * (row as f32 - (rows as f32 - 1.0) * 0.5) * sp;
                half = half.max(slot.abs() + r);
                let u = &mut self.units[i as usize];
                (u.squad, u.slot) = (id as u32, slot);
            }
        }
        let vel = members.iter().map(|&i| self.units[i as usize].vel).sum::<Vec2>() / n as f32;
        self.squads[id] = Squad {
            kind: u0.kind,
            team: u0.team,
            group,
            pos: mid,
            vel,
            facing,
            station: Vec2::ZERO,
            half,
            spacing: sp,
            full: n as u32,
            count: n as u32,
            ..Squad::default()
        };
    }
}

// ---------------------------------------------------------------- in `think`

/// Calm down a little, and see how this troop is holding up.
pub(super) fn settle(c: &Ctx, u: &Unit, n: &mut Unit) {
    if !fears(u.kind) {
        (n.fear, n.mood) = (0.0, MOOD_STEADY);
        return;
    }
    if u.fear == 0.0 && u.mood == MOOD_STEADY {
        return;
    }
    let led = c.brain.steadied(u.pos, u.team);
    // Running for it, it takes a while to pull itself together; winning, not
    // long at all.
    let calm = if led { CALM_LED } else if u.mood == MOOD_BROKEN { CALM_BROKEN } else { CALM };
    let calm = calm * (1.0 - 0.6 * c.brain.grieving(u.team)) * heart(c.brain.odds(u.pos, u.team));
    n.fear = (n.fear - c.dt * calm).max(0.0);
    // Back to the wall: no running now.
    if u.mood == MOOD_DESPERATE {
        n.nerve -= c.dt;
        if n.nerve > 0.0 {
            return;
        }
        n.nerve = 0.0;
    }
    // A block in good order holds or breaks as one.
    let block = c.squads.get(u.squad as usize);
    let breaks = match block {
        Some(q) if !q.broken => n.fear >= BROKEN && q.fear >= BLOCK_BREAKS,
        Some(q) if q.routed => n.fear >= PINNED,
        _ => n.fear >= BROKEN,
    };
    if breaks {
        n.fear = n.fear.max(BROKEN);
    }
    let broken = breaks || (u.mood == MOOD_BROKEN && n.fear > RALLIED);
    n.mood = if broken && u.flag == NONE {
        MOOD_BROKEN
    } else if u.mood == MOOD_WOUNDED && u.hp < u.kind.stats().hp * MENDED && n.spot != NO_SPOT {
        MOOD_WOUNDED
    } else if n.fear >= PINNED {
        MOOD_PINNED
    } else {
        MOOD_STEADY
    };
    if n.mood == MOOD_BROKEN && n.squad != NONE {
        n.squad = NONE;
    }
}

/// Look for a medic (hurt) or cover (pinned or under fire). Run with targeting.
pub(super) fn look_around(i: usize, c: &Ctx, n: &mut Unit, toward: Option<Vec2>) {
    let u = &c.units[i];
    if !fears(u.kind) {
        return;
    }
    let s = u.kind.stats();
    let hurt = u.hp < s.hp * WOUNDED || (u.mood == MOOD_WOUNDED && u.hp < s.hp * MENDED);
    if hurt && n.mood != MOOD_BROKEN && u.kind != Kind::Medic && c.brain.medics & (1 << u.team) != 0 {
        // Guards don't leave their place for one far off.
        let reach = if u.flag == NONE { MEDIC_REACH } else { GUARD_MEDIC };
        let (j, _) = c.tgrid.nearest(c.units, u.pos, reach, 1 << u.team, false, |j, _| c.units[j as usize].kind == Kind::Medic);
        n.spot = if j == NONE { NO_SPOT } else { c.units[j as usize].pos };
        if j != NONE {
            n.mood = MOOD_WOUNDED;
        } else if n.mood == MOOD_WOUNDED {
            n.mood = MOOD_STEADY;
        }
        return;
    }
    if n.mood == MOOD_WOUNDED {
        n.mood = MOOD_STEADY;
    }
    // Cover: for a shooter pinned down, or in a firefight in the open. (Blades
    // can't fight from cover: pinned, they press on, slower.)
    let shooting = !s.melee && u.flags & F_ENGAGED != 0 && u.squad == NONE && u.flags & F_HOLD == 0;
    let wants = !s.melee && (n.mood == MOOD_PINNED || shooting);
    let Some(d) = toward.and_then(|p| (p - u.pos).try_normalize()).filter(|_| wants) else {
        n.spot = NO_SPOT;
        return;
    };
    if n.spot != NO_SPOT && c.walls.sandbag_cover(n.spot, d) {
        return;
    }
    // A shooter only looks around now and then; someone pinned down, at once.
    if n.mood != MOOD_PINNED && (c.tick / 16 + u.seed as u64) % 4 != 0 {
        return;
    }
    n.spot = find_cover(c, u.pos, d).unwrap_or(NO_SPOT);
}

/// The nearest spot within reach with sandbags or a half wall toward the
/// enemy, if any.
fn find_cover(c: &Ctx, p: Vec2, d: Vec2) -> Option<Vec2> {
    if c.walls.sandbag_cover(p, d) {
        return None;
    }
    // Anything low and solid around at all?
    let (cx, cy) = Walls::cell_of(p);
    let r = (COVER_REACH / CELL).ceil() as i32 + 2;
    let any = (-r..=r).any(|dy| (-r..=r).any(|dx| is_low_cover(c.walls.get(cx + dx, cy + dy))));
    if !any {
        return None;
    }
    let mut best: Option<(f32, Vec2)> = None;
    for ring in [2.0f32, 4.0, 6.0, COVER_REACH] {
        for k in 0..12 {
            let q = p + Vec2::from_angle(k as f32 * TAU / 12.0) * ring;
            if blocks_move(c.walls.at(q)) || !c.walls.sandbag_cover(q, d) || !squads::walkable(c.walls, p, q) {
                continue;
            }
            // Not further from the enemy than need be.
            let score = ring + (p - q).dot(d).max(0.0) * 0.5 + c.cgrid.at(Walls::cell_of(q).0, Walls::cell_of(q).1).len() as f32 * 2.0;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, q));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|b| b.1)
}

/// How a frightened or hurt troop moves, if that's what it does now; and
/// whether it still shoots.
pub(super) fn shaken(c: &Ctx, u: &Unit, n: &mut Unit, way: Option<usize>, fd: u16) -> Option<(Vec2, bool)> {
    let s = u.kind.stats();
    match n.mood {
        MOOD_BROKEN => {
            // Out of the enemy's reach, the way it came if that's the way
            // out; or, until it knows the way, just away from them.
            let safe = TO_SAFE + u.team as usize;
            let sd = c.flow.dist_at(safe, u.pos);
            if sd == 0 || (sd == UNREACHABLE && fd != UNREACHABLE && fd >= SAFE) {
                return Some((Vec2::ZERO, false));
            }
            let away = c
                .flow
                .dir(safe, u.pos, c.walls)
                .filter(|_| sd != UNREACHABLE)
                .or_else(|| way.and_then(|w| c.flow.dir(w, u.pos, c.walls)).map(|d| -d))
                .or_else(|| c.centroids[u.team as usize].and_then(|p| (p - u.pos).try_normalize()));
            match away {
                Some(d) => Some((d * s.speed, false)),
                None => {
                    // Nowhere to go.
                    cornered(n);
                    None
                }
            }
        }
        MOOD_WOUNDED if n.spot != NO_SPOT => {
            let to = n.spot - u.pos;
            let d = to.length();
            let v = if d < HEAL_REACH { Vec2::ZERO } else { to / d * s.speed * 0.9 };
            Some((v, true))
        }
        _ if n.spot != NO_SPOT && u.squad == NONE && fears(u.kind) => {
            // Into cover, still shooting.
            let to = n.spot - u.pos;
            let d = to.length();
            let v = if d < 0.6 { Vec2::ZERO } else { to / d * s.speed * (d / 2.0).min(1.0) };
            Some((v, true))
        }
        _ => None,
    }
}

/// Broken, it got nowhere this step from `was` toward `desired`: too long,
/// and it turns to fight.
pub(super) fn running(c: &Ctx, u: &Unit, n: &mut Unit, desired: Vec2) {
    if n.mood != MOOD_BROKEN {
        // (Nothing else that thinks this way counts with `rate`.)
        if n.rate != 0.0 && fears(u.kind) {
            n.rate = 0.0;
        }
        return;
    }
    let want = desired.length();
    let went = (n.pos - u.pos).length() / c.dt;
    n.rate = if want > 0.5 && went < want * STUCK_PACE { n.rate + c.dt } else { (n.rate - c.dt).max(0.0) };
    if n.rate > CORNERED {
        cornered(n);
    }
}

/// Fights it out, for a while.
fn cornered(n: &mut Unit) {
    (n.mood, n.nerve, n.rate, n.squad) = (MOOD_DESPERATE, FIGHT_ON, 0.0, NONE);
}

/// Pinned troops move slowly (blocks, as a whole).
#[inline]
pub(super) fn pace(n: &Unit) -> f32 {
    if n.mood == MOOD_PINNED && n.squad == NONE { PINNED_PACE } else { 1.0 }
}

/// How fast a block marches, for how scared its troops are.
#[inline]
pub fn block_pace(q: &Squad) -> f32 {
    if q.fear >= PINNED { PINNED_PACE } else { 1.0 }
}

/// Should this troop wait for the rest of its army before going on?
pub(super) fn waits(c: &Ctx, u: &Unit, fd: u16) -> bool {
    let cmd = &c.command()[u.team as usize];
    cmd.gathering() && fd != UNREACHABLE && fd < cmd.hold && u.flag == NONE
}

/// Vehicles keep with the infantry instead of driving out ahead of it;
/// but tanks go first against walls.
pub(super) fn ahead_of_infantry(c: &Ctx, u: &Unit, fd: u16) -> bool {
    let cmd = &c.command()[u.team as usize];
    cmd.led && fd != UNREACHABLE && (fd as f32) + 10.0 < cmd.front as f32 && u.kind.is_vehicle() && !(cmd.siege && u.kind == Kind::Tank)
}

/// A marching troop's way, bent to keep its place across the army's line so
/// the army spreads over the whole enemy line instead of funnelling onto the
/// nearest part of it.
pub(super) fn lane(c: &Ctx, u: &Unit, dir: Vec2, fd: u16) -> Vec2 {
    bend(&c.command()[u.team as usize], u.pos, dir, fd)
}

/// The same for anything at `p` of an army led by `cmd`.
pub fn bend(cmd: &Command, p: Vec2, dir: Vec2, fd: u16) -> Vec2 {
    if !cmd.led || fd < LANES_UNTIL || fd == UNREACHABLE || dir.dot(cmd.axis) < 0.5 || cmd.own_half < 1.0 {
        return dir;
    }
    let across = cmd.axis.perp();
    let mine = (p - cmd.own_mid).dot(across);
    let stretch = (cmd.foe_half / cmd.own_half).clamp(0.6, 1.6);
    let want = mine * stretch;
    let now = (p - cmd.foe_mid).dot(across);
    let side = ((want - now) / 25.0).clamp(-0.5, 0.5);
    (dir + across * side).normalize_or_zero()
}

/// Should a troop that goes through walls go straight through the one
/// ahead? When the way around it is a long one.
/// In a siege, tanks go straight through any wall ahead, so the army gets
/// in on a broad front instead of all through one gate.
pub(super) fn breaks_through(c: &Ctx, u: &Unit, fd: u16, known: u8) -> bool {
    let cmd = &c.command()[u.team as usize];
    // In a siege, bombers blow open walls a long way round too.
    if !(u.kind.breaks_walls() || (u.kind == Kind::Bomber && cmd.siege)) || fd == UNREACHABLE {
        return false;
    }
    let Some(at) = nearest_enemy_army(c.centroids, known, u.pos) else { return false };
    let d = at.distance(u.pos);
    let dir = (at - u.pos) / d.max(1e-3);
    let siege = cmd.siege && u.kind == Kind::Tank;
    (siege || fd as f32 > d * LONG_WAY + LONG_WAY_MORE) && !squads::walkable(c.walls, u.pos, u.pos + dir * d.min(BREACH_LOOK))
}

/// A way around this many times as long as straight there, and this much
/// longer, is a long one; and a wall this close ahead is worth going through.
pub(crate) const LONG_WAY: f32 = 1.25;
pub(crate) const LONG_WAY_MORE: f32 = 40.0;
pub(crate) const BREACH_LOOK: f32 = 60.0;

/// A flanker's way around, if it's still on it.
pub(super) fn flanking(c: &Ctx, u: &Unit, n: &mut Unit) -> Option<Vec2> {
    if u.role != ROLE_FLANK {
        return None;
    }
    let f = TO_FLANK + u.team as usize;
    // Not before the army goes.
    if c.flow.ready & (1 << f) == 0 || c.command()[u.team as usize].gathering() {
        return None;
    }
    let fd = c.flow.dist_at(f, u.pos);
    if fd == UNREACHABLE || fd <= FLANK_REACHED {
        n.role = ROLE_FLANKED;
        return None;
    }
    c.flow.dir(f, u.pos, c.walls)
}

/// Where the General goes: behind his army's front, backing off from anyone
/// who gets close.
pub(super) fn general_move(c: &Ctx, u: &Unit, tgt: u32, route: Option<Vec2>, fd: u16) -> Vec2 {
    let s = u.kind.stats();
    if let Some(e) = c.units.get(tgt as usize).filter(|e| e.team != u.team) {
        let d = e.pos - u.pos;
        if d.length_squared() < 15.0 * 15.0 {
            return -d.normalize_or_zero() * s.speed;
        }
    }
    let cmd = &c.command()[u.team as usize];
    if cmd.led && fd != UNREACHABLE {
        let want = cmd.front as f32 + GENERAL_BACK;
        let fd = fd as f32;
        if let Some(r) = route {
            if fd < want - 8.0 {
                return -r * s.speed * 0.8;
            }
            if fd > want + 8.0 {
                return r * s.speed;
            }
        }
        return Vec2::ZERO;
    }
    // No army to lead from behind: keep with whoever there is.
    let Some(mid) = c.centroids[u.team as usize] else { return Vec2::ZERO };
    let to = mid - u.pos;
    if to.length_squared() > 15.0 * 15.0 { to.normalize_or_zero() * s.speed * 0.8 } else { Vec2::ZERO }
}

/// Where a bodyguard stands: around its General, more of them on the enemy's
/// side. None if it has no General to guard.
pub(super) fn guard_move(c: &Ctx, u: &Unit) -> Option<Vec2> {
    if u.role != ROLE_GUARD {
        return None;
    }
    let g = c.units.get(u.lead as usize).filter(|g| g.kind == Kind::General && g.team == u.team)?;
    let cmd = &c.command()[u.team as usize];
    let front = if cmd.led { cmd.axis } else { g.dir };
    let a = ((u.seed % 6) as f32 - 2.5) * 0.75;
    let at = g.pos + Vec2::from_angle(a).rotate(front) * GUARD_RING;
    let to = at - u.pos;
    let d = to.length();
    let s = u.kind.stats();
    Some(if d < 1.0 { g.vel.clamp_length_max(s.speed) } else { to / d * s.speed * (d / 3.0).min(1.0) + g.vel * 0.5 })
}

/// Enemies a troop would rather go after than whatever is nearest: their
/// General, above all, and anyone close to its own. With what going after
/// each costs, on the same scale as the targeting (a squared distance, made
/// shorter). (Not part of the usual search, which has to see costs no
/// shorter than distances.)
pub(super) fn top_targets(c: &Ctx, u: &Unit, reach: f32, enemies: u8, mut each: impl FnMut(u32, f32, f32)) {
    if c.brain.generals.is_empty() {
        return;
    }
    for &g in &c.brain.generals {
        let o = &c.units[g as usize];
        let d2 = o.pos.distance_squared(u.pos);
        if enemies & (1 << o.team) != 0 && d2 < reach * reach {
            each(g, d2, d2 * TOP * TOP);
        }
    }
    // Anyone after our General.
    if !c.brain.steadied(u.pos, u.team) {
        return;
    }
    for &g in &c.brain.generals {
        let o = &c.units[g as usize];
        if o.team != u.team || o.pos.distance_squared(u.pos) > AURA * AURA {
            continue;
        }
        let (j, _) = c.tgrid.nearest(c.units, o.pos, THREAT, enemies, false, |_, _| true);
        if let Some(e) = c.units.get(j as usize) {
            let d2 = e.pos.distance_squared(u.pos);
            if d2 < reach * reach {
                each(j, d2, d2 * SAVE * SAVE);
            }
        }
    }
}

/// Going after the enemy General counts as if he were this share of the
/// way off; an enemy this close to its own General, this share.
const TOP: f32 = 0.3;
const SAVE: f32 = 0.6;
const THREAT: f32 = 25.0;

/// Which way a melee troop goes at its target: around to its own side of it
/// (each troop to a side of its own, as seen from its army), so they
/// surround it rather than queue up. Zero once there. Only in an army.
pub(super) fn surround(c: &Ctx, u: &Unit, tu: &Unit, dirv: Vec2, d: f32) -> Vec2 {
    // Sides as seen from where its army comes from, which stay put (a troop's
    // own bearing turns as it goes round, and it would go round forever).
    let cmd = &c.command()[u.team as usize];
    if d > 25.0 || !cmd.led {
        return dirv;
    }
    let home = -cmd.axis;
    let a = ((u.seed % 9) as f32 - 4.0) * 0.4;
    let reach = u.kind.stats().radius + tu.kind.stats().radius + 0.8;
    let at = tu.pos + Vec2::from_angle(a).rotate(home) * reach;
    let to = at - u.pos;
    let l = to.length();
    if l < 0.6 {
        Vec2::ZERO
    } else if l > d + 1.0 {
        // Its spot is on the far side: around, not through.
        (to / l + dirv.perp() * dirv.perp().dot(to / l).signum()).normalize_or_zero()
    } else {
        to / l
    }
}

impl Ctx<'_> {
    #[inline]
    pub(super) fn command(&self) -> &[Command; MAX_TEAMS] {
        &self.brain.command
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

    fn army(w: &mut World, kind: Kind, team: u8, at: Vec2, cols: usize, rows: usize, facing: Vec2) {
        for k in 0..cols * rows {
            let p = at + Vec2::new((k / cols) as f32 * 2.2 * -facing.x, (k % cols) as f32 * 2.2 - cols as f32 * 1.1);
            w.spawn(kind, team, p, facing);
        }
    }

    fn first(w: &World, kind: Kind, team: u8) -> Option<usize> {
        w.units.iter().position(|u| u.kind == kind && u.team == team)
    }

    #[test]
    fn the_general_kills_a_rifleman_with_one_shot() {
        let mut w = World::new();
        w.spawn(Kind::General, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(322.0, 300.0), -Vec2::X);
        w.units[1].cooldown = 1e9;
        for _ in 0..600 {
            w.step(1.0 / 60.0);
            if let Some(t) = first(&w, Kind::Infantry, 1) {
                let hp = w.units[t].hp;
                assert!(hp >= Kind::Infantry.stats().hp, "wounded, not killed: {hp}");
            }
        }
        assert!(first(&w, Kind::Infantry, 1).is_none(), "should be dead");
        assert_eq!(w.kills[0], 1);
    }

    #[test]
    fn the_general_leads_from_behind_with_a_bodyguard() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 500.0), 20, 3, Vec2::X);
        w.spawn(Kind::General, 0, Vec2::new(340.0, 500.0), Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(700.0, 500.0), 20, 3, -Vec2::X);
        run(&mut w, 20.0);
        let g = first(&w, Kind::General, 0).unwrap();
        let gp = w.units[g].pos;
        let fd = w.flow.dist_at(0, gp) as f32;
        let front = w.brain.command[0].front as f32;
        assert!(fd > front + 20.0, "General {fd} from the enemy, his front {front}");
        let guards: Vec<&Unit> = w.units.iter().filter(|u| u.role == ROLE_GUARD && u.lead == g as u32).collect();
        assert_eq!(guards.len(), GUARDS);
        assert!(guards.iter().all(|u| u.pos.distance(gp) < 15.0), "guards stay close");
    }

    #[test]
    fn the_enemy_goes_for_the_general_first() {
        let mut w = World::new();
        w.place_intel = true;
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 300.0), 10, 1, Vec2::X);
        // Closer to them: a rifleman. Further: the General.
        w.spawn(Kind::Infantry, 1, Vec2::new(330.0, 300.0), -Vec2::X);
        w.spawn(Kind::General, 1, Vec2::new(345.0, 300.0), -Vec2::X);
        for u in &mut w.units {
            u.cooldown = 1e9;
        }
        run(&mut w, 0.5);
        let g = first(&w, Kind::General, 1).unwrap() as u32;
        let on = w.units.iter().filter(|u| u.team == 0 && u.target == g).count();
        assert!(on >= 8, "{on} of 10 after the General");
    }

    #[test]
    fn medics_see_to_the_general_first() {
        let mut w = World::new();
        w.spawn(Kind::Medic, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 0, Vec2::new(305.0, 300.0), Vec2::X);
        w.spawn(Kind::General, 0, Vec2::new(315.0, 300.0), Vec2::X);
        w.units[1].hp = 40.0;
        w.units[2].hp = 200.0;
        run(&mut w, 0.5);
        assert_eq!(w.units[0].target, 2, "the General first");
    }

    #[test]
    fn near_misses_pin_troops_but_it_takes_losses_to_break_them() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 300.0), 4, 2, Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        w.step(1.0 / 60.0);
        let at = w.units[0].pos;
        for _ in 0..100 {
            w.scare(at, MISS_REACH, 1, MISS_FEAR, MISS_MOST);
        }
        w.step(1.0 / 60.0);
        let u = w.units[0];
        assert!(u.fear < BROKEN && u.mood == MOOD_PINNED, "fear {} mood {}", u.fear, u.mood);
        for _ in 0..8 {
            w.scare(at, DEATH_REACH, 1, DEATH_FEAR * 2.0, MOST);
        }
        w.step(1.0 / 60.0);
        assert_eq!(w.units[0].mood, MOOD_BROKEN);
        // They pull themselves together in time.
        run(&mut w, 25.0);
        assert!(w.units.iter().filter(|u| u.team == 0).all(|u| u.mood != MOOD_BROKEN));
    }

    #[test]
    fn broken_troops_fall_back_from_the_enemy() {
        let mut w = World::new();
        w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(360.0, 300.0), -Vec2::X);
        w.units[1].cooldown = 1e9;
        w.step(1.0 / 60.0);
        w.units[0].fear = 1.9;
        run(&mut w, 3.0);
        assert!(w.units[0].pos.x < 295.0, "ran back to {}", w.units[0].pos);
    }

    #[test]
    fn a_general_steadies_the_troops_around_him() {
        let fear = |general: bool| {
            let mut w = World::new();
            w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
            if general {
                w.spawn(Kind::General, 0, Vec2::new(310.0, 300.0), Vec2::X);
            }
            w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 900.0), -Vec2::X);
            w.step(1.0 / 60.0);
            w.scare(Vec2::new(300.0, 300.0), DEATH_REACH, 1, 0.5, MOST);
            w.units[0].fear
        };
        assert!(fear(true) < fear(false) * 0.5);
    }

    #[test]
    fn losing_the_general_shakes_his_side_for_a_while() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 300.0), 4, 2, Vec2::X);
        w.spawn(Kind::General, 0, Vec2::new(290.0, 302.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        w.step(1.0 / 60.0);
        let g = first(&w, Kind::General, 0).unwrap();
        w.units[g].hp = 0.0;
        w.step(1.0 / 60.0);
        let near: Vec<&Unit> = w.units.iter().filter(|u| u.team == 0 && u.kind == Kind::Infantry).collect();
        assert!(near.iter().all(|u| u.fear >= PINNED), "all pinned by it");
        // The same scare hits harder while they're still reeling.
        let jolt = |w: &mut World| {
            let i = first(w, Kind::Infantry, 0).unwrap();
            let before = w.units[i].fear;
            w.scare(w.units[i].pos, DEATH_REACH, 1, 0.05, MOST);
            w.units[i].fear - before
        };
        w.step(1.0 / 60.0);
        let reeling = jolt(&mut w);
        run(&mut w, GRIEF + 5.0);
        assert_eq!(w.brain.grieving(0), 0.0);
        assert!(w.units.iter().filter(|u| u.team == 0).all(|u| u.mood == MOOD_STEADY), "and over it in time");
        let after = jolt(&mut w);
        assert!(after > 0.0 && reeling > after * 1.8, "{reeling} vs {after}");
    }

    #[test]
    fn the_badly_wounded_go_to_a_medic() {
        let mut w = World::new();
        w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 300.0), Vec2::X);
        w.spawn(Kind::Medic, 0, Vec2::new(250.0, 300.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(900.0, 900.0), -Vec2::X);
        w.units[0].hp = 20.0;
        run(&mut w, 4.0);
        assert_eq!(w.units[0].mood, MOOD_WOUNDED);
        assert!(w.units[0].pos.distance(w.units[1].pos) < 30.0, "went toward the medic");
        run(&mut w, 30.0);
        assert!(w.units[0].hp > 70.0 && w.units[0].mood == MOOD_STEADY);
    }

    #[test]
    fn leaders_wait_for_the_rest_of_the_army() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(200.0, 500.0), 15, 3, Vec2::X);
        // Fast troops far out in front.
        army(&mut w, Kind::Swordsman, 0, Vec2::new(300.0, 500.0), 10, 1, Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(800.0, 500.0), 15, 3, -Vec2::X);
        run(&mut w, 0.5);
        assert!(w.brain.command[0].gathering());
        let x = |w: &World| w.units.iter().filter(|u| u.kind == Kind::Swordsman).map(|u| u.pos.x).fold(0.0, f32::max);
        let at = x(&w);
        run(&mut w, 8.0);
        assert!(x(&w) < at + 8.0, "swordsmen went from {at} to {}", x(&w));
        // Then on together.
        run(&mut w, 30.0);
        assert!(!w.brain.command[0].gathering());
        assert!(x(&w) > at + 30.0);
    }

    #[test]
    fn loose_troops_fall_into_marching_blocks() {
        let mut w = World::new();
        for k in 0..30 {
            w.spawn(Kind::Infantry, 0, Vec2::new(300.0 + (k % 6) as f32 * 3.0, 500.0 + (k / 6) as f32 * 3.0), Vec2::X);
        }
        w.spawn(Kind::Infantry, 1, Vec2::new(800.0, 500.0), -Vec2::X);
        run(&mut w, 5.0);
        let blocked = w.units.iter().filter(|u| u.team == 0 && u.squad != NONE).count();
        assert!(blocked >= 25, "{blocked} in blocks");
        // ...and break up to fight.
        run(&mut w, 120.0);
        assert!(w.team_total(1) == 0);
    }

    #[test]
    fn a_big_army_sends_some_around_the_flank() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 500.0), 20, 4, Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(700.0, 500.0), 10, 2, -Vec2::X);
        for u in w.units.iter_mut().filter(|u| u.team == 1) {
            u.cooldown = 1e9;
        }
        run(&mut w, 1.0);
        let flank = w.brain.command[0].flank.expect("a flank to go around");
        let enemy = w.centroids[1].unwrap();
        assert!((flank.y - enemy.y).abs() > 40.0, "around the side: {flank} by {enemy}");
        let sent: Vec<usize> = (0..w.units.len()).filter(|&k| w.units[k].role == ROLE_FLANK).collect();
        assert!((8..=30).contains(&sent.len()), "{} sent", sent.len());
        run(&mut w, 12.0);
        // Out wide, toward that side.
        let side = (flank.y - enemy.y).signum();
        let off = |f: &dyn Fn(&Unit) -> bool| {
            let v: Vec<f32> = w.units.iter().filter(|u| u.team == 0 && f(u)).map(|u| (u.pos.y - 500.0) * side).collect();
            v.iter().sum::<f32>() / v.len().max(1) as f32
        };
        let (out, rest) = (off(&|u| u.role == ROLE_FLANK), off(&|u| u.role == ROLE_LINE));
        assert!(out > rest + 15.0, "flankers {out} m out, the rest {rest}");
    }

    #[test]
    fn flankers_that_come_on_the_enemy_fight_instead_of_going_on_round() {
        // Going on round, they lost sight of them, turned back to them, and
        // round again: back and forth on the spot.
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 500.0), 20, 4, Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(700.0, 500.0), 10, 2, -Vec2::X);
        run(&mut w, 1.0);
        let k = (0..w.units.len()).find(|&k| w.units[k].role == ROLE_FLANK).expect("a flanker");
        let at = w.units[k].pos;
        assert!(w.spawn(Kind::Infantry, 1, at + Vec2::new(30.0, 0.0), -Vec2::X));
        let e = w.units.last_mut().unwrap();
        (e.hp, e.cooldown) = (1e6, 1e9);
        run(&mut w, 1.0);
        assert_ne!(w.units[k].role, ROLE_FLANK, "still flanking with the enemy in sight");
    }

    #[test]
    fn a_garrison_behind_walls_is_unknown_until_seen() {
        use crate::sim::Tile;
        let mut w = World::new();
        // A walled yard 90 m east with some of the enemy in it, and as many
        // of them out in the open 90 m south.
        let yard = Vec2::new(590.0, 500.0);
        let r = 20.0;
        let (a, b, c, d) = (yard + Vec2::new(-r, -r), yard + Vec2::new(r, -r), yard + Vec2::new(r, r), yard + Vec2::new(-r, r));
        for (p, q) in [(a, b), (b, c), (c, d), (d, a)] {
            w.walls.paint_line(p, q, 1.0, Tile::Wall);
        }
        army(&mut w, Kind::Infantry, 1, yard, 5, 5, -Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(500.0, 590.0), 5, 5, -Vec2::Y);
        army(&mut w, Kind::Infantry, 0, Vec2::new(500.0, 500.0), 5, 2, Vec2::X);
        for u in &mut w.units {
            u.omni = true;
        }
        run(&mut w, 0.5);
        assert!(w.believed_strength(0, Vec2::new(500.0, 590.0), 1) > 0.0, "didn't see the ones in the open");
        assert_eq!(w.believed_strength(0, yard, 1), 0.0, "saw through the wall");
        // A gap in the near wall: there they are.
        w.walls.paint_line(Vec2::new(570.0, 488.0), Vec2::new(570.0, 512.0), 1.0, Tile::Empty);
        run(&mut w, 0.5);
        assert!(w.believed_strength(0, yard, 1) > 0.0, "didn't see in through the gap");
    }

    #[test]
    fn a_big_army_keeps_a_reserve_back_and_sends_it_in() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(250.0, 500.0), 30, 5, Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(560.0, 500.0), 25, 3, -Vec2::X);
        for u in &mut w.units {
            u.omni = true;
        }
        // Not before it has seen what it's up against.
        run(&mut w, 2.0);
        assert!(!w.brain.command[0].reserve, "kept a reserve sight unseen");
        for _ in 0..60 {
            run(&mut w, 0.5);
            if w.brain.command[0].reserve {
                break;
            }
        }
        assert!(w.brain.command[0].reserve, "no reserve");
        run(&mut w, 0.5);
        let kept = w.units.iter().filter(|u| u.role == ROLE_RESERVE).count();
        assert!((15..=40).contains(&kept), "{kept} kept back");
        // Once the fight is on (from the first hits, a while before the lines
        // meet), it waits well behind the front.
        let mean = |w: &World, role: u8| {
            let v: Vec<f32> = w.units.iter().filter(|u| u.team == 0 && u.role == role).map(|u| u.pos.x).collect();
            v.iter().sum::<f32>() / v.len().max(1) as f32
        };
        let mut fought = false;
        for _ in 0..140 {
            run(&mut w, 0.5);
            if w.brain.command[0].fighting > 6.0 {
                fought = true;
                break;
            }
        }
        assert!(fought, "never came to a fight");
        let (line, reserve) = (mean(&w, ROLE_LINE), mean(&w, ROLE_RESERVE));
        assert!(line > reserve + 35.0, "reserve at {reserve}, line at {line}");
        // And in it goes before long.
        run(&mut w, COMMIT_AFTER + 2.0);
        assert!(!w.brain.command[0].reserve && w.units.iter().all(|u| u.role != ROLE_RESERVE), "never sent in");
    }

    #[test]
    fn a_failed_attack_falls_back_to_regroup_then_goes_again() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 500.0), 20, 3, Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(420.0, 500.0), 20, 2, -Vec2::X);
        for u in &mut w.units {
            (u.omni, u.hp) = (true, 1e6);
        }
        w.brain.command[0].since_regroup = 1e3;
        // Up to the enemy.
        for _ in 0..40 {
            run(&mut w, 0.5);
            if w.brain.command[0].front < CONTACT {
                break;
            }
        }
        assert!(w.brain.command[0].front < CONTACT, "never came to grips");
        // A third of the line breaks.
        for u in w.units.iter_mut().filter(|u| u.team == 0 && u.seed % 3 == 0) {
            u.fear = 2.0;
        }
        let x = |w: &World| {
            let v: Vec<f32> = w.units.iter().filter(|u| u.team == 0 && u.mood == MOOD_STEADY).map(|u| u.pos.x).collect();
            v.iter().sum::<f32>() / v.len().max(1) as f32
        };
        run(&mut w, 0.5);
        assert!(w.brain.command[0].regroup, "no regroup");
        let before = x(&w);
        run(&mut w, 4.0);
        assert!(x(&w) < before - 5.0, "steady troops stayed: {before} -> {}", x(&w));
        // Then at them again.
        run(&mut w, REGROUP_MAX + 1.0);
        assert!(!w.brain.command[0].regroup, "still regrouping");
    }

    #[test]
    fn against_walls_the_tanks_go_first_and_make_ways_in() {
        let mut w = World::new();
        // A walled yard, its gate toward the attackers.
        let (c, r) = (Vec2::new(620.0, 500.0), 35.0);
        let (a, b, d, e) = (c + Vec2::new(-r, -r), c + Vec2::new(r, -r), c + Vec2::new(r, r), c + Vec2::new(-r, r));
        // (And a screen inside it, so nobody sees in through it.)
        let screen = (c + Vec2::new(-r + 12.0, -10.0), c + Vec2::new(-r + 12.0, 10.0));
        for (p, q) in [(a, b), (b, d), (d, e), (e, c + Vec2::new(-r, 5.0)), (a, c + Vec2::new(-r, -5.0)), screen] {
            w.walls.paint_line(p, q, 1.0, crate::sim::Tile::Wall);
        }
        // The outer wall, in front of where they come from.
        let face = |w: &World| (230..270).filter(|&y| w.walls.tile[y * w.walls.w + Walls::cell_of(c - Vec2::X * r).0 as usize] == 1).count();
        let built = face(&w);
        // Holding it.
        assert!(w.place(Kind::Flag, 1, c + Vec2::new(20.0, 0.0), -Vec2::X));
        w.place_defend = true;
        for k in 0..20 {
            assert!(w.place(Kind::Infantry, 1, c + Vec2::new(14.0 + (k / 10) as f32 * 2.2, (k % 10) as f32 * 2.2 - 11.0), -Vec2::X));
        }
        w.place_defend = false;
        army(&mut w, Kind::Infantry, 0, Vec2::new(420.0, 500.0), 15, 2, Vec2::X);
        for k in 0..6 {
            w.spawn(Kind::Tank, 0, Vec2::new(440.0, 440.0 + k as f32 * 24.0), Vec2::X);
        }
        for u in &mut w.units {
            u.omni = true;
            if u.team == 1 {
                (u.cooldown, u.hp) = (1e9, 1e6);
            }
        }
        let mut siege = false;
        for _ in 0..200 {
            run(&mut w, 0.5);
            siege |= w.brain.command[0].siege;
        }
        assert!(siege, "never saw it was a siege");
        assert!(face(&w) + 2 <= built, "no way made in besides the gate: {} of {built} left", face(&w));
    }

    #[test]
    fn routes_go_around_where_the_army_has_been_dying() {
        let mut w = World::new();
        w.spawn(Kind::Infantry, 0, Vec2::new(300.0, 500.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(500.0, 500.0), -Vec2::X);
        w.step(1.0 / 60.0);
        // How much of the way there goes through where they've been dying.
        let through = |w: &World| {
            let mut p = Vec2::new(300.0, 504.0);
            let mut n = 0;
            for _ in 0..250 {
                let Some(d) = w.flow.dir(0, p, &w.walls) else { break };
                p += d;
                n += (p.x > 330.0 && p.x < 470.0 && (496.0..512.0).contains(&p.y)) as u32;
            }
            n
        };
        let before = through(&w);
        for x in (320..480).step_by(8) {
            for _ in 0..4 {
                w.mark_danger(Vec2::new(x as f32, 500.0), 0);
            }
        }
        w.flow.forget();
        w.step(1.0 / 60.0);
        let after = through(&w);
        assert!(after * 3 < before, "{before} m -> {after} m");
    }

    #[test]
    fn pinned_troops_get_behind_sandbags_nearby() {
        let mut w = World::new();
        w.walls.paint_line(Vec2::new(306.0, 490.0), Vec2::new(306.0, 510.0), 1.0, crate::sim::Tile::Sandbag);
        w.spawn(Kind::Infantry, 0, Vec2::new(297.0, 500.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(400.0, 500.0), -Vec2::X);
        for u in &mut w.units {
            u.cooldown = 1e9;
        }
        w.units[1].vel = Vec2::ZERO;
        w.step(1.0 / 60.0);
        w.units[0].fear = 0.95;
        run(&mut w, 3.0);
        let u = w.units[0];
        assert!(u.pos.x > 301.0 && w.walls.sandbag_cover(u.pos, Vec2::X), "at {}", u.pos);
    }

    #[test]
    fn broken_troops_leave_a_dead_end_the_way_they_came() {
        let mut w = World::new();
        // A yard with a gap in the west wall, the enemy in it too.
        let wall = crate::sim::Tile::Wall;
        let (x0, x1, y0, y1) = (300.0, 360.0, 470.0, 530.0);
        w.walls.paint_line(Vec2::new(x0, y0), Vec2::new(x1, y0), 1.0, wall);
        w.walls.paint_line(Vec2::new(x0, y1), Vec2::new(x1, y1), 1.0, wall);
        w.walls.paint_line(Vec2::new(x1, y0), Vec2::new(x1, y1), 1.0, wall);
        w.walls.paint_line(Vec2::new(x0, y0), Vec2::new(x0, 495.0), 1.0, wall);
        w.walls.paint_line(Vec2::new(x0, 505.0), Vec2::new(x0, y1), 1.0, wall);
        w.spawn(Kind::Infantry, 0, Vec2::new(330.0, 490.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(350.0, 520.0), -Vec2::X);
        w.units[1].cooldown = 1e9;
        w.step(1.0 / 60.0);
        w.units[0].fear = 1.9;
        run(&mut w, 15.0);
        let u = w.units[0];
        assert!(u.pos.x < 290.0, "still in the yard at {}", u.pos);
        assert_ne!(u.mood, MOOD_DESPERATE);
    }

    #[test]
    fn troops_with_nowhere_to_run_fight() {
        let mut w = World::new();
        // Shut in, the enemy in the only way out.
        let wall = crate::sim::Tile::Wall;
        for (a, b) in [((280.0, 480.0), (280.0, 520.0)), ((280.0, 480.0), (320.0, 480.0)), ((280.0, 520.0), (320.0, 520.0))] {
            w.walls.paint_line(Vec2::new(a.0, a.1), Vec2::new(b.0, b.1), 1.0, wall);
        }
        w.walls.paint_line(Vec2::new(320.0, 480.0), Vec2::new(320.0, 497.0), 1.0, wall);
        w.walls.paint_line(Vec2::new(320.0, 503.0), Vec2::new(320.0, 520.0), 1.0, wall);
        w.spawn(Kind::Infantry, 0, Vec2::new(290.0, 500.0), Vec2::X);
        w.spawn(Kind::Infantry, 1, Vec2::new(321.0, 500.0), -Vec2::X);
        (w.units[1].cooldown, w.units[1].hp) = (1e9, 1e6);
        w.step(1.0 / 60.0);
        w.units[0].fear = 1.9;
        let mut fought = false;
        for _ in 0..8 * 60 {
            w.step(1.0 / 60.0);
            let u = &w.units[0];
            fought |= u.mood == MOOD_DESPERATE && u.target == 1 && u.flags & F_ENGAGED != 0;
        }
        assert!(fought, "never turned to fight: mood {}", w.units[0].mood);
    }

    #[test]
    fn a_big_army_does_not_break_against_a_handful() {
        let mut w = World::new();
        army(&mut w, Kind::Infantry, 0, Vec2::new(300.0, 500.0), 40, 5, Vec2::X);
        army(&mut w, Kind::Infantry, 1, Vec2::new(520.0, 500.0), 10, 1, -Vec2::X);
        w.spawn(Kind::MgNest, 1, Vec2::new(540.0, 500.0), -Vec2::X);
        let mut worst = 0;
        for _ in 0..90 {
            run(&mut w, 1.0);
            let broken = w.units.iter().filter(|u| u.team == 0 && u.mood == MOOD_BROKEN).count();
            worst = worst.max(broken);
            if w.team_total(1) == 0 {
                break;
            }
        }
        assert_eq!(w.team_total(1), 0, "{} left", w.team_total(1));
        assert!(worst <= 10, "{worst} of 200 broke at once");
    }

    /// A walled yard with a gap on the west, a handful inside, and an army
    /// coming at the gap.
    fn yard(attackers: usize) -> World {
        let mut w = World::new();
        let wall = crate::sim::Tile::Wall;
        let (x0, x1, y0, y1) = (400.0, 470.0, 460.0, 540.0);
        w.walls.paint_line(Vec2::new(x0, y0), Vec2::new(x1, y0), 1.0, wall);
        w.walls.paint_line(Vec2::new(x0, y1), Vec2::new(x1, y1), 1.0, wall);
        w.walls.paint_line(Vec2::new(x1, y0), Vec2::new(x1, y1), 1.0, wall);
        w.walls.paint_line(Vec2::new(x0, y0), Vec2::new(x0, 494.0), 1.0, wall);
        w.walls.paint_line(Vec2::new(x0, 506.0), Vec2::new(x0, y1), 1.0, wall);
        for k in 0..8 {
            w.spawn(Kind::Infantry, 1, Vec2::new(455.0, 480.0 + k as f32 * 5.0), -Vec2::X);
        }
        w.spawn(Kind::MgNest, 1, Vec2::new(460.0, 500.0), -Vec2::X);
        let rows = attackers / 30;
        army(&mut w, Kind::Infantry, 0, Vec2::new(250.0, 500.0), 30, rows, Vec2::X);
        w
    }

    #[test]
    fn an_army_takes_a_yard_without_piling_up_in_it() {
        let mut w = yard(300);
        // Troops running nowhere, the most at once.
        let mut stuck = 0;
        for _ in 0..150 {
            run(&mut w, 1.0);
            let n = w.units.iter().filter(|u| u.team == 0 && u.mood == MOOD_BROKEN && u.vel.length() < 0.8 && w.flow.dist_at(TO_SAFE, u.pos) > 0).count();
            stuck = stuck.max(n);
            if w.team_total(1) == 0 {
                break;
            }
        }
        assert_eq!(w.team_total(1), 0, "{} defenders left", w.team_total(1));
        assert!(stuck <= 15, "{stuck} stuck at once");
        assert!(w.losses[0] < 120, "{} lost", w.losses[0]);
    }

    #[test]
    fn swordsmen_come_at_a_target_from_both_sides() {
        let mut w = World::new();
        // Something that stays put and doesn't hit back.
        w.spawn(Kind::MgNest, 1, Vec2::new(400.0, 300.0), -Vec2::X);
        (w.units[0].hp, w.units[0].cooldown) = (1e7, 1e9);
        // In single file, straight at it.
        army(&mut w, Kind::Swordsman, 0, Vec2::new(380.0, 301.1), 1, 12, Vec2::X);
        run(&mut w, 8.0);
        let t = Vec2::new(400.0, 300.0);
        let reach = Kind::MgNest.stats().radius + 3.0;
        let near: Vec<Vec2> = w.units.iter().filter(|u| u.kind == Kind::Swordsman && u.pos.distance(t) < reach).map(|u| u.pos - t).collect();
        let (above, below) = (near.iter().filter(|d| d.y > 1.0).count(), near.iter().filter(|d| d.y < -1.0).count());
        assert!(above >= 3 && below >= 3, "{above} above, {below} below, of {}", near.len());
    }
}
