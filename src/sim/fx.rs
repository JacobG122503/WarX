//! Purely visual effects owned by the sim so they pause / speed up with it.

use glam::Vec2;

pub const MAX_PARTICLES: usize = 120_000;
pub const MAX_TRACERS: usize = 80_000;
pub const MAX_BEAMS: usize = 8_000;
/// Decals pile up while the window is hidden and nothing is drawn.
const MAX_NEW_DECALS: usize = 400_000;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum PKind {
    Glow = 0,
    Smoke = 2,
    Blood = 3,
    Ring = 4,
    Spark = 5,
}

impl PKind {
    pub fn additive(self) -> bool {
        matches!(self, PKind::Glow | PKind::Ring | PKind::Spark)
    }
}

#[derive(Clone, Copy)]
pub struct Particle {
    pub pos: Vec2,
    pub vel: Vec2,
    pub life: f32,
    pub max_life: f32,
    pub size: f32,
    pub grow: f32,
    pub drag: f32,
    pub color: [f32; 4],
    pub kind: PKind,
}

#[derive(Clone, Copy)]
pub struct Decal {
    pub pos: Vec2,
    pub size: f32,
    pub rot: f32,
    pub color: [f32; 4],
    /// 0 blood splat, 1 corpse, 2 scorch / dust
    pub kind: u32,
    pub seed: f32,
}

#[derive(Clone, Copy)]
pub struct Tracer {
    pub from: Vec2,
    pub to: Vec2,
    pub t: f32,
    pub dur: f32,
    /// Unit to damage on arrival (NONE for a miss).
    pub target: u32,
    pub dmg: f32,
    pub team: u8,
    /// Wall cell to damage on arrival (NONE if none).
    pub wall: u32,
    pub width: f32,
    pub color: [f32; 3],
    pub len: f32,
    /// Explosion radius on arrival (0 = plain bullet).
    pub splash: f32,
    /// Fraction of armor the explosion ignores.
    pub pierce: f32,
    /// Shot by a scout: says nothing about where its army is.
    pub scout: bool,
    /// 0 bullet, 1 rocket (smoke trail), 2 mortar shell (arcs).
    pub style: u8,
    /// Nobody in particular was aimed at: it hits whatever it meets on its way.
    pub live: bool,
    /// Fired by the player.
    pub own: bool,
    /// Kills whoever it hits (see `Kind::kills_outright`).
    pub lethal: bool,
}

/// A railgun's discharge, from the muzzle to where the slug went: a
/// white-hot core in a team-colored glow, wound round by a double helix
/// that uncoils and comes apart as it fades.
#[derive(Clone, Copy)]
pub struct Beam {
    pub from: Vec2,
    pub to: Vec2,
    pub life: f32,
    pub max_life: f32,
    pub width: f32,
    pub color: [f32; 3],
    /// Sets where the helix starts winding, so no two look alike.
    pub seed: f32,
}

#[derive(Default)]
pub struct Fx {
    pub particles: Vec<Particle>,
    pub beams: Vec<Beam>,
    /// Decals waiting to be stamped into the persistent decal texture.
    pub new_decals: Vec<Decal>,
    /// Set when the decal layer should be wiped (reset / clear).
    pub clear_decals: bool,
}

impl Particle {
    /// How it looked `ago` seconds ago (but not before it appeared).
    pub fn back(&self, ago: f32) -> Particle {
        let ago = ago.min(self.max_life - self.life).max(0.0);
        Particle { pos: self.pos - self.vel * ago, life: self.life + ago, size: self.size - self.grow * ago, ..*self }
    }
}

impl Fx {
    #[inline]
    pub fn spawn(&mut self, p: Particle) {
        if self.particles.len() < MAX_PARTICLES {
            self.particles.push(p);
        }
    }

    #[inline]
    pub fn decal(&mut self, d: Decal) {
        if self.new_decals.len() < MAX_NEW_DECALS {
            self.new_decals.push(d);
        }
    }

    #[inline]
    pub fn beam(&mut self, b: Beam) {
        if self.beams.len() < MAX_BEAMS {
            self.beams.push(b);
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.beams.retain_mut(|b| {
            b.life -= dt;
            b.life > 0.0
        });
        self.particles.retain_mut(|p| {
            p.life -= dt;
            if p.life <= 0.0 {
                return false;
            }
            p.pos += p.vel * dt;
            p.vel *= (1.0 - p.drag * dt).max(0.0);
            p.size += p.grow * dt;
            true
        });
    }

    pub fn clear(&mut self) {
        self.particles.clear();
        self.beams.clear();
        self.new_decals.clear();
        self.clear_decals = true;
    }
}
