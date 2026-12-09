//! Preset battles and placement helpers.

use crate::sim::{Kind, Tile, World, MAP_SIZE};
use glam::Vec2;

/// Fill an axis-aligned rectangle with a grid of units. Returns the count spawned.
pub fn fill_rect(world: &mut World, kind: Kind, team: u8, a: Vec2, b: Vec2, spacing: f32, facing: Vec2) -> usize {
    let mn = a.min(b);
    let mx = a.max(b);
    let spacing = spacing.max(kind.stats().radius * 2.05);
    let nx = ((mx.x - mn.x) / spacing).floor() as i32 + 1;
    let ny = ((mx.y - mn.y) / spacing).floor() as i32 + 1;
    let mut count = 0;
    let mut rng = fastrand::Rng::with_seed((a.x * 7.0 + a.y * 13.0 + b.x * 17.0) as u64);
    for iy in 0..ny {
        for ix in 0..nx {
            let jitter = Vec2::new(rng.f32() - 0.5, rng.f32() - 0.5) * spacing * 0.15;
            let p = mn + Vec2::new(ix as f32, iy as f32) * spacing + jitter;
            if world.spawn(kind, team, p, facing) {
                count += 1;
            }
        }
    }
    count
}

/// How many units `fill_rect` would place (for previews).
pub fn rect_count(kind: Kind, a: Vec2, b: Vec2, spacing: f32) -> usize {
    let mn = a.min(b);
    let mx = a.max(b);
    let spacing = spacing.max(kind.stats().radius * 2.05);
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
