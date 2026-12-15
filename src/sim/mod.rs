//! Battle simulation: data-oriented, multithreaded, deterministic-ish.

pub mod flow;
pub mod forts;
pub mod fx;
pub mod grid;
pub mod kinds;
pub mod squads;
pub mod terrain;
pub mod walls;
pub mod world;

pub use kinds::Kind;
pub use walls::Tile;
pub use world::World;

/// Side of the map, m, unless the land made for it is bigger: the whole map
/// when there's no land, and the least any map is.
pub const MAP_SIZE: f32 = 1024.0;
/// Size of one wall / navigation cell, in meters.
pub const CELL: f32 = 2.0;
/// Number of nav cells along one side of that map.
pub const NAV_W: usize = (MAP_SIZE / CELL) as usize;
/// Biggest battlefield a map is made for, m.
pub const MAX_ARENA: f32 = 10_000.0;

/// Nav cells along a side of the map that holds a battlefield `arena` m across.
pub fn map_cells(arena: f32) -> usize {
    if arena > MAP_SIZE {
        ((arena.min(MAX_ARENA) / CELL).ceil() as usize).next_multiple_of(16)
    } else {
        NAV_W
    }
}
pub const MAX_TEAMS: usize = 8;
/// Sentinel for "no unit".
pub const NONE: u32 = u32::MAX;
/// Hard cap so a runaway brush can't eat all memory.
pub const MAX_UNITS: usize = 400_000;

pub const TEAM_NAMES: [&str; MAX_TEAMS] =
    ["Red", "Blue", "Green", "Yellow", "Purple", "Orange", "Cyan", "Pink"];

/// Linear-space team colors (also uploaded to the GPU).
pub const TEAM_COLORS: [[f32; 3]; MAX_TEAMS] = [
    [0.80, 0.10, 0.08],
    [0.10, 0.30, 0.85],
    [0.12, 0.62, 0.14],
    [0.90, 0.68, 0.06],
    [0.45, 0.16, 0.78],
    [0.92, 0.32, 0.04],
    [0.05, 0.66, 0.72],
    [0.88, 0.28, 0.55],
];
