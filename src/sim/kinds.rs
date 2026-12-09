//! Troop types and their combat stats.

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub enum Kind {
    #[default]
    Infantry = 0,
    Sniper = 1,
    Swordsman = 2,
    Heavy = 3,
    Medic = 4,
    Tank = 5,
}

pub struct Stats {
    pub name: &'static str,
    pub blurb: &'static str,
    pub hp: f32,
    /// Movement speed, m/s.
    pub speed: f32,
    /// Body radius, m.
    pub radius: f32,
    /// Attack range (edge to edge for melee), m.
    pub range: f32,
    /// How far the unit looks for targets, m.
    pub acquire: f32,
    pub damage: f32,
    /// Seconds between bursts.
    pub cooldown: f32,
    /// Shots per burst.
    pub burst: u8,
    /// Seconds between shots inside a burst.
    pub burst_interval: f32,
    /// Base hit chance at point blank.
    pub accuracy: f32,
    /// Fraction of incoming ranged damage ignored (half applies to melee).
    pub armor: f32,
    /// Projectile speed, m/s (0 for melee).
    pub bullet_speed: f32,
    pub melee: bool,
    /// HP healed per second (medics only).
    pub heal: f32,
    /// Damage dealt to walls when breaching.
    pub wall_damage: f32,
    /// Explosion radius of each shot, m (0 = no splash).
    pub splash: f32,
}

pub const KIND_COUNT: usize = 6;

pub static STATS: [Stats; KIND_COUNT] = [
    Stats {
        name: "Infantry",
        blurb: "Reliable rifleman. Medium range, steady fire.",
        hp: 100.0,
        speed: 3.6,
        radius: 0.45,
        range: 38.0,
        acquire: 48.0,
        damage: 24.0,
        cooldown: 1.1,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.55,
        armor: 0.0,
        bullet_speed: 280.0,
        melee: false,
        heal: 0.0,
        wall_damage: 12.0,
        splash: 0.0,
    },
    Stats {
        name: "Sniper",
        blurb: "Huge range, devastating single shots, slow to reload. Fragile.",
        hp: 70.0,
        speed: 3.0,
        radius: 0.45,
        range: 120.0,
        acquire: 125.0,
        damage: 95.0,
        cooldown: 3.6,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.88,
        armor: 0.0,
        bullet_speed: 520.0,
        melee: false,
        heal: 0.0,
        wall_damage: 25.0,
        splash: 0.0,
    },
    Stats {
        name: "Swordsman",
        blurb: "Armored melee shock trooper. Fast, tough, shreds up close.",
        hp: 170.0,
        speed: 5.2,
        radius: 0.5,
        range: 0.7,
        acquire: 45.0,
        damage: 40.0,
        cooldown: 0.8,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.85,
        armor: 0.25,
        bullet_speed: 0.0,
        melee: true,
        heal: 0.0,
        wall_damage: 30.0,
        splash: 0.0,
    },
    Stats {
        name: "Heavy",
        blurb: "LMG gunner. Slow and armored, sprays long bursts of fire.",
        hp: 240.0,
        speed: 2.5,
        radius: 0.6,
        range: 52.0,
        acquire: 60.0,
        damage: 13.0,
        cooldown: 1.5,
        burst: 8,
        burst_interval: 0.09,
        accuracy: 0.34,
        armor: 0.3,
        bullet_speed: 300.0,
        melee: false,
        heal: 0.0,
        wall_damage: 40.0,
        splash: 0.0,
    },
    Stats {
        name: "Medic",
        blurb: "Heals nearby wounded allies. Hangs back; carries a weak pistol.",
        hp: 90.0,
        speed: 3.9,
        radius: 0.45,
        range: 18.0,
        acquire: 20.0,
        damage: 9.0,
        cooldown: 1.2,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.4,
        armor: 0.0,
        bullet_speed: 240.0,
        melee: false,
        heal: 14.0,
        wall_damage: 6.0,
        splash: 0.0,
    },
    Stats {
        name: "Tank",
        blurb: "Armored cannon. Shells explode on impact; crushes sandbags and wire.",
        hp: 2200.0,
        speed: 2.4,
        radius: 1.6,
        range: 75.0,
        acquire: 85.0,
        damage: 170.0,
        cooldown: 4.2,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.7,
        armor: 0.8,
        bullet_speed: 170.0,
        melee: false,
        heal: 0.0,
        wall_damage: 260.0,
        splash: 4.0,
    },
];

impl Kind {
    pub const ALL: [Kind; KIND_COUNT] = [Kind::Infantry, Kind::Sniper, Kind::Swordsman, Kind::Heavy, Kind::Medic, Kind::Tank];

    pub fn from_u8(v: u8) -> Option<Kind> {
        Self::ALL.get(v as usize).copied()
    }

    #[inline]
    pub fn stats(self) -> &'static Stats {
        &STATS[self as usize]
    }

    pub fn name(self) -> &'static str {
        self.stats().name
    }
}
