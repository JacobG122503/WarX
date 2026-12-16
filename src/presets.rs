//! Saving / loading battlefield layouts (troops + defenses) as small binary files.
//!
//! Format (little endian):
//!   b"WARX", version u32, nav_w u32, unit_count u32,
//!   unit_count × { pos f32×2, dir f32×2, team u8, kind u8, garrison u8,
//!                  orders u8 (bit 0 intel, bit 1 defend, bit 2 last seen),
//!                  squad u32, slot f32×2 },
//!   nav_w² tile bytes,
//!   squad_count u32,
//!   squad_count × { group u32, pos f32×2, facing f32×2, station f32×2,
//!                   half f32×2, spacing f32, kind u8, team u8 },
//!   barracks_count u32 (barracks and troop carriers),
//!   barracks_count × { unit u32, rate f32, limit u32 (u32::MAX: none) },
//!   land u8 (1: made by the terrain editor, from) { size f32, seed u64, trees f32,
//!   rivers u32, bridges u32, fords u32, lakes u32 },
//!   mine_count u32, mine_count × { pos f32×2, team u8 }
//! Older files still load: version 1 units end after `kind`, version 2 units
//! after `garrison`, neither has squads, and version 3 ends after those.
//! Version 5 has a list of forts at the end, which no longer means anything.
//! Before version 7 the battlefield is the whole map and there are no mines.
//! Before version 8 troop type 11 is the Reaper, since taken out of the game:
//! those troops are left out.

use crate::sim::world::{Unit, EMPTY_GARRISON};
use crate::sim::squads::Squad;
use crate::sim::{Kind, World, MAX_TEAMS, NAV_W, NONE};
use glam::Vec2;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;

const MAGIC: &[u8; 4] = b"WARX";
const VERSION: u32 = 8;
/// Bytes per unit, by version.
const UNIT_SIZE: [usize; 8] = [18, 19, 32, 32, 32, 32, 32, 32];
const SQUAD_SIZE: usize = 42;
const EXT: &str = "warx";

pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("WARX_PRESET_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/WarX/presets")
    } else {
        home.join(".local/share/warx/presets")
    }
}

/// Keep names filesystem-safe.
pub fn sanitize(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .take(48)
        .collect();
    s.trim().to_string()
}

fn path_for(name: &str) -> PathBuf {
    dir().join(format!("{}.{EXT}", sanitize(name)))
}

/// Saved preset names, alphabetical.
pub fn list() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) == Some(EXT) {
                        p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string())
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

pub fn exists(name: &str) -> bool {
    path_for(name).exists()
}

pub fn save(name: &str, world: &World) -> io::Result<()> {
    let mut buf = Vec::with_capacity(16 + world.units.len() * UNIT_SIZE[3] + world.walls.tile.len());
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&VERSION.to_le_bytes());
    buf.extend_from_slice(&(world.walls.w as u32).to_le_bytes());
    buf.extend_from_slice(&(world.units.len() as u32).to_le_bytes());
    for u in &world.units {
        for v in [u.pos.x, u.pos.y, u.dir.x, u.dir.y] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.push(u.team);
        buf.push(u.kind as u8);
        buf.push(u.garrison);
        buf.push(u.omni as u8 | (u.defend as u8) << 1 | (u.last_seen as u8) << 2);
        buf.extend_from_slice(&u.squad.to_le_bytes());
        buf.extend_from_slice(&u.slot.x.to_le_bytes());
        buf.extend_from_slice(&u.slot.y.to_le_bytes());
    }
    buf.extend_from_slice(&world.walls.tile);
    buf.extend_from_slice(&(world.squads.len() as u32).to_le_bytes());
    for q in &world.squads {
        buf.extend_from_slice(&q.group.to_le_bytes());
        for v in [q.pos, q.facing, q.station, q.half] {
            buf.extend_from_slice(&v.x.to_le_bytes());
            buf.extend_from_slice(&v.y.to_le_bytes());
        }
        buf.extend_from_slice(&q.spacing.to_le_bytes());
        buf.push(q.kind as u8);
        buf.push(q.team);
    }
    let barracks: Vec<(usize, &Unit)> =
        world.units.iter().enumerate().filter(|(_, u)| matches!(u.kind, Kind::Barracks | Kind::Carrier)).collect();
    buf.extend_from_slice(&(barracks.len() as u32).to_le_bytes());
    for (i, u) in barracks {
        buf.extend_from_slice(&(i as u32).to_le_bytes());
        buf.extend_from_slice(&u.rate.to_le_bytes());
        buf.extend_from_slice(&u.cap.to_le_bytes());
    }
    buf.push(world.land.is_some() as u8);
    if let Some(s) = world.land {
        buf.extend_from_slice(&s.size.to_le_bytes());
        buf.extend_from_slice(&s.seed.to_le_bytes());
        buf.extend_from_slice(&s.trees.to_le_bytes());
        for v in [s.rivers, s.bridges, s.fords, s.lakes] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    }
    buf.extend_from_slice(&(world.mines.len() as u32).to_le_bytes());
    for m in &world.mines {
        buf.extend_from_slice(&m.pos.x.to_le_bytes());
        buf.extend_from_slice(&m.pos.y.to_le_bytes());
        buf.push(m.team);
    }
    fs::create_dir_all(dir())?;
    // Write to a temp file then rename, so a crash never leaves half a preset.
    let path = path_for(name);
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, &buf)?;
    fs::rename(tmp, path)
}

/// The troop type stored as `id` by a file of `version`; None for one taken
/// out of the game.
fn kind_of(version: u32, id: u8) -> io::Result<Option<Kind>> {
    /// The Reaper's id before version 8.
    const REAPER: u8 = 11;
    if version < 8 && id == REAPER {
        return Ok(None);
    }
    Kind::from_u8(id).map(Some).ok_or_else(|| bad("unknown troop type"))
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// Replace the world's contents with a saved layout. Returns troops placed.
pub fn load(name: &str, world: &mut World) -> io::Result<usize> {
    let data = fs::read(path_for(name))?;
    let mut at = 0usize;
    let mut take = |n: usize| -> io::Result<&[u8]> {
        let s = data.get(at..at + n).ok_or_else(|| bad("preset file is truncated"))?;
        at += n;
        Ok(s)
    };
    let u32_of = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let f32_of = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);

    if take(4)? != MAGIC {
        return Err(bad("not a WarX preset"));
    }
    let version = u32_of(take(4)?);
    if !(1..=VERSION).contains(&version) {
        return Err(bad("preset was saved by a different version"));
    }
    let rec = UNIT_SIZE[version as usize - 1];
    let vec_of = |b: &[u8]| Vec2::new(f32_of(&b[0..4]), f32_of(&b[4..8]));
    // Cells along a side of the map. Maps were all the least size once.
    let w = u32_of(take(4)?) as usize;
    if w < 8 || w > crate::sim::map_cells(crate::sim::MAX_ARENA) || version < 7 && w != NAV_W {
        return Err(bad("preset was saved for a different map size"));
    }
    let n = u32_of(take(4)?) as usize;
    let mut units = Vec::with_capacity(n);
    for _ in 0..n {
        let b = take(rec)?;
        let pos = Vec2::new(f32_of(&b[0..4]), f32_of(&b[4..8]));
        let dir = Vec2::new(f32_of(&b[8..12]), f32_of(&b[12..16]));
        let garrison = if rec > 18 && kind_of(version, b[18]).is_ok_and(|k| k.is_some()) { b[18] } else { EMPTY_GARRISON };
        let (orders, squad, slot) =
            if rec > 19 { (b[19], u32_of(&b[20..24]), vec_of(&b[24..32])) } else { (1, NONE, Vec2::ZERO) };
        let kind = kind_of(version, b[17])?;
        units.push((pos, dir, b[16], kind, garrison, orders, squad, slot));
    }
    let tiles = take(w * w)?.to_vec();
    let mut squads = Vec::new();
    if version >= 3 {
        for _ in 0..u32_of(take(4)?) {
            let b = take(SQUAD_SIZE)?;
            if b[41] as usize >= MAX_TEAMS {
                return Err(bad("unknown team"));
            }
            squads.push(Squad {
                kind: kind_of(version, b[40])?.unwrap_or(Kind::Infantry),
                team: b[41],
                group: u32_of(&b[0..4]),
                pos: vec_of(&b[4..12]),
                facing: vec_of(&b[12..20]),
                station: vec_of(&b[20..28]),
                half: vec_of(&b[28..36]),
                spacing: f32_of(&b[36..40]),
                ..Squad::default()
            });
        }
    }
    let mut barracks = HashMap::new();
    if version >= 4 {
        for _ in 0..u32_of(take(4)?) {
            let b = take(12)?;
            let rate = f32_of(&b[4..8]);
            barracks.insert(u32_of(&b[0..4]) as usize, (if rate >= 0.0 { rate } else { 1.0 }, u32_of(&b[8..12])));
        }
    }
    let mut land = None;
    let mut mines = Vec::new();
    if version >= 7 {
        if take(1)?[0] == 1 {
            let b = take(32)?;
            let seed = u64::from_le_bytes(b[4..12].try_into().unwrap());
            land = Some(crate::sim::terrain::Settings {
                size: f32_of(&b[0..4]),
                seed,
                trees: f32_of(&b[12..16]),
                rivers: u32_of(&b[16..20]),
                bridges: u32_of(&b[20..24]),
                fords: u32_of(&b[24..28]),
                lakes: u32_of(&b[28..32]),
            });
        }
        for _ in 0..u32_of(take(4)?) {
            let b = take(9)?;
            mines.push((vec_of(&b[0..8]), b[8]));
        }
    }

    world.clear_all();
    world.set_land(&tiles);
    world.arena = land.map_or(crate::sim::MAP_SIZE, |s| s.size);
    world.land = land;
    for (pos, team) in mines {
        world.place_mine(pos, team);
    }
    let mut placed = 0;
    world.squads = squads;
    for (i, (pos, dir, team, kind, garrison, orders, squad, slot)) in units.into_iter().enumerate() {
        let Some(kind) = kind else { continue };
        if world.spawn(kind, team, pos, dir) {
            let u = world.units.last_mut().unwrap();
            u.omni = orders & 1 != 0 && kind != Kind::Scout;
            u.defend = orders & 2 != 0;
            u.last_seen = orders & 4 != 0;
            if let Some(&(rate, cap)) = barracks.get(&i) {
                (u.rate, u.cap) = (rate, cap);
                if kind == Kind::Carrier {
                    u.cap = cap.min(crate::sim::world::HOLDS);
                }
            }
            if let Some(q) = world.squads.get_mut(squad as usize) {
                u.squad = squad;
                u.slot = slot;
                q.full += 1;
            }
            if kind == Kind::Barracks && Kind::from_u8(garrison).is_some_and(|k| k.can_garrison())
                || kind == Kind::Carrier && Kind::from_u8(garrison).is_some_and(|k| k.can_ride())
            {
                world.units.last_mut().unwrap().garrison = garrison;
            }
            placed += 1;
        }
    }
    world.recount();
    Ok(placed)
}

pub fn delete(name: &str) -> io::Result<()> {
    fs::remove_file(path_for(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Tile;

    #[test]
    fn round_trip() {
        if std::env::var_os("WARX_PRESET_DIR").is_none() {
            eprintln!("set WARX_PRESET_DIR to run this test");
            return;
        }
        let mut w = World::new();
        w.walls.set_cell(10, 12, Tile::Wall);
        w.walls.set_cell(11, 12, Tile::Sandbag);
        w.walls.set_cell(12, 12, Tile::HalfWall);
        for (i, k) in Kind::ALL.iter().enumerate() {
            assert!(w.spawn(*k, (i % 8) as u8, Vec2::new(100.0 + i as f32 * 3.0, 200.0), Vec2::X));
        }
        w.units.iter_mut().find(|u| u.kind == Kind::Barracks).unwrap().garrison = Kind::Swordsman as u8;
        let b = w.units.iter_mut().find(|u| u.kind == Kind::Barracks).unwrap();
        (b.rate, b.cap) = (2.5, 40);
        w.units[2].omni = false;
        w.units[3].defend = true;
        let c = w.units.iter_mut().find(|u| u.kind == Kind::Carrier).unwrap();
        (c.garrison, c.cap, c.last_seen) = (Kind::Scout as u8, 7, true);
        w.place_mine(Vec2::new(150.0, 260.0), 2);
        w.place_mine(Vec2::new(160.0, 260.0), 5);
        let pv = crate::scenarios::FormationPreview {
            kind: Kind::Heavy,
            team: 3,
            a: Vec2::new(300.0, 300.0),
            b: Vec2::new(340.0, 320.0),
            spacing: 1.5,
            block: 6,
            facing: Vec2::X,
        };
        crate::scenarios::place_formation(&mut w, &pv);
        save("Test Layout", &w).unwrap();
        assert!(list().contains(&"Test Layout".to_string()));

        let mut w2 = World::new();
        w2.spawn(Kind::Heavy, 7, Vec2::new(500.0, 500.0), Vec2::Y);
        assert_eq!(load("Test Layout", &mut w2).unwrap(), w.units.len());
        assert_eq!(w2.units.len(), w.units.len());
        for (a, b) in w.units.iter().zip(&w2.units) {
            assert_eq!((a.pos, a.team, a.kind as u8, a.garrison), (b.pos, b.team, b.kind as u8, b.garrison));
        }
        for (a, b) in w.units.iter().zip(&w2.units) {
            assert_eq!((a.omni, a.defend, a.last_seen, a.squad, a.slot), (b.omni, b.defend, b.last_seen, b.squad, b.slot));
            assert_eq!((a.rate, a.cap), (b.rate, b.cap));
        }
        assert_eq!(w2.mines.iter().map(|m| (m.pos, m.team)).collect::<Vec<_>>(), [(Vec2::new(150.0, 260.0), 2), (Vec2::new(160.0, 260.0), 5)]);

        // A battlefield with terrain, smaller than the map, comes back the same.
        let mut t = World::new();
        let s = crate::sim::terrain::Settings { size: 600.0, seed: 4, ..Default::default() };
        t.apply_terrain(Some(s));
        save("Test Layout", &t).unwrap();
        let mut t2 = World::new();
        load("Test Layout", &mut t2).unwrap();
        assert_eq!((t.arena, &t.walls.tile, t.land), (t2.arena, &t2.walls.tile, t2.land));
        // So does one bigger than the least map, with troops out past where it ends.
        let s = crate::sim::terrain::Settings { size: 2400.0, seed: 9, ..Default::default() };
        t.apply_terrain(Some(s));
        assert!(t.spawn(Kind::Tank, 1, Vec2::splat(2000.0), Vec2::X));
        save("Test Layout", &t).unwrap();
        load("Test Layout", &mut t2).unwrap();
        assert_eq!((t.arena, t.walls.w, &t.walls.tile, t.land), (t2.arena, t2.walls.w, &t2.walls.tile, t2.land));
        assert_eq!(t2.units.iter().map(|u| u.pos).collect::<Vec<_>>(), [Vec2::splat(2000.0)]);
        assert!(!w.squads.is_empty());
        assert_eq!(format!("{:?}", w.squads), format!("{:?}", w2.squads));
        assert_eq!(w.walls.tile, w2.walls.tile);
        delete("Test Layout").unwrap();
        assert!(!exists("Test Layout"));
    }
    /// Id 11 was the Reaper before version 8 and is the Super Railgunner
    /// since: an old file's Reapers are left out, not turned into robots.
    #[test]
    fn old_reapers_are_left_out() {
        let mut w = World::new();
        assert!(w.spawn(Kind::Infantry, 0, Vec2::new(100.0, 100.0), Vec2::X));
        assert!(w.spawn(Kind::SuperRailgunner, 0, Vec2::new(110.0, 100.0), Vec2::X));
        assert!(w.spawn(Kind::Barracks, 1, Vec2::new(200.0, 200.0), Vec2::X));
        w.units[2].garrison = Kind::SuperRailgunner as u8;
        save("Reaper Era", &w).unwrap();
        let mut now = World::new();
        assert_eq!(load("Reaper Era", &mut now).unwrap(), 3);
        assert_eq!(now.units[1].kind, Kind::SuperRailgunner);
        assert_eq!(now.units[2].garrison, Kind::SuperRailgunner as u8);
        // The same file stamped version 7.
        let mut bytes = fs::read(path_for("Reaper Era")).unwrap();
        bytes[4..8].copy_from_slice(&7u32.to_le_bytes());
        fs::write(path_for("Reaper Era"), bytes).unwrap();
        let mut old = World::new();
        assert_eq!(load("Reaper Era", &mut old).unwrap(), 2);
        assert_eq!(old.units.iter().map(|u| u.kind).collect::<Vec<_>>(), [Kind::Infantry, Kind::Barracks]);
        assert_eq!(old.units[1].garrison, EMPTY_GARRISON);
        delete("Reaper Era").unwrap();
    }
}
