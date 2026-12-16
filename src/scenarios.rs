//! Preset battles and placement helpers.

use crate::sim::forts::{Fort, Gate};
use crate::sim::squads::Squad;
use crate::sim::{Kind, Tile, World, MAP_SIZE};
use std::collections::HashMap;
use glam::Vec2;

/// Troops the player is currently dragging out: the rectangle from corner `a`
/// to corner `b`, filled evenly (`block` == 0) or with separate square blocks
/// about `block` troops on a side, like companies on parade.
#[derive(Clone, Copy)]
pub struct FormationPreview {
    pub kind: Kind,
    pub team: u8,
    pub a: Vec2,
    pub b: Vec2,
    pub spacing: f32,
    pub block: u32,
    pub facing: Vec2,
}

/// Lanes between blocks, in multiples of the troop spacing.
const LANE: f32 = 3.5;

/// Troop offsets along one side of a blocked formation `len` meters long, each
/// with the center of the block it belongs to. The
/// side is split into equal blocks of about `block` troops, and any slack goes
/// into the lanes so the formation ends exactly where the drag does.
fn block_axis(len: f32, sp: f32, block: u32) -> Vec<(f32, f32)> {
    let lane = sp * LANE;
    let side = (block.max(1) - 1) as f32 * sp;
    let blocks = ((len + lane) / (side + lane)).round().max(1.0);
    let room = ((len - (blocks - 1.0) * lane) / blocks).max(0.0);
    let per = (room / sp + 1e-3).floor() + 1.0;
    let width = (per - 1.0) * sp;
    let step = if blocks > 1.0 { width + (len - blocks * width) / (blocks - 1.0) } else { 0.0 };
    (0..blocks as u32).flat_map(|b| (0..per as u32).map(move |k| (b as f32 * step + k as f32 * sp, b as f32 * step + width * 0.5))).collect()
}

/// Every position of a dragged-out formation, in a deterministic order.
pub fn preview_positions(pv: &FormationPreview, mut f: impl FnMut(Vec2)) {
    if pv.block == 0 {
        formation_positions(pv.kind, pv.a, pv.b, pv.spacing, f);
        return;
    }
    block_positions(pv, |p, _| f(p));
}

/// Every position of a blocked formation, with the center of its block.
fn block_positions(pv: &FormationPreview, mut f: impl FnMut(Vec2, Vec2)) {
    let mn = pv.a.min(pv.b);
    let size = pv.a.max(pv.b) - mn;
    let sp = pv.spacing.max(min_spacing(pv.kind));
    let xs = block_axis(size.x, sp, pv.block);
    for (y, cy) in block_axis(size.y, sp, pv.block) {
        for (x, cx) in &xs {
            f(mn + Vec2::new(*x, y), mn + Vec2::new(*cx, cy));
        }
    }
}

/// How many troops a formation would place (for the drag label).
pub fn preview_count(pv: &FormationPreview) -> usize {
    if pv.block == 0 {
        return rect_count(pv.kind, pv.a, pv.b, pv.spacing);
    }
    let size = (pv.a - pv.b).abs();
    let sp = pv.spacing.max(min_spacing(pv.kind));
    block_axis(size.x, sp, pv.block).len() * block_axis(size.y, sp, pv.block).len()
}

/// Place a formation for real. Returns the count spawned.
pub fn place_formation(world: &mut World, pv: &FormationPreview) -> usize {
    let mut count = 0;
    if pv.block == 0 || pv.kind.is_static() || matches!(pv.kind, Kind::Flash | Kind::Scout | Kind::Zeus) {
        preview_positions(pv, |p| count += world.place(pv.kind, pv.team, p, pv.facing) as usize);
        return count;
    }
    // Each block is a squad whose members keep their places on the march.
    let group = world.next_group();
    let mid = (pv.a + pv.b) * 0.5;
    let mut blocks: HashMap<(u32, u32), u32> = HashMap::new();
    block_positions(pv, |p, center| {
        if !world.place(pv.kind, pv.team, p, pv.facing) {
            return;
        }
        count += 1;
        let id = *blocks.entry((center.x.to_bits(), center.y.to_bits())).or_insert_with(|| {
            world.squads.push(Squad {
                kind: pv.kind,
                team: pv.team,
                group,
                pos: center,
                facing: pv.facing,
                station: center - mid,
                spacing: pv.spacing.max(min_spacing(pv.kind)),
                ..Squad::default()
            });
            world.squads.len() as u32 - 1
        });
        let q = &mut world.squads[id as usize];
        q.full += 1;
        q.half = q.half.max((p - center).abs() + pv.kind.stats().radius);
        let u = world.units.last_mut().unwrap();
        u.squad = id;
        u.slot = p - center;
    });
    count
}

/// Blocks of `kind` for `team` filling the box from `a` to `b`, `block` to a
/// side, facing `facing`.
pub fn blocks(world: &mut World, kind: Kind, team: u8, a: Vec2, b: Vec2, block: u32, facing: Vec2) -> usize {
    let spacing = if kind.is_vehicle() { 0.0 } else { 1.6 };
    place_formation(world, &FormationPreview { kind, team, a, b, spacing, block, facing })
}

/// Blue attacks Red from the east: bombers and swordsmen up front, then
/// infantry, then heavies, in blocks, the way a player lays out an assault.
pub fn attack_east(world: &mut World) {
    let red: Vec<Vec2> = world.units.iter().filter(|u| u.team == 0).map(|u| u.pos).collect();
    let mid = red.iter().fold(Vec2::ZERO, |a, p| a + *p) / red.len().max(1) as f32;
    let size = world.size();
    let at = |x: f32, y: f32| Vec2::new((mid.x + x).min(size - 10.0), (mid.y + y).clamp(10.0, size - 10.0));
    let west = -Vec2::X;
    blocks(world, Kind::Bomber, 1, at(140.0, -100.0), at(180.0, 0.0), 10, west);
    blocks(world, Kind::Swordsman, 1, at(140.0, 10.0), at(180.0, 90.0), 10, west);
    blocks(world, Kind::Infantry, 1, at(200.0, -120.0), at(260.0, 100.0), 10, west);
    blocks(world, Kind::Heavy, 1, at(280.0, -60.0), at(310.0, 60.0), 10, west);
}

/// Closest two troops of a kind are packed in a formation.
fn min_spacing(kind: Kind) -> f32 {
    let r = kind.stats().radius;
    if kind == Kind::Tank {
        r * 2.7
    } else if kind.is_truck() {
        r * 3.1
    } else {
        r * 2.05
    }
}

/// Every position a formation box would place a troop at, in a deterministic
/// order (the preview and the real placement use the exact same points).
pub fn formation_positions(kind: Kind, a: Vec2, b: Vec2, spacing: f32, mut f: impl FnMut(Vec2)) {
    let mn = a.min(b);
    let mx = a.max(b);
    let spacing = spacing.max(min_spacing(kind));
    let nx = ((mx.x - mn.x) / spacing).floor() as i32 + 1;
    let ny = ((mx.y - mn.y) / spacing).floor() as i32 + 1;
    let mut rng = fastrand::Rng::with_seed((mn.x * 7.0 + mn.y * 13.0 + spacing * 17.0) as u64);
    for iy in 0..ny {
        for ix in 0..nx {
            let jitter = Vec2::new(rng.f32() - 0.5, rng.f32() - 0.5) * spacing * 0.15;
            f(mn + Vec2::new(ix as f32, iy as f32) * spacing + jitter);
        }
    }
}

/// Fill an axis-aligned rectangle with a grid of units. Returns the count spawned.
pub fn fill_rect(world: &mut World, kind: Kind, team: u8, a: Vec2, b: Vec2, spacing: f32, facing: Vec2) -> usize {
    let mut count = 0;
    formation_positions(kind, a, b, spacing, |p| {
        if world.place(kind, team, p, facing) {
            count += 1;
        }
    });
    count
}

/// How many units `fill_rect` would place (for previews).
pub fn rect_count(kind: Kind, a: Vec2, b: Vec2, spacing: f32) -> usize {
    let mn = a.min(b);
    let mx = a.max(b);
    let spacing = spacing.max(min_spacing(kind));
    let nx = ((mx.x - mn.x) / spacing).floor() as usize + 1;
    let ny = ((mx.y - mn.y) / spacing).floor() as usize + 1;
    nx * ny
}

fn toward_center(p: Vec2) -> Vec2 {
    (Vec2::splat(MAP_SIZE * 0.5) - p).normalize_or_zero()
}

/// A mixed army block: rows of each troop type, front line toward `facing`.
fn army(world: &mut World, team: u8, center: Vec2, facing: Vec2, size: f32, spacing: f32) {
    let f = facing.normalize_or_zero();
    // Work in an axis-aligned frame: decide whether the front is along x or y.
    let horizontal = f.x.abs() > f.y.abs();
    let half = size * 0.5;
    // Bands from front to back: swordsmen, heavy, infantry, medics, snipers.
    let bands: [(Kind, f32); 5] = [
        (Kind::Swordsman, 0.15),
        (Kind::Heavy, 0.12),
        (Kind::Infantry, 0.45),
        (Kind::Medic, 0.10),
        (Kind::Sniper, 0.18),
    ];
    let mut depth = 0.0;
    for (kind, frac) in bands {
        let d0 = -half + depth * size;
        let d1 = d0 + frac * size;
        depth += frac;
        // d measured from front (+) to back (-)
        let (a, b) = if horizontal {
            let s = f.x.signum();
            (Vec2::new(center.x - s * d0, center.y - half), Vec2::new(center.x - s * d1, center.y + half))
        } else {
            let s = f.y.signum();
            (Vec2::new(center.x - half, center.y - s * d0), Vec2::new(center.x + half, center.y - s * d1))
        };
        fill_rect(world, kind, team, a, b, spacing, f);
    }
}

/// Both pickup trucks against infantry, for looking at them.
pub fn trucks_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    fill_rect(world, Kind::MgTruck, 0, Vec2::new(m - 70.0, m - 25.0), Vec2::new(m - 60.0, m + 25.0), 9.0, Vec2::X);
    fill_rect(world, Kind::MortarTruck, 0, Vec2::new(m - 95.0, m - 25.0), Vec2::new(m - 90.0, m + 25.0), 12.0, Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 20.0, m - 25.0), Vec2::new(m + 34.0, m + 25.0), 1.8, -Vec2::X);
}

/// Shotgunners against a line of infantry, for looking at them.
pub fn shotguns_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    fill_rect(world, Kind::Shotgunner, 0, Vec2::new(m - 24.0, m - 12.0), Vec2::new(m - 14.0, m + 12.0), 1.8, Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 6.0, m - 12.0), Vec2::new(m + 14.0, m + 12.0), 1.6, -Vec2::X);
}

/// Flamethrowers walking into a line of infantry, for looking at them.
pub fn flamers_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    fill_rect(world, Kind::Flamer, 0, Vec2::new(m - 20.0, m - 10.0), Vec2::new(m - 14.0, m + 10.0), 1.8, Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 2.0, m - 12.0), Vec2::new(m + 10.0, m + 12.0), 1.6, -Vec2::X);
}

/// Troop carriers full of infantry driving at an enemy line behind a minefield.
pub fn carriers_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.place_load = 10;
    for (k, y) in [-14.0, 14.0].into_iter().enumerate() {
        let at = Vec2::new(m - 120.0 - k as f32 * 6.0, m + y);
        world.place(Kind::Carrier, 0, at, Vec2::X);
        world.place(if k == 0 { Kind::Infantry } else { Kind::Flamer }, 0, at, Vec2::X);
    }
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 30.0, m - 20.0), Vec2::new(m + 38.0, m + 20.0), 1.8, -Vec2::X);
    for k in 0..12 {
        world.place_mine(Vec2::new(m + 14.0 + (k % 2) as f32 * 3.0, m - 22.0 + k as f32 * 4.0), 1);
    }
}

/// An army a long way from the enemy, with empty carriers of its own and one
/// of the enemy's beside it.
pub fn rides_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.place_load = 0;
    for (k, team) in [0u8, 0, 1].into_iter().enumerate() {
        world.place(Kind::Carrier, team, Vec2::new(m - 330.0, m - 30.0 + k as f32 * 30.0), Vec2::X);
    }
    world.place_intel = true;
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - 380.0, m - 40.0), Vec2::new(m - 360.0, m + 40.0), 2.5, Vec2::X);
    world.place_intel = false;
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 300.0, m - 20.0), Vec2::new(m + 308.0, m + 20.0), 2.0, -Vec2::X);
}

/// One of every troop, six to a row, for comparing with their icons.
pub fn lineup(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    for k in 0..crate::sim::kinds::KIND_COUNT as u8 {
        if let Some(kind) = Kind::from_u8(k) {
            let (col, row) = ((k % 6) as f32, (k / 6) as f32);
            world.spawn(kind, 0, Vec2::new(m - 20.0 + col * 8.0, m - 12.0 + row * 8.0), Vec2::X);
        }
    }
}

/// Railgunners and a Super Railgunner of two teams firing across a field
/// at riflemen and tanks.
pub fn railguns(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    for k in 0..6 {
        world.spawn(Kind::Railgunner, 0, Vec2::new(m - 18.0, m - 12.0 + k as f32 * 4.0), Vec2::X);
        world.spawn(Kind::Infantry, 1, Vec2::new(m + 18.0, m - 12.0 + k as f32 * 4.0), -Vec2::X);
    }
    world.spawn(Kind::SuperRailgunner, 0, Vec2::new(m - 24.0, m + 14.0), Vec2::X);
    world.spawn(Kind::Tank, 1, Vec2::new(m + 26.0, m + 14.0), -Vec2::X);
    for k in 0..3 {
        world.spawn(Kind::Railgunner, 1, Vec2::new(m + 22.0, m - 22.0 + k as f32 * 3.0), -Vec2::X);
    }
    world.recount();
}

/// Two led armies, each with a General: one wide, strung out with its
/// fastest troops ahead; one narrow and deep. Sandbags in between.
pub fn generals(world: &mut World) {
    world.clear_all();
    let m = Vec2::splat(MAP_SIZE * 0.5);
    let (a, b) = (m - Vec2::new(200.0, 0.0), m + Vec2::new(200.0, 0.0));
    // Red: a wide line, swordsmen far ahead, tanks, medics, the General behind.
    fill_rect(world, Kind::Infantry, 0, a + Vec2::new(-10.0, -110.0), a + Vec2::new(10.0, 110.0), 2.2, Vec2::X);
    fill_rect(world, Kind::Swordsman, 0, a + Vec2::new(70.0, -30.0), a + Vec2::new(80.0, 30.0), 2.0, Vec2::X);
    fill_rect(world, Kind::Tank, 0, a + Vec2::new(20.0, -60.0), a + Vec2::new(24.0, 60.0), 30.0, Vec2::X);
    fill_rect(world, Kind::Medic, 0, a + Vec2::new(-24.0, -60.0), a + Vec2::new(-20.0, 60.0), 6.0, Vec2::X);
    world.spawn(Kind::General, 0, a - Vec2::new(40.0, 0.0), Vec2::X);
    // Blue: narrow and deep, snipers and rockets at the back.
    fill_rect(world, Kind::Infantry, 1, b + Vec2::new(-20.0, -45.0), b + Vec2::new(20.0, 45.0), 2.2, -Vec2::X);
    fill_rect(world, Kind::Sniper, 1, b + Vec2::new(30.0, -40.0), b + Vec2::new(36.0, 40.0), 3.0, -Vec2::X);
    fill_rect(world, Kind::Rocket, 1, b + Vec2::new(24.0, -20.0), b + Vec2::new(27.0, 20.0), 2.5, -Vec2::X);
    fill_rect(world, Kind::Medic, 1, b + Vec2::new(40.0, -30.0), b + Vec2::new(42.0, 30.0), 6.0, -Vec2::X);
    world.spawn(Kind::General, 1, b + Vec2::new(55.0, 0.0), -Vec2::X);
    // Cover in no man's land.
    for k in 0..4 {
        let x = m.x - 60.0 + k as f32 * 40.0;
        let y = m.y - 90.0 + (k % 2) as f32 * 60.0;
        world.walls.paint_line(Vec2::new(x, y), Vec2::new(x, y + 50.0), 1.0, crate::sim::Tile::Sandbag);
    }
    world.recount();
}

/// Generated land with an army on each side of it.
pub fn terrain_armies(world: &mut World) {
    let m = world.size() * 0.5;
    let half = world.arena * 0.5;
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - half + 20.0, m - 40.0), Vec2::new(m - half + 40.0, m + 40.0), 2.0, Vec2::X);
    fill_rect(world, Kind::Tank, 0, Vec2::new(m - half + 45.0, m - 30.0), Vec2::new(m - half + 50.0, m + 30.0), 12.0, Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + half - 40.0, m - 40.0), Vec2::new(m + half - 20.0, m + 40.0), 2.0, -Vec2::X);
    fill_rect(world, Kind::Flamer, 1, Vec2::new(m + half - 50.0, m - 30.0), Vec2::new(m + half - 44.0, m + 30.0), 2.0, -Vec2::X);
    world.place(Kind::Scout, 1, Vec2::new(m + half - 60.0, m), -Vec2::X);
}

/// Two fortified armies and a contested middle.
pub fn demo(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE;
    // Blue fortress line with gaps, sandbag nests and wire in front.
    let x_wall = m * 0.58;
    let mut y = m * 0.30;
    while y < m * 0.70 {
        world.walls.paint_line(Vec2::new(x_wall, y), Vec2::new(x_wall, y + 26.0), 2.0, Tile::Wall);
        y += 40.0;
    }
    for i in 0..6 {
        let yy = m * 0.33 + i as f32 * 52.0;
        world.walls.paint_line(Vec2::new(x_wall - 18.0, yy), Vec2::new(x_wall - 18.0, yy + 18.0), 1.4, Tile::Sandbag);
    }
    world.walls.paint_line(Vec2::new(x_wall - 40.0, m * 0.3), Vec2::new(x_wall - 40.0, m * 0.7), 2.2, Tile::Wire);
    // Scattered cover in no-man's land.
    let mut rng = fastrand::Rng::with_seed(7);
    for _ in 0..26 {
        let p = Vec2::new(m * (0.40 + rng.f32() * 0.12), m * (0.3 + rng.f32() * 0.4));
        let dir = Vec2::from_angle(rng.f32() * 3.14);
        world.walls.paint_line(p, p + dir * (4.0 + rng.f32() * 8.0), 1.0, Tile::Sandbag);
    }

    army(world, 0, Vec2::new(m * 0.30, m * 0.5), Vec2::X, 150.0, 1.25);
    army(world, 1, Vec2::new(m * 0.66, m * 0.5), -Vec2::X, 120.0, 1.25);
    world.recount();
}

/// Snipers dug in behind sandbags, swordsmen charging from out of range.
pub fn cover_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.walls.paint_line(Vec2::new(m, m - 30.0), Vec2::new(m, m + 30.0), 1.0, Tile::Sandbag);
    fill_rect(world, Kind::Sniper, 0, Vec2::new(m - 8.0, m - 25.0), Vec2::new(m - 3.0, m + 25.0), 1.6, Vec2::X);
    fill_rect(world, Kind::Swordsman, 1, Vec2::new(m + 160.0, m - 20.0), Vec2::new(m + 172.0, m + 20.0), 1.4, -Vec2::X);
    world.recount();
}

/// A tank column with infantry against riflemen behind sandbags.
pub fn tank_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.walls.paint_line(Vec2::new(m + 30.0, m - 40.0), Vec2::new(m + 30.0, m + 40.0), 1.0, Tile::Sandbag);
    world.walls.paint_line(Vec2::new(m + 10.0, m - 40.0), Vec2::new(m + 10.0, m + 40.0), 2.0, Tile::Wire);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 33.0, m - 38.0), Vec2::new(m + 40.0, m + 38.0), 1.4, -Vec2::X);
    fill_rect(world, Kind::Heavy, 1, Vec2::new(m + 42.0, m - 30.0), Vec2::new(m + 46.0, m + 30.0), 1.6, -Vec2::X);
    fill_rect(world, Kind::Tank, 0, Vec2::new(m - 60.0, m - 25.0), Vec2::new(m - 56.0, m + 25.0), 4.0, Vec2::X);
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - 75.0, m - 30.0), Vec2::new(m - 64.0, m + 30.0), 1.4, Vec2::X);
    world.recount();
}

/// Every new troop type in action: red engineers fortify an MG and a mortar
/// nest; blue attacks with a tank, rocket soldiers and infantry.
pub fn new_troops_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.spawn(Kind::MgNest, 0, Vec2::new(m - 10.0, m - 12.0), Vec2::X);
    world.spawn(Kind::MgNest, 0, Vec2::new(m - 10.0, m + 12.0), Vec2::X);
    world.spawn(Kind::MortarNest, 0, Vec2::new(m - 45.0, m), Vec2::X);
    fill_rect(world, Kind::Engineer, 0, Vec2::new(m - 30.0, m - 10.0), Vec2::new(m - 24.0, m + 10.0), 2.5, Vec2::X);
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - 22.0, m - 30.0), Vec2::new(m - 16.0, m + 30.0), 1.6, Vec2::X);
    fill_rect(world, Kind::Rocket, 0, Vec2::new(m - 36.0, m - 25.0), Vec2::new(m - 33.0, m + 25.0), 2.5, Vec2::X);
    fill_rect(world, Kind::Tank, 1, Vec2::new(m + 120.0, m - 10.0), Vec2::new(m + 124.0, m + 10.0), 5.0, -Vec2::X);
    fill_rect(world, Kind::Rocket, 1, Vec2::new(m + 110.0, m - 20.0), Vec2::new(m + 114.0, m + 20.0), 2.0, -Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 126.0, m - 35.0), Vec2::new(m + 136.0, m + 35.0), 1.5, -Vec2::X);
    world.recount();
}

/// Rocket soldiers against a few tanks in the open.
pub fn antitank_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    fill_rect(world, Kind::Rocket, 0, Vec2::new(m - 50.0, m - 20.0), Vec2::new(m - 46.0, m + 20.0), 2.5, Vec2::X);
    fill_rect(world, Kind::Tank, 1, Vec2::new(m + 50.0, m - 10.0), Vec2::new(m + 54.0, m + 10.0), 5.0, -Vec2::X);
    world.recount();
}

/// One Flash against an entrenched mixed army (with a tank and a wall line).
pub fn flash_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.spawn(Kind::Flash, 0, Vec2::new(m - 80.0, m), Vec2::X);
    world.walls.paint_line(Vec2::new(m + 20.0, m - 30.0), Vec2::new(m + 20.0, m + 30.0), 1.0, crate::sim::Tile::Wall);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 30.0, m - 25.0), Vec2::new(m + 45.0, m + 25.0), 1.6, -Vec2::X);
    fill_rect(world, Kind::Swordsman, 1, Vec2::new(m + 47.0, m - 15.0), Vec2::new(m + 52.0, m + 15.0), 1.6, -Vec2::X);
    world.spawn(Kind::Tank, 1, Vec2::new(m + 60.0, m), -Vec2::X);
    world.recount();
}

/// A Super Railgunner and a Shardbearer against a dug-in mixed army behind a wall.
pub fn heroes_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.spawn(Kind::SuperRailgunner, 0, Vec2::new(m - 60.0, m - 8.0), Vec2::X);
    world.spawn(Kind::Shardbearer, 0, Vec2::new(m - 30.0, m + 8.0), Vec2::X);
    world.walls.paint_line(Vec2::new(m - 10.0, m - 30.0), Vec2::new(m - 10.0, m + 30.0), 1.0, crate::sim::Tile::Wall);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m, m - 20.0), Vec2::new(m + 12.0, m + 20.0), 1.6, -Vec2::X);
    fill_rect(world, Kind::Swordsman, 1, Vec2::new(m + 14.0, m - 10.0), Vec2::new(m + 18.0, m + 10.0), 1.6, -Vec2::X);
    world.recount();
}

/// Zeus against an army with tanks, part of it behind a wall.
pub fn zeus_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.spawn(Kind::Zeus, 0, Vec2::new(m - 70.0, m), Vec2::X);
    world.walls.paint_line(Vec2::new(m + 20.0, m - 30.0), Vec2::new(m + 20.0, m + 30.0), 1.0, crate::sim::Tile::Wall);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 24.0, m - 30.0), Vec2::new(m + 44.0, m + 30.0), 1.6, -Vec2::X);
    fill_rect(world, Kind::Swordsman, 1, Vec2::new(m, m - 30.0), Vec2::new(m + 12.0, m + 30.0), 1.6, -Vec2::X);
    fill_rect(world, Kind::Tank, 1, Vec2::new(m + 52.0, m - 20.0), Vec2::new(m + 58.0, m + 20.0), 10.0, -Vec2::X);
    world.recount();
}

/// Two barracks feeding a fight across a half-wall line.
pub fn barracks_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.walls.paint_line(Vec2::new(m - 12.0, m - 30.0), Vec2::new(m - 12.0, m + 30.0), 1.0, Tile::HalfWall);
    world.place(Kind::Barracks, 0, Vec2::new(m - 35.0, m - 10.0), Vec2::X);
    world.place(Kind::Infantry, 0, Vec2::new(m - 35.0, m - 10.0), Vec2::X);
    world.place(Kind::Barracks, 0, Vec2::new(m - 35.0, m + 12.0), Vec2::X);
    world.place(Kind::Barracks, 1, Vec2::new(m + 45.0, m), -Vec2::X);
    world.place(Kind::Swordsman, 1, Vec2::new(m + 45.0, m), -Vec2::X);
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - 16.0, m - 25.0), Vec2::new(m - 14.0, m + 25.0), 1.4, Vec2::X);
    let pv = FormationPreview {
        kind: Kind::Swordsman,
        team: 1,
        a: Vec2::new(m + 18.0, m - 25.0),
        b: Vec2::new(m + 32.0, m + 25.0),
        spacing: 1.3,
        block: 5,
        facing: -Vec2::X,
    };
    place_formation(world, &pv);
    world.recount();
}

/// A marching army of riflemen and swordsmen against riflemen in no order,
/// with a wall in the way that has one gap in it.
pub fn formation_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.walls.paint_line(Vec2::new(m - 45.0, m + 2.0), Vec2::new(m - 45.0, m + 30.0), 1.0, Tile::Wall);
    world.walls.paint_line(Vec2::new(m - 45.0, m + 46.0), Vec2::new(m - 45.0, m + 60.0), 1.0, Tile::Wall);
    let mut block = |kind, team, x0: f32, x1: f32, facing| {
        let (a, b) = (Vec2::new(m + x0, m - 45.0), Vec2::new(m + x1, m + 45.0));
        place_formation(world, &FormationPreview { kind, team, a, b, spacing: 1.4, block: 8, facing });
    };
    block(Kind::Swordsman, 0, -80.0, -70.0, Vec2::X);
    block(Kind::Infantry, 0, -120.0, -85.0, Vec2::X);
    block(Kind::Medic, 0, -128.0, -125.0, Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 50.0, m - 45.0), Vec2::new(m + 75.0, m + 45.0), 1.4, -Vec2::X);
    world.recount();
}

/// Riflemen guarding a flag against a bigger force.
pub fn flag_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.place(Kind::Flag, 0, Vec2::new(m, m), Vec2::X);
    world.place_defend = true;
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - 12.0, m - 12.0), Vec2::new(m + 12.0, m + 12.0), 2.4, Vec2::X);
    // Placed elsewhere: they come to the flag.
    let (a, b) = (Vec2::new(m - 90.0, m + 35.0), Vec2::new(m - 60.0, m + 55.0));
    place_formation(world, &FormationPreview { kind: Kind::Heavy, team: 0, a, b, spacing: 1.8, block: 6, facing: Vec2::X });
    world.place_defend = false;
    fill_rect(world, Kind::Swordsman, 1, Vec2::new(m + 70.0, m - 20.0), Vec2::new(m + 80.0, m + 20.0), 1.5, -Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 85.0, m - 20.0), Vec2::new(m + 95.0, m + 20.0), 1.5, -Vec2::X);
    world.recount();
}

/// A garrisoned fort with an army marching on its gate.
pub fn fort_test(world: &mut World, fort: Fort) {
    world.clear_all();
    let m = Vec2::splat(MAP_SIZE * 0.5 + 1.0);
    world.place_fort(fort, Gate::Down, 0, m);
    let r = if fort == Fort::Simple { 22.0 } else { 48.0 };
    let mut rng = fastrand::Rng::with_seed(7);
    let mut spots: Vec<Vec2> = Vec::new();
    world.place_defend = true;
    while spots.len() < 240 {
        let p = m + Vec2::new(rng.f32() * 2.0 - 1.0, rng.f32() * 2.0 - 1.0) * r;
        let kind = [Kind::Infantry, Kind::Heavy, Kind::Infantry, Kind::Heavy, Kind::Sniper, Kind::Medic][spots.len() % 6];
        if p.distance(m) > 3.0 && spots.iter().all(|q| q.distance(p) > 1.3) && world.place(kind, 0, p, Vec2::Y) {
            spots.push(p);
        }
    }
    world.place_defend = false;
    for (i, k) in [Kind::Infantry, Kind::Heavy, Kind::Swordsman, Kind::Medic].into_iter().enumerate() {
        let y = m.y + 130.0 + i as f32 * 12.0;
        fill_rect(world, k, 1, Vec2::new(m.x - 60.0, y), Vec2::new(m.x + 60.0, y + 6.0), 1.6, -Vec2::Y);
    }
    world.recount();
}

/// A fort filled wall to wall, more defenders on their way to it, and a big
/// army at the gate.
pub fn packed_fort_test(world: &mut World) {
    world.clear_all();
    let m = Vec2::splat(MAP_SIZE * 0.5 + 1.0);
    world.place_fort(Fort::Advanced, Gate::Down, 0, m);
    world.place_defend = true;
    fill_rect(world, Kind::Infantry, 0, m - 62.0, m + 62.0, 2.0, Vec2::Y);
    fill_rect(world, Kind::Infantry, 0, m + Vec2::new(-60.0, -130.0), m + Vec2::new(60.0, -110.0), 2.0, Vec2::Y);
    world.place_defend = false;
    for (i, k) in [Kind::Heavy, Kind::Medic, Kind::Heavy, Kind::Heavy].into_iter().enumerate() {
        let y = m.y + 110.0 + i as f32 * 24.0;
        fill_rect(world, k, 1, Vec2::new(m.x - 90.0, y), Vec2::new(m.x + 90.0, y + 20.0), 1.5, -Vec2::Y);
    }
    world.recount();
}

/// Barracks behind a wall with one narrow breach, and formations outside.
pub fn siege_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    for (a, b) in [((0.0, -60.0), (0.0, -3.0)), ((0.0, 3.0), (0.0, 25.0)), ((0.0, 25.0), (-80.0, 25.0)), ((0.0, -60.0), (-80.0, -60.0)), ((-80.0, -60.0), (-80.0, 25.0))] {
        world.walls.paint_line(Vec2::new(m + a.0, m + a.1), Vec2::new(m + b.0, m + b.1), 1.0, Tile::Wall);
    }
    for k in 0..5 {
        let p = Vec2::new(m - 45.0 - (k % 2) as f32 * 8.0, m - 30.0 + k as f32 * 10.0);
        world.place(Kind::Barracks, 0, p, Vec2::X);
        world.place(Kind::Infantry, 0, p, Vec2::X);
    }
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - 36.0, m - 12.0), Vec2::new(m - 30.0, m + 12.0), 1.5, Vec2::X);
    let (a, b) = (Vec2::new(m + 50.0, m - 60.0), Vec2::new(m + 130.0, m + 60.0));
    place_formation(world, &FormationPreview { kind: Kind::Infantry, team: 2, a, b, spacing: 1.5, block: 8, facing: -Vec2::X });
    world.recount();
}

/// The heavy one: a packed advanced fort, and an army of 14,000 pushing in.
pub fn big_siege_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.place_fort(Fort::Advanced, Gate::Down, 5, Vec2::splat(m));
    world.place_defend = true;
    for (kind, a, b) in [
        (Kind::Infantry, (-38.0, -40.0), (38.0, -12.0)),
        (Kind::Infantry, (-38.0, -12.0), (-22.0, 30.0)),
        (Kind::Infantry, (22.0, -12.0), (38.0, 30.0)),
        (Kind::Heavy, (-38.0, 22.0), (38.0, 34.0)),
        (Kind::Engineer, (-18.0, -10.0), (18.0, -4.0)),
        (Kind::Rocket, (-18.0, -4.0), (18.0, 4.0)),
    ] {
        fill_rect(world, kind, 5, Vec2::new(m + a.0, m + a.1), Vec2::new(m + b.0, m + b.1), 1.3, Vec2::Y);
    }
    for x in [-28.0, 28.0] {
        let p = Vec2::new(m + x, m - 46.0);
        world.place_rate = 60.0;
        world.place(Kind::Barracks, 5, p, Vec2::Y);
        world.place(Kind::Infantry, 5, p, Vec2::Y);
    }
    for x in [-6.0, 0.0, 6.0] {
        world.place(Kind::Flash, 5, Vec2::new(m + x, m + 50.0), Vec2::Y);
    }
    world.place_rate = World::new().place_rate;
    world.place_defend = false;
    // They only know what their scouts tell them.
    world.place_intel = false;
    for x in [-100.0, 0.0, 100.0] {
        world.place(Kind::Scout, 1, Vec2::new(m + x, m + 94.0), -Vec2::Y);
    }
    for (kind, a, b, spacing) in [
        (Kind::Infantry, (-120.0, 95.0), (120.0, 190.0), 1.5),
        (Kind::Heavy, (-40.0, 85.0), (40.0, 93.0), 1.6),
        (Kind::Medic, (-120.0, 192.0), (120.0, 198.0), 1.8),
        (Kind::Sniper, (-120.0, 200.0), (120.0, 222.0), 1.6),
        (Kind::Tank, (-70.0, 225.0), (70.0, 240.0), 7.0),
    ] {
        let (a, b) = (Vec2::new(m + a.0, m + a.1), Vec2::new(m + b.0, m + b.1));
        place_formation(world, &FormationPreview { kind, team: 1, a, b, spacing, block: 10, facing: -Vec2::Y });
    }
    world.place_intel = true;
    world.recount();
}

/// Four of Zeus hold an advanced fort against 24,000, with 28,000 looking on.
pub fn gods_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.place_fort(Fort::Advanced, Gate::Down, 6, Vec2::new(m, 200.0));
    world.place_defend = true;
    for k in 0..4 {
        world.place(Kind::Zeus, 6, Vec2::new(m - 8.0 + (k % 2) as f32 * 2.5, 196.0 + (k / 2) as f32 * 2.5), Vec2::Y);
    }
    world.place_defend = false;
    world.place_intel = false;
    for (kind, team, a, b) in [
        (Kind::Heavy, 0, (-110.0, 290.0), (110.0, 420.0)),
        (Kind::Rocket, 0, (-110.0, 425.0), (110.0, 490.0)),
        (Kind::Sniper, 2, (-300.0, 660.0), (300.0, 740.0)),
    ] {
        let (a, b) = (Vec2::new(m + a.0, a.1), Vec2::new(m + b.0, b.1));
        place_formation(world, &FormationPreview { kind, team, a, b, spacing: 1.2, block: 8, facing: -Vec2::Y });
    }
    world.place_intel = true;
    world.recount();
}

/// A walled-in corner with a flag, and a crowd coming in through the gap to
/// defend it.
pub fn guards_test(world: &mut World) {
    world.clear_all();
    world.walls.paint_line(Vec2::new(48.0, 0.0), Vec2::new(48.0, 44.0), 1.0, Tile::Wall);
    world.walls.paint_line(Vec2::new(0.0, 50.0), Vec2::new(44.0, 50.0), 1.0, Tile::Wall);
    world.place(Kind::Flag, 0, Vec2::new(3.0, 3.0), Vec2::X);
    world.place_defend = true;
    fill_rect(world, Kind::Heavy, 0, Vec2::new(70.0, 70.0), Vec2::new(130.0, 110.0), 1.8, Vec2::X);
    fill_rect(world, Kind::Infantry, 0, Vec2::new(70.0, 112.0), Vec2::new(130.0, 150.0), 1.8, Vec2::X);
    fill_rect(world, Kind::Medic, 0, Vec2::new(132.0, 70.0), Vec2::new(144.0, 150.0), 2.4, Vec2::X);
    world.place_defend = false;
    world.place(Kind::Barracks, 1, Vec2::new(900.0, 900.0), -Vec2::X);
    world.recount();
}

/// A big army without intel behind a wall, its scout, and enemies out of sight.
pub fn scout_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.walls.paint_line(Vec2::new(m + 20.0, m - 40.0), Vec2::new(m + 20.0, m + 25.0), 1.0, Tile::Wall);
    world.place_intel = false;
    fill_rect(world, Kind::Infantry, 0, Vec2::new(m - 60.0, m - 30.0), Vec2::new(m, m + 30.0), 1.5, Vec2::X);
    world.place(Kind::Scout, 0, Vec2::new(m + 10.0, m), Vec2::X);
    world.place_intel = true;
    fill_rect(world, Kind::MgNest, 1, Vec2::new(m + 260.0, m - 20.0), Vec2::new(m + 264.0, m + 20.0), 8.0, -Vec2::X);
    world.recount();
}

/// A wave of bombers running at a rifle line.
pub fn bombers_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    fill_rect(world, Kind::Bomber, 0, Vec2::new(m - 45.0, m - 20.0), Vec2::new(m - 36.0, m + 20.0), 2.0, Vec2::X);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m + 10.0, m - 25.0), Vec2::new(m + 16.0, m + 25.0), 1.4, -Vec2::X);
    world.recount();
}

/// Four big armies in the corners. `per_team` troops each (approx).
pub fn stress(world: &mut World, per_team: usize) {
    world.clear_all();
    let m = MAP_SIZE;
    let spacing = 1.2;
    let side = ((per_team as f32).sqrt() * spacing).min(m * 0.38);
    let corners = [
        Vec2::new(m * 0.25, m * 0.25),
        Vec2::new(m * 0.75, m * 0.25),
        Vec2::new(m * 0.25, m * 0.75),
        Vec2::new(m * 0.75, m * 0.75),
    ];
    for (t, c) in corners.iter().enumerate() {
        let f = toward_center(*c);
        let face = if t % 2 == 0 { Vec2::new(f.x.signum(), 0.0) } else { Vec2::new(0.0, f.y.signum()) };
        army(world, t as u8, *c, face, side, spacing);
    }
    // A central keep everyone fights around.
    let c = Vec2::splat(m * 0.5);
    for k in 0..4 {
        let a = std::f32::consts::FRAC_PI_2 * k as f32;
        let p0 = c + Vec2::from_angle(a) * 30.0;
        let p1 = c + Vec2::from_angle(a + 1.1) * 30.0;
        world.walls.paint_line(p0, p1, 2.0, Tile::Wall);
    }
    world.recount();
}
