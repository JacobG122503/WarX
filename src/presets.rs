//! Saving / loading battlefield layouts (troops + defenses) as small binary files.
//!
//! Format (little endian):
//!   b"WARX", version u32, nav_w u32, unit_count u32,
//!   unit_count × { pos f32×2, dir f32×2, team u8, kind u8, garrison u8 },
//!   nav_w² tile bytes
//! (Version 1 files have no garrison byte; they still load.)

use crate::sim::world::EMPTY_GARRISON;
use crate::sim::{Kind, Tile, World, NAV_W};
use glam::Vec2;
use std::fs;
use std::io;
use std::path::PathBuf;

const MAGIC: &[u8; 4] = b"WARX";
const VERSION: u32 = 2;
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
    let mut buf = Vec::with_capacity(16 + world.units.len() * 18 + NAV_W * NAV_W);
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&VERSION.to_le_bytes());
    buf.extend_from_slice(&(NAV_W as u32).to_le_bytes());
    buf.extend_from_slice(&(world.units.len() as u32).to_le_bytes());
    for u in &world.units {
        for v in [u.pos.x, u.pos.y, u.dir.x, u.dir.y] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.push(u.team);
        buf.push(u.kind as u8);
        buf.push(u.garrison);
    }
    buf.extend_from_slice(&world.walls.tile);
    fs::create_dir_all(dir())?;
    // Write to a temp file then rename, so a crash never leaves half a preset.
    let path = path_for(name);
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, &buf)?;
    fs::rename(tmp, path)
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
    if version != 1 && version != VERSION {
        return Err(bad("preset was saved by a different version"));
    }
    let rec = if version == 1 { 18 } else { 19 };
    if u32_of(take(4)?) as usize != NAV_W {
        return Err(bad("preset was saved for a different map size"));
    }
    let n = u32_of(take(4)?) as usize;
    let mut units = Vec::with_capacity(n);
    for _ in 0..n {
        let b = take(rec)?;
        let pos = Vec2::new(f32_of(&b[0..4]), f32_of(&b[4..8]));
        let dir = Vec2::new(f32_of(&b[8..12]), f32_of(&b[12..16]));
        let garrison = if rec > 18 { b[18] } else { EMPTY_GARRISON };
        units.push((pos, dir, b[16], Kind::from_u8(b[17]).ok_or_else(|| bad("unknown troop type"))?, garrison));
    }
    let tiles = take(NAV_W * NAV_W)?.to_vec();

    world.clear_all();
    for (i, t) in tiles.iter().enumerate() {
        if *t != 0 {
            world.walls.set_cell((i % NAV_W) as i32, (i / NAV_W) as i32, Tile::from_u8(*t));
        }
    }
    let mut placed = 0;
    for (pos, dir, team, kind, garrison) in units {
        if world.spawn(kind, team, pos, dir) {
            if kind == Kind::Barracks && Kind::from_u8(garrison).is_some_and(|k| k.can_garrison()) {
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
        save("Test Layout", &w).unwrap();
        assert!(list().contains(&"Test Layout".to_string()));

        let mut w2 = World::new();
        w2.spawn(Kind::Heavy, 7, Vec2::new(500.0, 500.0), Vec2::Y);
        assert_eq!(load("Test Layout", &mut w2).unwrap(), Kind::ALL.len());
        assert_eq!(w2.units.len(), Kind::ALL.len());
        for (a, b) in w.units.iter().zip(&w2.units) {
            assert_eq!((a.pos, a.team, a.kind as u8, a.garrison), (b.pos, b.team, b.kind as u8, b.garrison));
        }
        assert_eq!(w.walls.tile, w2.walls.tile);
        delete("Test Layout").unwrap();
        assert!(!exists("Test Layout"));
    }
}
