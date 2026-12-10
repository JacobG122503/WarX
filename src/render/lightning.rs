//! Lightning that looks the part: a ragged path, rough at every scale, with
//! forks that split off and die out, a white-hot core in a colored glow, and a
//! flicker as it fades.

use super::FxInstance;
use crate::sim::fx::Tracer;
use glam::Vec2;

/// How far the middle of a stretch strays to the side, as a share of its
/// length, and how much less at each finer scale.
const STRAY: f32 = 0.19;
const FINER: f32 = 0.6;
/// Pieces of the path are about this long (metres).
const PIECE: f32 = 0.55;

/// Random numbers that stay the same for as long as a bolt lasts.
struct Dice(u32);

impl Dice {
    fn new(tr: &Tracer) -> Self {
        let h = [tr.from.x, tr.from.y, tr.to.x, tr.to.y].iter().fold(0x811C_9DC5u32, |h, v| (h ^ v.to_bits()).wrapping_mul(0x0100_0193));
        Self((h ^ (h >> 15)) | 1)
    }
    /// 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

/// A ragged path from `a` to `b`: each stretch is bent at its middle, over and
/// over, by less each time.
fn path(dice: &mut Dice, a: Vec2, b: Vec2, most: u32) -> Vec<Vec2> {
    let len = a.distance(b);
    let levels = ((len / PIECE).max(1.0).log2().ceil() as u32).clamp(4.min(most), most);
    let mut pts = vec![a, b];
    // Short jumps are more crooked.
    let mut stray = STRAY * len * if len < 12.0 { 1.7 } else { 1.0 };
    for _ in 0..levels {
        let mut finer = Vec::with_capacity(pts.len() * 2);
        for w in pts.windows(2) {
            let side = (w[1] - w[0]).perp().normalize_or_zero();
            // Off the middle, too, so that no two pieces are alike.
            let mid = w[0].lerp(w[1], dice.range(0.35, 0.65)) + side * stray * dice.range(-0.5, 0.5);
            finer.push(w[0]);
            finer.push(mid);
        }
        finer.push(b);
        pts = finer;
        stray *= FINER;
    }
    pts
}

/// `light`: how bright it is right now. It thins out toward `tip` (1: not at all).
fn stroke(out: &mut Vec<FxInstance>, pts: &[Vec2], color: [f32; 3], width: f32, light: f32, tip: f32) {
    let n = (pts.len() - 1).max(1) as f32;
    let mut piece = |a: Vec2, b: Vec2, width: f32, color: [f32; 3], k: f32| {
        out.push(FxInstance { a: a.to_array(), b: b.to_array(), color: [color[0], color[1], color[2], k], width, kind: 6, fade: 1.0, seed: 0.0 });
    };
    // The glow follows the path loosely, the core every twist of it.
    let step = 4;
    for i in (0..pts.len() - 1).step_by(step) {
        let k = 1.0 + (tip - 1.0) * i as f32 / n;
        piece(pts[i], pts[(i + step).min(pts.len() - 1)], width * 3.2, color, 0.16 * light * k);
    }
    let core = color.map(|c| 1.9 + c * 0.45);
    for (i, w) in pts.windows(2).enumerate() {
        let k = 1.0 + (tip - 1.0) * i as f32 / n;
        piece(w[0], w[1], width * 0.34 * (0.35 + 0.65 * k), core, light * k);
    }
}

/// `busy`: bolts on screen. With very many of them each is drawn more simply.
pub(super) fn push(out: &mut Vec<FxInstance>, tr: &Tracer, busy: usize) {
    let t = (tr.t / tr.dur).min(1.0);
    let d = tr.to - tr.from;
    let len = d.length();
    if len < 1e-3 {
        return;
    }
    let mut dice = Dice::new(tr);
    let most = if busy > 300 { 4 } else { 7 };
    let main = path(&mut dice, tr.from, tr.to, most);

    // Strikes again once or twice on the way out.
    let again = dice.range(0.3, 0.5);
    let pulse = |at: f32, fall: f32| if t < at { 0.0 } else { (-(t - at) * fall).exp() };
    let light = (pulse(0.0, 7.0) + 0.75 * pulse(again, 8.0) + 0.35 * pulse(again + 0.22, 9.0)) * (1.0 - t * t);
    stroke(out, &main, tr.color, tr.width, light, 1.0);

    // Forks, gone before the bolt itself.
    let forks = if busy > 300 { 0 } else { (len / 9.0) as usize }.min(9);
    let fork_light = (pulse(0.0, 9.0) + 0.45 * pulse(again, 9.0)) * 0.95;
    for i in 0..forks {
        let k = 0.06 + 0.82 * (i as f32 + dice.next()) / forks as f32;
        let from = main[(k * (main.len() - 1) as f32) as usize];
        let turn = dice.range(0.35, 0.95) * if dice.next() < 0.5 { -1.0 } else { 1.0 };
        let reach = len * (1.0 - k * 0.6) * dice.range(0.10, 0.32);
        let dir = Vec2::from_angle(turn).rotate(d / len);
        let fork = path(&mut dice, from, from + dir * reach, most - 1);
        stroke(out, &fork, tr.color, tr.width * 0.6, fork_light, 0.1);
        if reach > 6.0 {
            let from = fork[fork.len() / 2];
            let dir = Vec2::from_angle(-turn * dice.range(0.5, 1.1)).rotate(dir);
            let to = from + dir * reach * dice.range(0.25, 0.45);
            let twig = path(&mut dice, from, to, most - 2);
            stroke(out, &twig, tr.color, tr.width * 0.4, fork_light * 0.6, 0.1);
        }
    }
}
