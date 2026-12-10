//! Preset battles and placement helpers.

use crate::sim::{Kind, Tile, World, MAP_SIZE};
use glam::Vec2;

/// A formation the player is currently dragging out: a filled box from
/// corner `a` to corner `b` (ranks == 0), or a battle line whose front runs
/// from `a` to `b`, `ranks` deep, facing `facing`.
#[derive(Clone, Copy)]
pub struct FormationPreview {
    pub kind: Kind,
    pub team: u8,
    pub a: Vec2,
    pub b: Vec2,
    pub spacing: f32,
    pub ranks: u32,
    pub facing: Vec2,
}

impl FormationPreview {
    pub fn boxed(kind: Kind, team: u8, a: Vec2, b: Vec2, spacing: f32, facing: Vec2) -> Self {
        Self { kind, team, a, b, spacing, ranks: 0, facing }
    }
}

/// Which way a battle line from `a` to `b` faces: square to the line, on the
/// side `toward` points to.
pub fn line_facing(a: Vec2, b: Vec2, toward: Vec2) -> Vec2 {
    let Some(t) = (b - a).try_normalize() else { return toward };
    let nrm = Vec2::new(-t.y, t.x);
    if nrm.dot(toward) >= 0.0 {
        nrm
    } else {
        -nrm
    }
}

/// Every position of a formation (box or ranks), in a deterministic order.
pub fn preview_positions(pv: &FormationPreview, mut f: impl FnMut(Vec2)) {
    if pv.ranks == 0 {
        formation_positions(pv.kind, pv.a, pv.b, pv.spacing, f);
        return;
    }
    let sp = pv.spacing.max(min_spacing(pv.kind));
    let len = pv.a.distance(pv.b);
    let t = (pv.b - pv.a).try_normalize().unwrap_or(Vec2::new(-pv.facing.y, pv.facing.x));
    let mut rng = fastrand::Rng::with_seed((pv.a.x * 7.0 + pv.a.y * 13.0 + sp * 17.0) as u64);
    for r in 0..pv.ranks {
        // Odd ranks sit in the gaps of the rank in front (staggered).
        let off = if r % 2 == 1 { sp * 0.5 } else { 0.0 };
        if off > len && r > 0 {
            continue;
        }
        let n = ((len - off).max(0.0) / sp).floor() as u32 + 1;
        for k in 0..n {
            let jitter = Vec2::new(rng.f32() - 0.5, rng.f32() - 0.5) * sp * 0.1;
            f(pv.a + t * (off + k as f32 * sp) - pv.facing * (r as f32 * sp) + jitter);
        }
    }
}

/// How many troops a formation would place (for the drag label).
pub fn preview_count(pv: &FormationPreview) -> usize {
    if pv.ranks == 0 {
        return rect_count(pv.kind, pv.a, pv.b, pv.spacing);
    }
    let mut n = 0;
    preview_positions(pv, |_| n += 1);
    n
}

/// Place a formation for real. Returns the count spawned.
pub fn place_formation(world: &mut World, pv: &FormationPreview) -> usize {
    let mut count = 0;
    preview_positions(pv, |p| {
        if world.place(pv.kind, pv.team, p, pv.facing) {
            count += 1;
        }
    });
    count
}

/// Closest two troops of a kind are packed in a formation.
fn min_spacing(kind: Kind) -> f32 {
    let r = kind.stats().radius;
    if kind == Kind::Tank {
        r * 2.7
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

/// A Reaper and a Shardbearer against a dug-in mixed army behind a wall.
pub fn heroes_test(world: &mut World) {
    world.clear_all();
    let m = MAP_SIZE * 0.5;
    world.spawn(Kind::Reaper, 0, Vec2::new(m - 60.0, m - 8.0), Vec2::X);
    world.spawn(Kind::Shardbearer, 0, Vec2::new(m - 30.0, m + 8.0), Vec2::X);
    world.walls.paint_line(Vec2::new(m - 10.0, m - 30.0), Vec2::new(m - 10.0, m + 30.0), 1.0, crate::sim::Tile::Wall);
    fill_rect(world, Kind::Infantry, 1, Vec2::new(m, m - 20.0), Vec2::new(m + 12.0, m + 20.0), 1.6, -Vec2::X);
    fill_rect(world, Kind::Swordsman, 1, Vec2::new(m + 14.0, m - 10.0), Vec2::new(m + 18.0, m + 10.0), 1.6, -Vec2::X);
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
        a: Vec2::new(m + 25.0, m - 25.0),
        b: Vec2::new(m + 25.0, m + 25.0),
        spacing: 1.4,
        ranks: 3,
        facing: -Vec2::X,
    };
    place_formation(world, &pv);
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
