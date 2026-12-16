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
    Rocket = 6,
    MortarNest = 7,
    MgNest = 8,
    Engineer = 9,
    Flash = 10,
    SuperRailgunner = 11,
    Shardbearer = 12,
    Barracks = 13,
    Bomber = 14,
    Scout = 15,
    Flag = 16,
    Zeus = 17,
    Shotgunner = 18,
    MgTruck = 19,
    MortarTruck = 20,
    Flamer = 21,
    Carrier = 22,
    General = 23,
    Railgunner = 24,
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
    /// Fraction of the target's armor ignored (anti-armor weapons).
    pub pierce: f32,
    /// Won't fire at targets closer than this, m.
    pub min_range: f32,
    /// Lobs shells: needs no line of sight and ignores cover.
    pub indirect: bool,
    /// Repair / build rate, HP per second (engineers only).
    pub repair: f32,
    /// Self-healing, HP per second.
    pub regen: f32,
}

pub const KIND_COUNT: usize = 25;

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
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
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
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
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
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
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
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    Stats {
        name: "Medic",
        blurb: "Heals wounded allies from a few meters away. Keeps close behind the front; weak pistol.",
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
        heal: 18.0,
        wall_damage: 6.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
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
        splash: 3.2,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    Stats {
        name: "Rocket Soldier",
        blurb: "Anti-armor rockets: wrecks tanks and nests, weak against infantry.",
        hp: 100.0,
        speed: 3.3,
        radius: 0.45,
        range: 80.0,
        acquire: 90.0,
        damage: 420.0,
        cooldown: 5.0,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.8,
        armor: 0.0,
        bullet_speed: 85.0,
        melee: false,
        heal: 0.0,
        wall_damage: 60.0,
        splash: 2.0,
        pierce: 0.85,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    Stats {
        name: "Mortar Nest",
        blurb: "Lobs shells over walls from long range. Can't move or fire up close.",
        hp: 800.0,
        speed: 0.0,
        radius: 1.15,
        range: 170.0,
        acquire: 175.0,
        damage: 150.0,
        cooldown: 5.5,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.45,
        armor: 0.5,
        bullet_speed: 75.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 5.0,
        pierce: 0.0,
        min_range: 28.0,
        indirect: true,
        repair: 0.0,
        regen: 0.0,
    },
    Stats {
        name: "MG Nest",
        blurb: "Fortified machine gun. Can't move; long bursts over a wide arc.",
        hp: 1100.0,
        speed: 0.0,
        radius: 1.15,
        range: 70.0,
        acquire: 75.0,
        damage: 15.0,
        cooldown: 1.1,
        burst: 14,
        burst_interval: 0.07,
        accuracy: 0.42,
        armor: 0.6,
        bullet_speed: 330.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    Stats {
        name: "Engineer",
        blurb: "Builds sandbags and walls, repairs defenses, tanks and nests.",
        hp: 100.0,
        speed: 3.7,
        radius: 0.45,
        range: 22.0,
        acquire: 26.0,
        damage: 11.0,
        cooldown: 1.1,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.45,
        armor: 0.0,
        bullet_speed: 260.0,
        melee: false,
        heal: 0.0,
        wall_damage: 30.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 70.0,
        regen: 0.0,
    },
    // Based on the TV Barry Allen: Mach 2 by the end of season one (~686 m/s),
    // super-speed punch flurries, thrown lightning, the "infinite mass punch",
    // phasing through solid walls, dodging bullets and an accelerated healing
    // factor. The special moves live in think_flash() (sim/world.rs).
    Stats {
        name: "Flash",
        blurb: "Speedster. Mach 2, punch flurries, thrown lightning, phases through walls, dodges bullets, heals fast.",
        hp: 300.0,
        speed: 686.0,
        radius: 0.42,
        range: 0.6,
        acquire: 400.0,
        damage: 110.0,
        cooldown: 0.05,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 1.0,
        armor: 0.0,
        bullet_speed: 0.0,
        melee: true,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 20.0,
    },
    // Id 11 was the Reaper's until presets version 8 (see presets::kind_of).
    // The same railgun on a steel robot with three times a tank's hull.
    Stats {
        name: "Super Railgunner",
        blurb: "Steel war robot with a railgun. Three tanks' worth of plating.",
        hp: 6600.0,
        speed: 3.4,
        radius: 0.6,
        range: 38.0,
        acquire: 48.0,
        damage: 80.0,
        cooldown: 2.5,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.65,
        armor: 0.0,
        bullet_speed: 4000.0,
        melee: false,
        heal: 0.0,
        wall_damage: 30.0,
        splash: 0.0,
        pierce: 1.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // Inspired by the Stormlight Archive. Charged plate weighs nothing to its
    // wearer and boosts strength and speed, so they sprint and lunge across the
    // field; it only cracks under heavy or repeated blows. The
    // blade cuts stone and steel, and passes through the living without a wound:
    // it severs the soul, so any clean hit on a person kills (see cleave()).
    // `damage` is what each swing does to vehicles and emplacements.
    Stats {
        name: "Shardbearer",
        blurb: "Weightless powered plate: sprints, lunges and shrugs off bullets. The blade kills any person in one strike and cuts steel and stone.",
        hp: 2600.0,
        speed: 8.5,
        radius: 0.7,
        range: 1.6,
        acquire: 60.0,
        damage: 600.0,
        cooldown: 0.7,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.9,
        armor: 0.97,
        bullet_speed: 0.0,
        melee: true,
        heal: 0.0,
        wall_damage: 5000.0,
        splash: 0.0,
        pierce: 1.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // A building, not a soldier: placed empty, it turns out one troop a second
    // of whatever type is dropped into it, until it is knocked down.
    Stats {
        name: "Barracks",
        blurb: "Turns out troops until it's destroyed.",
        hp: 4000.0,
        speed: 0.0,
        radius: 3.2,
        range: 0.0,
        acquire: 0.0,
        damage: 0.0,
        cooldown: 1.0,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.0,
        armor: 0.6,
        bullet_speed: 0.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // One attack: the vest. `range` is how close (edge to edge) they get
    // before setting it off; `damage` and `splash` describe the blast.
    Stats {
        name: "Suicide Bomber",
        blurb: "Sprints into the thickest part of the enemy line and blows up. If shot down on the way, the bombs go off on the spot.",
        hp: 120.0,
        speed: 7.5,
        radius: 0.45,
        range: 0.4,
        acquire: 70.0,
        damage: 320.0,
        cooldown: 1.0,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 1.0,
        armor: 0.1,
        bullet_speed: 0.0,
        melee: true,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 5.5,
        pierce: 0.3,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // Finds the enemy and runs back to tell its army; see scout_look() and
    // scout_move() in sim/world.rs. `acquire` is how far the binoculars see.
    Stats {
        name: "Scout",
        blurb: "Roams the map with binoculars, then runs back to tell its army where the enemy is. Weak pistol.",
        hp: 80.0,
        speed: 12.0,
        radius: 0.45,
        range: 20.0,
        acquire: 220.0,
        damage: 9.0,
        cooldown: 1.2,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.4,
        armor: 0.0,
        bullet_speed: 240.0,
        melee: false,
        heal: 0.0,
        wall_damage: 6.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // Never destroyed: at 0 HP it goes over to whoever did it, at full health.
    Stats {
        name: "Flag",
        blurb: "Knocked down, it goes back up in the attackers' color.",
        hp: 2500.0,
        speed: 0.0,
        radius: 0.9,
        range: 0.0,
        acquire: 0.0,
        damage: 0.0,
        cooldown: 1.0,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.0,
        armor: 0.0,
        bullet_speed: 0.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // The thunder god (see zeus.rs). `damage` and `splash` are what a
    // thunderbolt does where it lands.
    Stats {
        name: "Zeus",
        blurb: "God of thunder. Hurls bolts that jump from man to man, calls storms down on crowds and rides the lightning over walls.",
        hp: 5000.0,
        speed: 5.0,
        radius: 0.95,
        range: 95.0,
        acquire: 130.0,
        damage: 420.0,
        cooldown: 0.9,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 1.0,
        armor: 0.7,
        bullet_speed: 0.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 3.5,
        pierce: 0.6,
        min_range: 0.0,
        indirect: true,
        repair: 0.0,
        regen: 35.0,
    },
    // `damage` is per pellet. Where the pellets go is up to their spread, not
    // to `accuracy`; see buckshot() in sim/world.rs.
    Stats {
        name: "Shotgunner",
        blurb: "Runs in close and fires a spread of pellets that tears up crowds. Weak from afar and against armor.",
        hp: 110.0,
        speed: 4.4,
        radius: 0.48,
        range: 16.0,
        acquire: 46.0,
        damage: 12.0,
        cooldown: 1.5,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 1.0,
        armor: 0.1,
        bullet_speed: 250.0,
        melee: false,
        heal: 0.0,
        wall_damage: 25.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // Trucks: the hull steers like a car (`Unit::hull`) while the weapon on the
    // back turns by itself. What they do in a fight is in drive() in sim/trucks.rs.
    Stats {
        name: "MG Truck",
        blurb: "Pickup with a machine gun on the back. Fast; circles the enemy and fires on the move.",
        hp: 700.0,
        speed: 11.0,
        radius: 1.3,
        range: 58.0,
        acquire: 75.0,
        damage: 14.0,
        cooldown: 1.2,
        burst: 12,
        burst_interval: 0.075,
        accuracy: 0.36,
        armor: 0.35,
        bullet_speed: 330.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    Stats {
        name: "Mortar Truck",
        blurb: "Pickup with a mortar on the back. Stops to lob shells over walls, and drives off when anyone gets close.",
        hp: 600.0,
        speed: 9.5,
        radius: 1.3,
        range: 130.0,
        acquire: 140.0,
        damage: 120.0,
        cooldown: 6.0,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.4,
        armor: 0.3,
        bullet_speed: 75.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 4.2,
        pierce: 0.0,
        min_range: 25.0,
        indirect: true,
        repair: 0.0,
        regen: 0.0,
    },
    // `damage` is per lick of flame, to everyone in it. See flame() in sim/world.rs.
    Stats {
        name: "Flamethrower",
        blurb: "Hoses a cone of fire over everyone in front, and leaves the ground burning. Short reach; bad against armor.",
        hp: 130.0,
        speed: 3.6,
        radius: 0.5,
        range: 10.0,
        acquire: 42.0,
        damage: 9.0,
        cooldown: 1.6,
        burst: 12,
        burst_interval: 0.1,
        accuracy: 1.0,
        armor: 0.15,
        bullet_speed: 0.0,
        melee: false,
        heal: 0.0,
        wall_damage: 6.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // No gun: placed empty, then filled by dropping troops on it, or by
    // troops on the field. What it does is in sim/carrier.rs.
    Stats {
        name: "Troop Carrier",
        blurb: "Armored truck. Drives up to ten troops to the enemy and lets them out.",
        hp: 1100.0,
        speed: 10.0,
        radius: 1.4,
        range: 0.0,
        acquire: 60.0,
        damage: 0.0,
        cooldown: 1.0,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.0,
        armor: 0.5,
        bullet_speed: 0.0,
        melee: false,
        heal: 0.0,
        wall_damage: 0.0,
        splash: 0.0,
        pierce: 0.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // Steadies the troops around him; his army keeps him out of harm's way.
    Stats {
        name: "General",
        blurb: "Steadies the troops around him. His .50 pistol kills in one shot.",
        hp: 400.0,
        speed: 3.4,
        radius: 0.5,
        range: 30.0,
        acquire: 45.0,
        damage: 120.0,
        cooldown: 1.5,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.7,
        armor: 0.1,
        bullet_speed: 320.0,
        melee: false,
        heal: 0.0,
        wall_damage: 10.0,
        splash: 0.0,
        pierce: 0.2,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
    // Whatever his railgun hits dies (see `Kind::kills_outright`);
    // `damage` is what a slug does to a wall it hits instead.
    Stats {
        name: "Railgunner",
        blurb: "Railgun rifleman. Whatever a slug hits dies, tank or hero.",
        hp: 100.0,
        speed: 3.4,
        radius: 0.45,
        range: 38.0,
        acquire: 48.0,
        damage: 80.0,
        cooldown: 2.5,
        burst: 1,
        burst_interval: 0.0,
        accuracy: 0.65,
        armor: 0.0,
        bullet_speed: 4000.0,
        melee: false,
        heal: 0.0,
        wall_damage: 30.0,
        splash: 0.0,
        pierce: 1.0,
        min_range: 0.0,
        indirect: false,
        repair: 0.0,
        regen: 0.0,
    },
];

impl Kind {
    /// Troops on the number keys 1-9, 0.
    pub const DIGITS: [Kind; 10] = [
        Kind::Infantry,
        Kind::Sniper,
        Kind::Swordsman,
        Kind::Heavy,
        Kind::Medic,
        Kind::Rocket,
        Kind::Engineer,
        Kind::Tank,
        Kind::MgNest,
        Kind::MortarNest,
    ];

    /// Key that selects this troop, for display ("" = click only).
    pub fn hotkey(self) -> String {
        match self {
            Kind::Bomber => "K".into(),
            Kind::Shotgunner => "P".into(),
            Kind::MgTruck => "U".into(),
            Kind::MortarTruck => "I".into(),
            Kind::Scout => "N".into(),
            Kind::Barracks => "B".into(),
            Kind::Flag => "L".into(),
            _ => Self::DIGITS.iter().position(|k| *k == self).map(|i| ((i + 1) % 10).to_string()).unwrap_or_default(),
        }
    }

    /// Display order (not the same as the stored discriminants).
    pub const ALL: [Kind; KIND_COUNT] = [
        Kind::Infantry,
        Kind::Sniper,
        Kind::Railgunner,
        Kind::Swordsman,
        Kind::Heavy,
        Kind::Shotgunner,
        Kind::Flamer,
        Kind::Medic,
        Kind::Scout,
        Kind::Rocket,
        Kind::Engineer,
        Kind::Bomber,
        Kind::General,
        Kind::Tank,
        Kind::MgTruck,
        Kind::MortarTruck,
        Kind::Carrier,
        Kind::MgNest,
        Kind::MortarNest,
        Kind::Barracks,
        Kind::Flag,
        Kind::Flash,
        Kind::Shardbearer,
        Kind::Zeus,
        Kind::SuperRailgunner,
    ];

    pub fn from_u8(v: u8) -> Option<Kind> {
        Self::ALL.iter().copied().find(|k| *k as u8 == v)
    }

    /// Emplacements that never move.
    #[inline]
    pub fn is_static(self) -> bool {
        matches!(self, Kind::MgNest | Kind::MortarNest | Kind::Barracks | Kind::Flag)
    }

    /// Vehicles, emplacements and buildings: repaired by engineers, not healed by medics.
    #[inline]
    pub fn is_machine(self) -> bool {
        self.is_vehicle() || self.is_static()
    }

    #[inline]
    pub fn is_vehicle(self) -> bool {
        self == Kind::Tank || self.is_truck()
    }

    /// Wheeled: they steer like a car. Pickups have a weapon on the back that
    /// turns by itself; the carrier has none.
    #[inline]
    pub fn is_truck(self) -> bool {
        matches!(self, Kind::MgTruck | Kind::MortarTruck | Kind::Carrier)
    }

    /// Goes through a wall there's no way around.
    #[inline]
    pub fn breaks_walls(self) -> bool {
        matches!(self, Kind::Tank | Kind::Shardbearer)
    }

    /// Buildings (placed one at a time).
    #[inline]
    pub fn is_building(self) -> bool {
        matches!(self, Kind::Barracks | Kind::Flag)
    }

    /// What a barracks can be filled with: anything that walks.
    #[inline]
    pub fn can_garrison(self) -> bool {
        !self.is_static()
    }

    /// What a troop carrier can carry: anyone on foot, heroes too.
    #[inline]
    pub fn can_ride(self) -> bool {
        !self.is_machine()
    }

    /// Super-powered one-offs, listed under SPECIAL.
    #[inline]
    pub fn is_special(self) -> bool {
        matches!(self, Kind::Flash | Kind::Shardbearer | Kind::Zeus | Kind::SuperRailgunner)
    }

    /// Every hit kills, whatever it hits. (Dodging and shields still count:
    /// a round that's dodged didn't hit.)
    #[inline]
    pub fn kills_outright(self) -> bool {
        matches!(self, Kind::Railgunner | Kind::SuperRailgunner)
    }

    /// Troops that fight on the front line, for support troops to stay behind.
    #[inline]
    pub fn is_fighter(self) -> bool {
        !self.is_static() && !matches!(self, Kind::Medic | Kind::Engineer | Kind::Flash | Kind::Bomber | Kind::Scout | Kind::MortarTruck | Kind::Carrier | Kind::General)
    }

    /// Armor against blades and fists. Most armor only half-stops a blade;
    /// Shardplate stops ordinary ones completely.
    #[inline]
    pub fn melee_armor(self) -> f32 {
        let a = self.stats().armor;
        if self == Kind::Shardbearer {
            a
        } else {
            a * 0.5
        }
    }

    /// Enemies a melee swing can hit at once (wide-arc weapons).
    #[inline]
    pub fn cleave(self) -> usize {
        match self {
            Kind::Shardbearer => 4,
            _ => 1,
        }
    }

    #[inline]
    pub fn stats(self) -> &'static Stats {
        &STATS[self as usize]
    }

    pub fn name(self) -> &'static str {
        self.stats().name
    }
}
