//! Battle audio: weapon sounds, all synthesized but the blades, a small real-time
//! mixer on the cpal audio thread, and a bed of distant gunfire whose density
//! follows how much fighting is on screen.
//!
//! Tens of thousands of shots per second can't each get a voice (and stacking
//! hundreds of overlapping cracks just sounds like static), so only a small,
//! rate-limited selection of on-screen shots plays up close. Distant, muffled
//! shots represent the rest of the battle.

use crate::camera::Camera;
use crate::sim::world::{SoundEvent, SoundKind};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use glam::Vec2;
use std::f32::consts::{PI, TAU};
use std::sync::mpsc;

const VARIANTS: usize = 3;
const KINDS: usize = 18;
/// Bank slots after the per-kind sounds: muffled far-away rifle shots.
const DISTANT_BASE: usize = KINDS * VARIANTS;
const DISTANT_VARIANTS: usize = 4;
/// And after those, the sword hits past the first `VARIANTS`.
const MORE_SWORDS: usize = DISTANT_BASE + DISTANT_VARIANTS;

/// Blades clashing, recorded by StarNinjas (CC0): 16-bit mono WAVs.
const SWORDS: [&[u8]; 8] = [
    include_bytes!("../assets/sounds/sword_1.wav"),
    include_bytes!("../assets/sounds/sword_2.wav"),
    include_bytes!("../assets/sounds/sword_3.wav"),
    include_bytes!("../assets/sounds/sword_4.wav"),
    include_bytes!("../assets/sounds/sword_5.wav"),
    include_bytes!("../assets/sounds/sword_6.wav"),
    include_bytes!("../assets/sounds/sword_7.wav"),
    include_bytes!("../assets/sounds/sword_8.wav"),
];
/// 12-gauge shots from the Free Firearm Sound Library (CC0), the same format.
const SHOTGUNS: [&[u8]; VARIANTS] = [
    include_bytes!("../assets/sounds/shotgun_1.wav"),
    include_bytes!("../assets/sounds/shotgun_2.wav"),
    include_bytes!("../assets/sounds/shotgun_3.wav"),
];
const RECORDING_SR: f32 = 48_000.0;
const WAV_HEADER: usize = 44;
/// They were made with knives.
const SWORD_PITCH: f32 = 0.8;
const MAX_VOICES: usize = 48;
/// Most voices the big sounds (booms, cannons, rockets...) may hold at once,
/// so their long tails can never crowd out gunfire.
const MAX_HEAVY: usize = 20;
/// Samples per block of the loudness envelope used for voice stealing.
const ENV_BLOCK: usize = 256;
/// Voices whose remaining peak level falls below this are retired early.
const SILENT: f32 = 0.0008;

/// Close-up light weapon shots (rifle, LMG, pistol, sword) started per second.
const LIGHT_RATE: f32 = 14.0;
/// Distant shots per second at full battle intensity.
const DISTANT_RATE: f32 = 11.0;

enum Msg {
    Play { sample: usize, gain: f32, pan: f32, rate: f32 },
    Ambience(f32),
    Master(f32),
}

pub struct Audio {
    _stream: cpal::Stream,
    tx: mpsc::Sender<Msg>,
    rng: fastrand::Rng,
    last_master: f32,
    shots_per_sec: f32,
    /// Playback-rate multiplier from the game speed (set each update).
    speed_rate: f32,
    light_tokens: f32,
    distant_tokens: f32,
    /// Budgets of the kinds that have their own, indexed by SoundKind.
    own_tokens: [f32; KINDS],
    scratch: Vec<u32>,
}

struct Voice {
    sample: usize,
    pos: f32,
    rate: f32,
    gl: f32,
    gr: f32,
    /// 1 while playing; ramps to 0 when the voice is stolen.
    fade: f32,
    releasing: bool,
}

struct Mixer {
    bank: Vec<Vec<f32>>,
    /// Per sample, per ENV_BLOCK: the loudest it will still get from here on.
    tails: Vec<Vec<f32>>,
    voices: Vec<Voice>,
    rx: mpsc::Receiver<Msg>,
    channels: usize,
    master: f32,
    master_target: f32,
    amb: f32,
    amb_target: f32,
    rumble: f32,
    rumble_lp: f32,
    lim_env: f32,
    lim_release: f32,
    rng: u32,
    sr: f32,
}

/// For each block, the peak level of everything from that block to the end
/// (non-increasing). Tells how loud a voice still is, not how loud it started.
fn tail_envelope(s: &[f32]) -> Vec<f32> {
    let mut env: Vec<f32> = s.chunks(ENV_BLOCK).map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs()))).collect();
    for i in (0..env.len().saturating_sub(1)).rev() {
        env[i] = env[i].max(env[i + 1]);
    }
    env
}

impl Mixer {
    fn new(bank: Vec<Vec<f32>>, rx: mpsc::Receiver<Msg>, channels: usize, sr: f32) -> Self {
        let tails = bank.iter().map(|s| tail_envelope(s)).collect();
        Mixer {
            bank,
            tails,
            voices: Vec::with_capacity(MAX_VOICES + 16),
            rx,
            channels,
            master: 0.0,
            master_target: 0.0,
            amb: 0.0,
            amb_target: 0.0,
            rumble: 0.0,
            rumble_lp: 0.0,
            lim_env: 0.0,
            // Short release: loud hits duck the mix only briefly instead of pumping.
            lim_release: (-1.0 / (0.08 * sr)).exp(),
            rng: 0x9E3779B9,
            sr,
        }
    }

    /// How loud a voice is from now on (peak, both channels).
    #[inline]
    fn level(tails: &[Vec<f32>], v: &Voice) -> f32 {
        let t = &tails[v.sample];
        let b = (v.pos as usize / ENV_BLOCK).min(t.len().saturating_sub(1));
        t.get(b).copied().unwrap_or(0.0) * (v.gl + v.gr) * v.fade
    }

    #[inline]
    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    fn start(&mut self, sample: usize, gain: f32, pan: f32, rate: f32) {
        if sample >= self.bank.len() || !gain.is_finite() || !pan.is_finite() || !(rate > 0.0 && rate.is_finite()) {
            return;
        }
        let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
        let voice = Voice { sample, pos: 0.0, rate, gl: a.cos() * gain, gr: a.sin() * gain, fade: 1.0, releasing: false };
        if is_heavy_sample(sample) {
            // Heavy sounds share their own capped pool: a new boom replaces
            // the quietest one still ringing.
            let tails = &self.tails;
            let heavy = self.voices.iter().filter(|v| !v.releasing && is_heavy_sample(v.sample)).count();
            if heavy >= MAX_HEAVY {
                if let Some((_, v)) = self
                    .voices
                    .iter_mut()
                    .filter(|v| !v.releasing && is_heavy_sample(v.sample))
                    .map(|v| (Self::level(tails, v), v))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                {
                    v.releasing = true;
                }
            }
        }
        let active = self.voices.iter().filter(|v| !v.releasing).count();
        if active >= MAX_VOICES {
            // Steal whichever voice is quietest *from here on* (a fading echo
            // tail, not a fresh shot), if the new sound is louder. A short
            // fade keeps the cut from clicking.
            let tails = &self.tails;
            let new_level = Self::level(tails, &voice);
            let quietest = self
                .voices
                .iter_mut()
                .filter(|v| !v.releasing)
                .map(|v| (Self::level(tails, v), v))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match quietest {
                Some((l, v)) if l < new_level => v.releasing = true,
                _ => return,
            }
        }
        self.voices.push(voice);
    }

    fn fill(&mut self, out: &mut [f32]) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Play { sample, gain, pan, rate } => self.start(sample, gain, pan, rate),
                Msg::Ambience(v) => self.amb_target = v,
                Msg::Master(v) => self.master_target = v,
            }
        }
        let ch = self.channels.max(1);
        let lp_r = 1.0 - (-2.0 * PI * 70.0 / self.sr).exp();
        let fade_step = 1.0 / (0.006 * self.sr);
        for frame in out.chunks_mut(ch) {
            let mut l = 0.0;
            let mut r = 0.0;
            for v in &mut self.voices {
                let buf = &self.bank[v.sample];
                let i = v.pos as usize;
                if i + 1 < buf.len() {
                    let f = v.pos - i as f32;
                    let s = (buf[i] + (buf[i + 1] - buf[i]) * f) * v.fade;
                    l += s * v.gl;
                    r += s * v.gr;
                }
                v.pos += v.rate;
                if v.releasing {
                    v.fade -= fade_step;
                }
            }

            // Low battle rumble under everything.
            self.amb += (self.amb_target - self.amb) * 0.00005;
            self.master += (self.master_target - self.master) * 0.001;
            if self.amb > 0.001 {
                self.rumble += lp_r * (self.rand() - self.rumble);
                self.rumble_lp += lp_r * (self.rumble - self.rumble_lp);
                let rb = self.rumble_lp * 4.0 * self.amb;
                l += rb;
                r += rb;
            }

            // Peak limiter: instant attack, smooth release. Keeps loud moments
            // clean instead of clipping them into distortion.
            let mut l = l * self.master;
            let mut r = r * self.master;
            // Never let one bad value poison the limiter (it would stay NaN and
            // mute everything from then on).
            if !l.is_finite() || !r.is_finite() {
                l = 0.0;
                r = 0.0;
            }
            if !self.lim_env.is_finite() {
                self.lim_env = 0.0;
            }
            let peak = l.abs().max(r.abs());
            if peak > self.lim_env {
                self.lim_env = peak;
            } else {
                self.lim_env = peak + (self.lim_env - peak) * self.lim_release;
            }
            const CEIL: f32 = 0.85;
            if self.lim_env > CEIL {
                let g = CEIL / self.lim_env;
                l *= g;
                r *= g;
            }
            frame[0] = l.clamp(-1.0, 1.0);
            if ch > 1 {
                frame[1] = r.clamp(-1.0, 1.0);
                for x in frame.iter_mut().skip(2) {
                    *x = 0.0;
                }
            }
        }
        let bank = &self.bank;
        let tails = &self.tails;
        // Drop finished voices and ones whose remaining tail is inaudible, so
        // near-silent echoes don't hold slots that real shots need.
        self.voices.retain(|v| (v.pos as usize) + 1 < bank[v.sample].len() && v.fade > 0.0 && Self::level(tails, v) > SILENT);
    }
}

// ------------------------------------------------------------------ synthesis

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

#[inline]
fn lp_coef(hz: f32, sr: f32) -> f32 {
    1.0 - (-2.0 * PI * hz / sr).exp()
}

struct GunParams {
    dur: f32,
    crack_decay: f32,
    crack_gain: f32,
    body_hz: f32,
    body_decay: f32,
    body_gain: f32,
    tail_decay: f32,
    tail_lp: f32,
    tail_gain: f32,
    /// (delay seconds, gain) reflections, like a shot echoing off terrain.
    echoes: &'static [(f32, f32)],
}

fn finish(mut s: Vec<f32>, sr: f32) -> Vec<f32> {
    for x in s.iter_mut() {
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
    let fade = (0.03 * sr) as usize;
    let n = s.len();
    for (i, x) in s.iter_mut().enumerate() {
        *x *= 0.9 / peak;
        if i + fade > n {
            *x *= (n - i) as f32 / fade as f32;
        }
    }
    s
}

fn add_echoes(out: &mut [f32], sr: f32, echoes: &[(f32, f32)]) {
    if echoes.is_empty() {
        return;
    }
    let dry = out.to_vec();
    // Each reflection is a little duller than the direct sound.
    for &(delay, gain) in echoes {
        let d = (delay * sr) as usize;
        let a = lp_coef(1400.0, sr);
        let mut lp = 0.0f32;
        for i in d..out.len() {
            lp += a * (dry[i - d] - lp);
            out[i] += lp * gain;
        }
    }
}

fn synth_gun(sr: f32, seed: u32, p: &GunParams) -> Vec<f32> {
    let n = (p.dur * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(2654435761).max(1));
    let mut out = vec![0.0f32; n];
    let a_tail = lp_coef(p.tail_lp, sr);
    let a_crack = lp_coef(6000.0, sr);
    let mut tail = 0.0f32;
    let mut tail2 = 0.0f32;
    let mut crack_lp = 0.0f32;
    let mut phase = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        crack_lp += a_crack * (nz - crack_lp);
        let crack = crack_lp * (-t / p.crack_decay).exp() * p.crack_gain;
        // Body: a pitch-dropping thump.
        let f = p.body_hz * (1.0 + 1.5 * (-t / 0.01).exp());
        phase += f / sr;
        let body = (phase * TAU).sin() * (-t / p.body_decay).exp() * p.body_gain;
        tail += a_tail * (nz - tail);
        tail2 += a_tail * (tail - tail2);
        let tl = tail2 * 3.0 * (-t / p.tail_decay).exp() * p.tail_gain;
        let atk = (t / 0.0008).min(1.0);
        *o = (crack + body + tl) * atk;
    }
    add_echoes(&mut out, sr, p.echoes);
    finish(out, sr)
}

/// Run a finished sound through a low-pass and add long, faint echoes:
/// what a shot sounds like from far across the battlefield.
fn muffle(src: &[f32], sr: f32, cutoff: f32, extra: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; src.len() + (extra * sr) as usize];
    let a = lp_coef(cutoff, sr);
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for i in 0..out.len() {
        let x = src.get(i).copied().unwrap_or(0.0);
        s1 += a * (x - s1);
        s2 += a * (s1 - s2);
        out[i] = s2;
    }
    add_echoes(&mut out, sr, &[(0.21, 0.35), (0.48, 0.2)]);
    finish(out, sr)
}

/// One of the sword recordings, played at `pitch` (below 1: a bigger blade).
fn sword(sr: f32, k: usize, pitch: f32) -> Vec<f32> {
    recording(SWORDS[k % SWORDS.len()], sr, pitch)
}

fn recording(wav: &[u8], sr: f32, pitch: f32) -> Vec<f32> {
    let src: Vec<f32> = wav[WAV_HEADER..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
    let step = RECORDING_SR * pitch / sr;
    let n = ((src.len() - 1) as f32 / step) as usize;
    (0..n)
        .map(|i| {
            let x = i as f32 * step;
            let (j, f) = (x as usize, x.fract());
            src[j] + (src[(j + 1).min(src.len() - 1)] - src[j]) * f
        })
        .collect()
}

/// A huge blade: the clash of a big piece of steel with some weight behind it.
fn cleave(sr: f32, seed: u32, k: usize) -> Vec<f32> {
    let mut out = sword(sr, k, 0.55);
    for (o, x) in out.iter_mut().zip(synth_punch(sr, seed, 2.0)) {
        *o += x * 0.5;
    }
    finish(out, sr)
}

/// Super-speed punch: a tiny sonic crack, a slap, and a meaty low thump.
/// `size` 1 = a punch; bigger = a heavier body hitting the ground.
fn synth_punch(sr: f32, seed: u32, size: f32) -> Vec<f32> {
    let n = (0.3 * size * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(2654435761).max(1));
    let pitch = (1.0 + rng.next() * 0.15) / size;
    let a = lp_coef(1800.0 * pitch, sr);
    let (mut lp, mut ph) = (0.0f32, 0.0f32);
    let mut out = vec![0.0f32; n];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        let crack = nz * (-t / 0.0025).exp() * 0.9;
        lp += a * (nz - lp);
        let slap = lp * 2.0 * (-t / (0.02 * size)).exp();
        let f = 95.0 * pitch * (1.0 + 1.5 * (-t / 0.01).exp());
        ph += f / sr;
        let thump = (ph * TAU).sin() * (-t / (0.06 * size)).exp() * 1.1;
        *o = crack + slap + thump;
    }
    finish(out, sr)
}

/// Shotgun: a recorded blast and its echo, on top of a deep boom. The boom is
/// driven hard, so that small speakers too have something low to play.
fn synth_shotgun(sr: f32, seed: u32, k: usize) -> Vec<f32> {
    let mut out = recording(SHOTGUNS[k % SHOTGUNS.len()], sr, 0.8);
    let mut rng = Rng(seed.wrapping_mul(2246822519).max(1));
    let pitch = 1.0 + rng.next() * 0.06;
    let (a, a_out) = (lp_coef(260.0, sr), lp_coef(700.0, sr));
    let (mut ph, mut lp, mut lp2, mut soft) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        ph += pitch * (58.0 + 130.0 * (-t / 0.035).exp()) / sr;
        lp += a * (rng.next() - lp);
        lp2 += a * (lp - lp2);
        let boom = (ph * TAU).sin() * 2.2 * (-t / 0.13).exp() + lp2 * 14.0 * (-t / 0.16).exp();
        soft += a_out * ((boom * (t / 0.002).min(1.0)).tanh() - soft);
        *o = *o * 0.5 + soft;
    }
    finish(out, sr)
}

/// A flamethrower's stream: a breathy roar with a low rumble under it and
/// crackling on top, lit with a soft whump.
fn synth_flame(sr: f32, seed: u32) -> Vec<f32> {
    let n = (1.5 * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(2654435761).max(1));
    let (a_roar, a_low, a_crack) = (lp_coef(1100.0, sr), lp_coef(160.0, sr), lp_coef(3500.0, sr));
    let (mut roar, mut roar2, mut low, mut low2, mut hp) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut ph = 0.0f32;
    let mut crackle = 0.0f32;
    let mut out = vec![0.0f32; n];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        roar += a_roar * (nz - roar);
        roar2 += a_roar * (roar - roar2);
        low += a_low * (nz - low);
        low2 += a_low * (low - low2);
        hp += a_crack * (nz - hp);
        // Burning through a stream of 1.2 s, then dying away.
        let body = (t / 0.06).min(1.0) * if t < 1.15 { 1.0 } else { (-(t - 1.15) / 0.12).exp() };
        let flutter = 1.0 + 0.25 * (t * 23.0 + 1.7 * (t * 7.0).sin()).sin();
        if rng.next() > 0.9985 {
            crackle = 1.0;
        }
        crackle *= 0.993;
        let pop = (nz - hp) * crackle * 0.9;
        ph += (48.0 + 10.0 * (t * 3.0).sin()) / sr;
        let rumble = (ph * TAU).sin() * 0.35 + low2 * 6.0;
        let whump = (t * 70.0 * TAU).sin() * (-t / 0.08).exp() * 1.2;
        *o = (roar2 * 4.0 * flutter + rumble + pop * 0.6) * body + whump;
    }
    finish(out, sr)
}

/// Somebody going down: a dull body blow, a wet squelch, and drops landing.
fn synth_splat(sr: f32, seed: u32) -> Vec<f32> {
    let n = (0.55 * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(3266489917).max(1));
    let pitch = 1.0 + rng.next() * 0.15;
    let mut out = vec![0.0f32; n];
    let (mut lo, mut bp, mut blob, mut ph) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let a_blob = lp_coef(55.0, sr);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        let f = 70.0 * pitch * (1.0 + 1.2 * (-t / 0.012).exp());
        ph += f / sr;
        let thud = (ph * TAU).sin() * (-t / 0.05).exp() * 0.5;
        // Squelch: noise through a resonance sliding down, coming in blobs.
        blob += a_blob * (nz - blob);
        let lumps = (blob.abs() * 14.0).min(1.6);
        let fc = (320.0 + 1500.0 * (-t / 0.05).exp()) * pitch;
        let f = 2.0 * (PI * fc / sr).sin();
        let hp = nz - lo - 0.3 * bp;
        bp += f * hp;
        lo += f * bp;
        let wet = bp * ((-t / 0.02).exp() * 0.4 + lumps * (t / 0.03).min(1.0) * (-t / 0.11).exp() * 1.3);
        *o = (thud + wet) * (t / 0.001).min(1.0);
    }
    // Drops: tiny chirps, thinning out.
    let mut at = 0.05;
    for k in 0..9 {
        at += 0.012 + 0.022 * (1.0 + rng.next()) * (1.0 + k as f32 * 0.2);
        let (hz, gain) = ((650.0 + 350.0 * rng.next()) * pitch, 0.3 * 0.85f32.powi(k) * (0.7 + 0.3 * rng.next()));
        let mut ph = 0.0f32;
        for (i, o) in out.iter_mut().skip((at * sr) as usize).take((0.05 * sr) as usize).enumerate() {
            let t = i as f32 / sr;
            ph += hz * (1.0 + t * 28.0) / sr;
            *o += (ph * TAU).sin() * (t / 0.002).min(1.0) * (-t / 0.009).exp() * gain;
        }
    }
    finish(out, sr)
}

/// A thunderbolt striking close by: a tearing crack, then thunder rolling away.
fn synth_thunder(sr: f32, seed: u32) -> Vec<f32> {
    let mut out = muffle(&synth_explosion(sr, seed ^ 0x5A5A), sr, 420.0, 0.8);
    for (i, x) in synth_zap(sr, seed).into_iter().enumerate() {
        if let Some(o) = out.get_mut(i) {
            *o = *o * 0.9 + x * 0.8;
        }
    }
    add_echoes(&mut out, sr, &[(0.35, 0.4), (0.8, 0.25)]);
    finish(out, sr)
}

/// Thrown lightning: a sharp crack, an electric crackle, and rolling thunder.
fn synth_zap(sr: f32, seed: u32) -> Vec<f32> {
    let n = (1.6 * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(2246822519).max(1));
    let pitch = 1.0 + rng.next() * 0.1;
    let (a_th, a_th2) = (lp_coef(200.0 * pitch, sr), lp_coef(110.0 * pitch, sr));
    let a_hp = lp_coef(2500.0, sr);
    let (mut th, mut th2, mut hp_lp, mut gate) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut out = vec![0.0f32; n];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        let crack = nz * (-t / 0.006).exp() * 1.3;
        // Crackle: high-passed noise chopped by random sparks.
        if rng.next() > 0.995 {
            gate = 1.0;
        }
        gate *= 0.9985;
        hp_lp += a_hp * (nz - hp_lp);
        let buzz_env = (-t / 0.25).exp();
        let buzz = ((t * 110.0 * pitch * TAU).sin().signum() * 0.15 + (nz - hp_lp) * gate) * buzz_env * 0.8;
        th += a_th * (nz - th);
        th2 += a_th2 * (th - th2);
        let roll = 1.0 + 0.5 * (t * 7.0 * pitch).sin();
        let thunder = th2 * 9.0 * (t / 0.04).min(1.0) * (-t / 0.5).exp() * roll;
        *o = crack + buzz + thunder;
    }
    finish(out, sr)
}

/// A deep, heavy blast. Most speakers can't reproduce true sub-bass, so the
/// weight comes from a pitched low boom (120 -> 45 Hz) gently saturated so its
/// harmonics carry the bass, over a dark roar and a long rolling rumble.
fn synth_explosion(sr: f32, seed: u32) -> Vec<f32> {
    let n = (3.6 * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(3266489917).max(1));
    let var = 1.0 + rng.next() * 0.08;
    let mut out = vec![0.0f32; n];
    let mut roar = [0.0f32; 4];
    let mut rum = [0.0f32; 3];
    let mut crack = 0.0f32;
    let mut phase = 0.0f32;
    let mut pop = 0.0f32;
    let mut deb = 0.0f32;
    let a_crack = lp_coef(4500.0, sr);
    let a_deb = lp_coef(1400.0, sr);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        // Initial blast front: a short, not-too-bright crack.
        crack += a_crack * (nz - crack);
        let front = crack * 1.6 * (-t / 0.006).exp();
        // Roar: 4-pole low-pass noise, cutoff falling fast from 1.2 kHz to ~90 Hz.
        let fc = 90.0 + 1100.0 * (-t / 0.09).exp();
        let a = lp_coef(fc * var, sr);
        roar[0] += a * (nz - roar[0]);
        for k in 1..4 {
            roar[k] += a * (roar[k - 1] - roar[k]);
        }
        let roar_s = roar[3] * 9.0 * (-t / 0.7).exp();
        // Boom: pitched low thump sweeping down, saturated for audible weight.
        let f = (45.0 + 75.0 * (-t / 0.08).exp()) * var;
        phase += f / sr;
        let boom = ((phase * TAU).sin() * 2.2).tanh() * 1.1 * (-t / 0.45).exp();
        // Rumble: very low noise that rolls on after the blast.
        let ar = lp_coef(110.0 * var, sr);
        rum[0] += ar * (nz - rum[0]);
        rum[1] += ar * (rum[0] - rum[1]);
        rum[2] += ar * (rum[1] - rum[2]);
        let roll = 1.0 + 0.35 * (t * 5.5 * var).sin();
        let rumble = rum[2] * 30.0 * (t / 0.05).min(1.0) * (-t / 1.3).exp() * roll;
        // A little falling debris, kept dark.
        if t > 0.15 && t < 1.6 && (rng.next() * 0.5 + 0.5) < 35.0 / sr * (-t / 0.6).exp() {
            pop = 0.3 + 0.5 * (rng.next() * 0.5 + 0.5);
        }
        pop *= 0.997;
        deb += a_deb * (nz * pop - deb);
        let atk = (t / 0.0015).min(1.0);
        let x = (front + roar_s + boom + rumble + deb * 0.25) * atk;
        // Soft saturation glues it together like a loud, slightly overdriven blast.
        *o = (x * 1.3).tanh();
    }
    // Outdoor slap-back off the landscape, low and diffuse.
    let mut wet = out.clone();
    let a_wet = lp_coef(500.0, sr);
    let mut lp = 0.0f32;
    for x in wet.iter_mut() {
        lp += a_wet * (*x - lp);
        *x = lp;
    }
    for (d, g) in [(0.19, 0.35), (0.37, 0.28), (0.66, 0.2), (1.05, 0.12), (1.6, 0.07)] {
        let off = (d * sr) as usize;
        for i in off..n {
            out[i] += wet[i - off] * g;
        }
    }
    finish(out, sr)
}

/// Rocket launch: an ignition pop, then a roaring whoosh that falls in pitch
/// as the rocket flies away.
fn synth_rocket(sr: f32, seed: u32) -> Vec<f32> {
    let n = (1.6 * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(668265263).max(1));
    let mut out = vec![0.0f32; n];
    let (mut lo, mut bp) = (0.0f32, 0.0f32);
    let a_pop = lp_coef(3000.0, sr);
    let mut pop_lp = 0.0f32;
    let mut phase = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        pop_lp += a_pop * (nz - pop_lp);
        let pop = pop_lp * 1.6 * (-t / 0.015).exp();
        phase += 85.0 * (1.0 + (-t / 0.02).exp()) / sr;
        let thump = (phase * TAU).sin() * 0.8 * (-t / 0.05).exp();
        // Roar: band-passed noise, centre sweeping 1800 -> 500 Hz.
        let fc = 500.0 + 1300.0 * (-t / 0.5).exp();
        let f = 2.0 * (PI * fc / sr).sin();
        let hp = nz - lo - 0.5 * bp;
        bp += f * hp;
        lo += f * bp;
        let env = (t / 0.03).min(1.0) * (-t / 0.5).exp();
        *o = pop + thump + bp * 1.4 * env;
    }
    add_echoes(&mut out, sr, &[(0.18, 0.3), (0.45, 0.15)]);
    finish(out, sr)
}

/// A railgun. A needle-thin charge whine snaps into a supersonic crack; under
/// it a sub-boom drops from 110 to 34 Hz, saturated so its harmonics carry
/// the weight on small speakers; a detuned plasma "zwoom" dives from a shriek
/// to a growl; the rails ring like struck steel; a gated electric sizzle
/// crackles; a falling whoosh of air; and it all rolls away in echoes.
fn synth_railgun(sr: f32, seed: u32) -> Vec<f32> {
    let n = (3.4 * sr) as usize;
    let mut rng = Rng(seed.wrapping_mul(2654435761).max(1));
    let var = 1.0 + rng.next() * 0.06;
    // The charge before the discharge, s.
    let pre = 0.06;
    let ring_hz = [1187.0, 1763.0, 2491.0, 3329.0, 4410.0];
    let ring_decay = [0.9, 0.7, 0.5, 0.35, 0.22];
    let mut ring_ph = [0.0f32; 5];
    let (a_crack, a_hp, a_rum) = (lp_coef(9000.0, sr), lp_coef(3000.0, sr), lp_coef(160.0, sr));
    let (mut whine, mut boom_ph, mut dive1, mut dive2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut crack_lp, mut hp_lp, mut air, mut air2, mut rum1, mut rum2, mut gate) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut out = vec![0.0f32; n];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let nz = rng.next();
        let mut x = 0.0;
        if t < pre + 0.01 {
            let k = (t / pre).min(1.0);
            whine += 600.0 * (5200.0f32 / 600.0).powf(k * k) * var / sr;
            let env = k * k * (1.0 - ((t - pre) / 0.01).clamp(0.0, 1.0));
            x += ((whine * TAU).sin() + 0.35 * (whine * 2.0 * TAU).sin()) * env * 0.55;
        }
        let td = t - pre;
        if td >= 0.0 {
            crack_lp += a_crack * (nz - crack_lp);
            x += (nz * 0.6 + crack_lp * 0.8) * (-td / 0.0035).exp() * 1.6;
            boom_ph += (34.0 + 76.0 * (-td / 0.06).exp()) * var / sr;
            x += ((boom_ph * TAU).sin() * 2.2).tanh() * (-td / 0.45).exp() * (td / 0.004).min(1.0) * 1.3;
            let fd = (55.0 + 3200.0 * (-td / 0.07).exp()) * var;
            dive1 += fd / sr;
            dive2 += fd * 1.007 / sr;
            let saw = dive1.fract() * 2.0 - 1.0 + dive2.fract() * 2.0 - 1.0;
            x += (saw * 1.5).tanh() * (-td / 0.35).exp() * (td / 0.002).min(1.0) * 0.3;
            let wobble = 1.0 + 0.003 * (td * 6.0).sin();
            for j in 0..5 {
                ring_ph[j] += ring_hz[j] * var * wobble / sr;
                x += (ring_ph[j] * TAU).sin() * (-td / ring_decay[j]).exp() * 0.09 / (j as f32 + 1.0).powf(0.3);
            }
            if rng.next() > 0.993 {
                gate = 1.0;
            }
            gate *= 0.997;
            hp_lp += a_hp * (nz - hp_lp);
            x += (nz - hp_lp) * gate * (-td / 0.5).exp() * 0.45;
            let a_air = lp_coef(300.0 + 5000.0 * (-td / 0.12).exp(), sr);
            air += a_air * (nz - air);
            air2 += a_air * (air - air2);
            x += air2 * 2.2 * (-td / 0.28).exp();
            rum1 += a_rum * (nz - rum1);
            rum2 += a_rum * (rum1 - rum2);
            x += rum2 * 7.0 * (td / 0.05).min(1.0) * (-td / 0.9).exp() * (1.0 + 0.4 * (td * 6.0).sin());
        }
        *o = x;
    }
    add_echoes(&mut out, sr, &[(0.16, 0.38), (0.38, 0.26), (0.74, 0.16), (1.3, 0.09)]);
    finish(out, sr)
}

/// Sample-bank index for a sound kind and variant.
fn bank_index(kind: SoundKind, variant: usize) -> usize {
    if variant < VARIANTS { kind as usize * VARIANTS + variant } else { MORE_SWORDS + variant - VARIANTS }
}

fn base_gain(kind: SoundKind) -> f32 {
    match kind {
        SoundKind::Rifle => 0.30,
        SoundKind::Sniper => 0.85,
        SoundKind::Lmg => 0.24,
        SoundKind::Pistol => 0.16,
        SoundKind::Clash => 0.20,
        SoundKind::Cannon => 1.0,
        SoundKind::Explosion => 0.9,
        SoundKind::Rocket => 0.7,
        SoundKind::Mortar => 0.75,
        SoundKind::Punch => 0.34,
        SoundKind::Zap => 0.8,
        SoundKind::Cleave => 0.30,
        SoundKind::Slam => 0.75,
        SoundKind::Thunder => 1.0,
        SoundKind::Splat => 0.36,
        SoundKind::Shotgun => 0.40,
        SoundKind::Flame => 0.42,
        SoundKind::Railgun => 1.0,
    }
}

/// Big, rare sounds that bypass the light-shot budget (each with its own rate cap).
fn heavy_rate(kind: SoundKind) -> Option<f32> {
    match kind {
        SoundKind::Sniper => Some(5.0),
        SoundKind::Cannon => Some(4.0),
        SoundKind::Explosion => Some(5.0),
        SoundKind::Rocket => Some(4.0),
        SoundKind::Mortar => Some(4.0),
        SoundKind::Zap => Some(3.0),
        SoundKind::Slam => Some(4.0),
        SoundKind::Thunder => Some(4.0),
        SoundKind::Railgun => Some(5.0),
        _ => None,
    }
}

/// Most sounds of this kind started per second, for kinds with a budget of
/// their own. Deaths have one so that gunfire can't drown them out.
fn own_rate(kind: SoundKind) -> Option<f32> {
    match kind {
        SoundKind::Splat => Some(8.0),
        _ => heavy_rate(kind),
    }
}

/// Selection weight among light shots.
fn weight(kind: SoundKind) -> f32 {
    match kind {
        SoundKind::Clash => 1.4,
        SoundKind::Punch => 1.4,
        SoundKind::Cleave => 1.4,
        SoundKind::Shotgun => 1.4,
        SoundKind::Pistol => 0.5,
        _ => 1.0,
    }
}

fn build_bank(sr: f32) -> Vec<Vec<f32>> {
    // The infantry rifle: a sharp crack with a booming tail that echoes.
    let rifle = GunParams {
        dur: 1.2, crack_decay: 0.004, crack_gain: 1.0, body_hz: 70.0, body_decay: 0.07, body_gain: 1.0,
        tail_decay: 0.22, tail_lp: 1100.0, tail_gain: 0.6, echoes: &[(0.11, 0.28), (0.27, 0.14)],
    };
    // Sniper: deeper, heavier and longer, rolling echoes like a big-bore rifle.
    let sniper = GunParams {
        dur: 2.4, crack_decay: 0.005, crack_gain: 1.0, body_hz: 44.0, body_decay: 0.13, body_gain: 1.35,
        tail_decay: 0.42, tail_lp: 750.0, tail_gain: 0.85, echoes: &[(0.17, 0.42), (0.41, 0.26), (0.78, 0.15), (1.25, 0.08)],
    };
    let lmg = GunParams {
        dur: 0.75, crack_decay: 0.004, crack_gain: 0.9, body_hz: 90.0, body_decay: 0.05, body_gain: 0.9,
        tail_decay: 0.12, tail_lp: 1300.0, tail_gain: 0.5, echoes: &[(0.12, 0.22)],
    };
    let pistol = GunParams {
        dur: 0.5, crack_decay: 0.003, crack_gain: 0.85, body_hz: 160.0, body_decay: 0.025, body_gain: 0.6,
        tail_decay: 0.07, tail_lp: 2200.0, tail_gain: 0.4, echoes: &[(0.1, 0.18)],
    };
    let cannon = GunParams {
        dur: 3.0, crack_decay: 0.008, crack_gain: 0.9, body_hz: 36.0, body_decay: 0.22, body_gain: 1.6,
        tail_decay: 0.6, tail_lp: 520.0, tail_gain: 1.0, echoes: &[(0.22, 0.45), (0.55, 0.28), (1.0, 0.16), (1.6, 0.08)],
    };
    // Mortar: a hollow, low "thoomp" out of the tube with little crack.
    let mortar = GunParams {
        dur: 2.0, crack_decay: 0.003, crack_gain: 0.25, body_hz: 58.0, body_decay: 0.11, body_gain: 1.5,
        tail_decay: 0.25, tail_lp: 450.0, tail_gain: 0.7, echoes: &[(0.2, 0.35), (0.5, 0.2), (0.9, 0.1)],
    };
    let mut bank = Vec::new();
    // Order must match SoundKind discriminants.
    for k in 0..KINDS as u32 {
        for v in 0..VARIANTS as u32 {
            let seed = k * 101 + v * 7 + 1;
            bank.push(match k {
                0 => synth_gun(sr, seed, &rifle),
                1 => synth_gun(sr, seed, &sniper),
                2 => synth_gun(sr, seed, &lmg),
                3 => synth_gun(sr, seed, &pistol),
                4 => sword(sr, v as usize, SWORD_PITCH),
                5 => synth_gun(sr, seed, &cannon),
                6 => synth_explosion(sr, seed),
                7 => synth_rocket(sr, seed),
                8 => synth_gun(sr, seed, &mortar),
                9 => synth_punch(sr, seed, 1.0),
                10 => synth_zap(sr, seed),
                11 => cleave(sr, seed, v as usize + 3),
                12 => synth_punch(sr, seed, 2.6),
                13 => synth_thunder(sr, seed),
                14 => synth_splat(sr, seed),
                15 => synth_shotgun(sr, seed, v as usize),
                16 => synth_flame(sr, seed),
                _ => synth_railgun(sr, seed),
            });
        }
    }
    for v in 0..DISTANT_VARIANTS as u32 {
        let src = synth_gun(sr, 900 + v * 13, &rifle);
        bank.push(muffle(&src, sr, 600.0 + v as f32 * 120.0, 0.6));
    }
    bank.extend((VARIANTS..SWORDS.len()).map(|k| sword(sr, k, SWORD_PITCH)));
    bank
}

// ------------------------------------------------------------------ public API

impl Audio {
    /// Open the default output device. Returns None (game stays silent) if
    /// there is no usable device.
    pub fn new() -> Option<Self> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let supported = device.default_output_config().ok()?;
        if supported.sample_format() != cpal::SampleFormat::F32 {
            eprintln!("audio: unsupported sample format {:?}, sound disabled", supported.sample_format());
            return None;
        }
        let config: cpal::StreamConfig = supported.into();
        let sr = config.sample_rate.0 as f32;
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(build_bank(sr), rx, config.channels as usize, sr);
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| mixer.fill(data),
                |e| eprintln!("audio stream error: {e}"),
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Self {
            _stream: stream,
            tx,
            rng: fastrand::Rng::new(),
            last_master: -1.0,
            shots_per_sec: 0.0,
            speed_rate: 1.0,
            light_tokens: 0.0,
            distant_tokens: 0.0,
            own_tokens: [1.0; KINDS],
            scratch: Vec::new(),
        })
    }

    /// The sounds of battle have died down.
    pub fn is_quiet(&self) -> bool {
        self.shots_per_sec < 0.05
    }

    /// Feed this frame's sim sound events. `volume` is 0 (muted) ..= 1.
    /// `time_scale` is the battle speed (1 ..= 10): sounds play faster and
    /// higher when sped up, and more of them get through. Scaled less than the
    /// true speed, and no further than at 4x, so it doesn't turn shrill.
    pub fn update(&mut self, events: &[SoundEvent], cam: &Camera, volume: f32, dt: f32, time_scale: f32) {
        self.speed_rate = time_scale.min(4.0).powf(0.6).max(0.35);
        // Density of individual shots follows the same curve.
        let sdt = dt * self.speed_rate;
        if (volume - self.last_master).abs() > 1e-4 {
            self.last_master = volume;
            let _ = self.tx.send(Msg::Master(volume * 1.2));
        }

        let a = cam.screen_to_world(cam.free_min);
        let b = cam.screen_to_world(cam.free_max);
        let size = b - a;
        let margin = size * 0.15;
        let (lo, hi) = (a - margin, b + margin);
        let center = (a + b) * 0.5;
        // Zoomed far out, everything is "distant".
        let zoom_att = (cam.zoom / 22.0).clamp(0.12, 1.0);
        let audible = |p: Vec2| p.x >= lo.x && p.y >= lo.y && p.x <= hi.x && p.y <= hi.y;

        for (k, t) in self.own_tokens.iter_mut().enumerate() {
            let kind = kind_of(k);
            if let Some(r) = own_rate(kind) {
                *t = (*t + r * sdt).min(2.0);
            }
        }
        self.light_tokens = (self.light_tokens + LIGHT_RATE * sdt).min(2.0);

        let mut count = 0usize;
        self.scratch.clear();
        for (i, e) in events.iter().enumerate() {
            if !audible(e.pos) {
                continue;
            }
            // Only shots make it sound like a battle.
            count += (e.kind != SoundKind::Splat) as usize;
            if e.own {
                self.play(e, a, b, center, size, zoom_att);
                continue;
            }
            if own_rate(e.kind).is_some() {
                let t = &mut self.own_tokens[e.kind as usize];
                if *t >= 1.0 {
                    *t -= 1.0;
                    self.play(e, a, b, center, size, zoom_att);
                }
            } else {
                self.scratch.push(i as u32);
            }
        }
        if dt > 0.0 {
            // Shots per second of battle time, so speeding up doesn't read as a bigger battle.
            let inst = count as f32 / (dt * time_scale);
            self.shots_per_sec += (inst - self.shots_per_sec) * (dt * 2.0).min(1.0);
        }
        let intensity = ((1.0 + self.shots_per_sec / 20.0).ln() / (1.0 + 5000.0 / 20.0f32).ln()).clamp(0.0, 1.0);
        let _ = self.tx.send(Msg::Ambience(intensity * (0.35 + 0.65 * zoom_att)));

        // A few close-up light shots, picked at random weighted by kind.
        let mut tries = 0;
        while self.light_tokens >= 1.0 && !self.scratch.is_empty() && tries < 24 {
            tries += 1;
            let k = self.rng.usize(..self.scratch.len());
            let e = events[self.scratch[k] as usize];
            if self.rng.f32() * 1.4 > weight(e.kind) {
                continue;
            }
            self.scratch.swap_remove(k);
            self.light_tokens -= 1.0;
            self.play(&e, a, b, center, size, zoom_att);
        }

        // Distant gunfire bed: the rest of the battle, muffled and spread out.
        if intensity > 0.0 {
            self.distant_tokens = (self.distant_tokens + DISTANT_RATE * intensity * sdt).min(2.0);
            while self.distant_tokens >= 1.0 {
                self.distant_tokens -= 1.0;
                let sample = DISTANT_BASE + self.rng.usize(..DISTANT_VARIANTS);
                let gain = (0.10 + 0.12 * self.rng.f32()) * (0.4 + 0.6 * intensity);
                let pan = self.rng.f32() * 1.6 - 0.8;
                let rate = (0.85 + self.rng.f32() * 0.25) * self.speed_rate;
                let _ = self.tx.send(Msg::Play { sample, gain, pan, rate });
            }
        } else {
            self.distant_tokens = 0.0;
        }
    }

    fn play(&mut self, e: &SoundEvent, a: Vec2, b: Vec2, center: Vec2, size: Vec2, zoom_att: f32) {
        // Fade shots in the margin outside the visible area.
        let inside = e.pos.x >= a.x && e.pos.y >= a.y && e.pos.x <= b.x && e.pos.y <= b.y;
        let edge = if inside { 1.0 } else { 0.35 };
        let pan = ((e.pos.x - center.x) / (size.x * 0.5).max(1.0)).clamp(-1.0, 1.0) * 0.8;
        let d = (e.pos - center) / (size * 0.5).max(Vec2::ONE);
        let dist_att = 1.0 / (1.0 + d.length_squared() * 0.4);
        // Big booms (and deaths) carry: they're attenuated less when zoomed out.
        let za = if own_rate(e.kind).is_some() { zoom_att.sqrt() } else { zoom_att };
        let gain = base_gain(e.kind) * za * edge * dist_att;
        let variant = self.rng.usize(..if e.kind == SoundKind::Clash { SWORDS.len() } else { VARIANTS });
        // The player's own sound as always, however slow the rest.
        let speed = if e.own { self.speed_rate.max(1.0) } else { self.speed_rate };
        let rate = (0.93 + self.rng.f32() * 0.14) * speed;
        let _ = self.tx.send(Msg::Play { sample: bank_index(e.kind, variant), gain, pan, rate });
    }
}

/// Whether a bank sample is one of the big, rate-limited sounds.
#[inline]
fn is_heavy_sample(sample: usize) -> bool {
    sample < DISTANT_BASE && heavy_rate(kind_of(sample / VARIANTS)).is_some()
}

fn kind_of(k: usize) -> SoundKind {
    match k {
        0 => SoundKind::Rifle,
        1 => SoundKind::Sniper,
        2 => SoundKind::Lmg,
        3 => SoundKind::Pistol,
        4 => SoundKind::Clash,
        5 => SoundKind::Cannon,
        6 => SoundKind::Explosion,
        7 => SoundKind::Rocket,
        8 => SoundKind::Mortar,
        9 => SoundKind::Punch,
        10 => SoundKind::Zap,
        11 => SoundKind::Cleave,
        12 => SoundKind::Slam,
        13 => SoundKind::Thunder,
        14 => SoundKind::Splat,
        15 => SoundKind::Shotgun,
        16 => SoundKind::Flame,
        _ => SoundKind::Railgun,
    }
}

/// Render every sound in the bank to WAV files (for listening tests).
pub fn export_bank(dir: &std::path::Path) -> std::io::Result<()> {
    let sr = 48_000.0;
    let bank = build_bank(sr);
    let names = ["rifle", "sniper", "lmg", "pistol", "sword", "cannon", "explosion", "rocket", "mortar", "punch", "zap", "cleave", "slam", "thunder", "splat", "shotgun", "flame", "railgun"];
    std::fs::create_dir_all(dir)?;
    for (i, s) in bank.iter().enumerate() {
        let name = if i < DISTANT_BASE {
            format!("{}_{}.wav", names[i / VARIANTS], i % VARIANTS)
        } else if i < MORE_SWORDS {
            format!("distant_{}.wav", i - DISTANT_BASE)
        } else {
            format!("sword_{}.wav", i - MORE_SWORDS + VARIANTS)
        };
        let mut buf = Vec::with_capacity(44 + s.len() * 2);
        let data_len = (s.len() * 2) as u32;
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_len).to_le_bytes());
        buf.extend_from_slice(b"WAVEfmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&48_000u32.to_le_bytes());
        buf.extend_from_slice(&96_000u32.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_len.to_le_bytes());
        for x in s {
            buf.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        std::fs::write(dir.join(name), buf)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bank_is_finite() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let bank = build_bank(sr);
            for (i, s) in bank.iter().enumerate() {
                let bad = s.iter().position(|x| !x.is_finite());
                assert!(bad.is_none(), "sr {sr}: sample {i} has a non-finite value at {:?}", bad);
            }
        }
    }

    #[test]
    fn shotguns_are_mostly_bass() {
        let sr = 48_000.0;
        for (k, wav) in SHOTGUNS.iter().enumerate() {
            // 16-bit mono at the rate the code plays it at.
            assert_eq!(&wav[36..40], b"data");
            assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1);
            assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), RECORDING_SR as u32);
            let s = synth_shotgun(sr, 1 + k as u32, k);
            let a = lp_coef(250.0, sr);
            let (mut lp, mut low, mut all) = (0.0f32, 0.0f32, 0.0f32);
            for x in &s {
                lp += a * (x - lp);
                low += lp * lp;
                all += x * x;
            }
            assert!(low / all > 0.5, "{}", low / all);
        }
    }

    #[test]
    fn sword_recordings_are_what_the_code_takes_them_for() {
        for w in SWORDS {
            let u16_at = |i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
            assert_eq!((u16_at(20), u16_at(22), u16_at(34)), (1, 1, 16), "16-bit mono PCM");
            assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]) as f32, RECORDING_SR);
            assert_eq!(&w[WAV_HEADER - 8..WAV_HEADER - 4], b"data");
        }
        let bank = build_bank(44_100.0);
        assert_eq!(bank.len(), bank_index(SoundKind::Clash, SWORDS.len() - 1) + 1);
        for v in 0..SWORDS.len() {
            let s = &bank[bank_index(SoundKind::Clash, v)];
            // Hits right away.
            let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak(&s[..1500]) > 0.6 && s.len() > 25_000);
        }
    }

    /// A battle full of booms used to fill every voice with long tails that
    /// still counted as loud, so new gunshots were dropped.
    #[test]
    fn booms_cannot_starve_gunfire() {
        let sr = 48_000.0;
        let (_tx, rx) = mpsc::channel();
        let mut m = Mixer::new(build_bank(sr), rx, 2, sr);
        m.master_target = 1.0;
        let boom = bank_index(SoundKind::Explosion, 0);
        for _ in 0..(MAX_VOICES + 12) {
            m.start(boom, 0.9, 0.0, 1.0);
        }
        let heavy = m.voices.iter().filter(|v| !v.releasing).count();
        assert!(heavy <= MAX_HEAVY, "{heavy} booms hold voices");
        let mut buf = vec![0.0f32; 2 * 1024];
        for _ in 0..(0.5 * sr / 1024.0) as usize {
            m.fill(&mut buf);
        }
        let rifle = bank_index(SoundKind::Rifle, 0);
        m.start(rifle, 0.3, 0.0, 1.0);
        assert!(m.voices.iter().any(|v| v.sample == rifle && !v.releasing), "rifle shot was dropped");
    }

    /// Echo tails that have died down give their slot to a fresh shot.
    #[test]
    fn decayed_tails_make_room() {
        let sr = 48_000.0;
        let (_tx, rx) = mpsc::channel();
        let mut m = Mixer::new(build_bank(sr), rx, 2, sr);
        m.master_target = 1.0;
        let rifle = bank_index(SoundKind::Rifle, 0);
        for _ in 0..MAX_VOICES {
            m.start(rifle, 0.9, 0.0, 1.0);
        }
        let mut buf = vec![0.0f32; 2 * 1024];
        for _ in 0..(0.6 * sr / 1024.0) as usize {
            m.fill(&mut buf);
        }
        let full = m.voices.len() == MAX_VOICES;
        m.start(rifle, 0.3, 0.0, 1.0);
        let fresh = m.voices.iter().any(|v| v.pos < 1.0 && !v.releasing);
        assert!(!full || fresh, "a fresh shot should replace a faded tail");
    }
}
