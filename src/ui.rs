//! egui overlay: tool palette (left), battle controls (top), armies (right),
//! placement previews.

use crate::sim::forts::{Fort, Gate};
use crate::game::{fmt_num, Game, Phase, PlaceMode, Tool};
use crate::scenarios;
use crate::sim::world::pilot::{self, Button};
use crate::sim::{Kind, Tile, MAX_TEAMS, TEAM_COLORS, TEAM_NAMES};
use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect, RichText, Sense,
    Stroke, Vec2,
};
use std::sync::Arc;

const ACCENT: Color32 = Color32::from_rgb(235, 150, 60);
const PANEL_BG: Color32 = Color32::from_rgba_premultiplied(13, 15, 19, 240);
const CARD_BG: Color32 = Color32::from_rgb(24, 27, 33);
const CARD_HOVER: Color32 = Color32::from_rgb(33, 37, 45);
const TEXT_DIM: Color32 = Color32::from_rgb(130, 137, 150);
const TEXT: Color32 = Color32::from_rgb(222, 226, 232);
const BORDER: Color32 = Color32::from_rgb(36, 40, 48);

const LEFT_W: f32 = 262.0;
const RIGHT_W: f32 = 236.0;

pub fn team_color32(t: usize) -> Color32 {
    let c = TEAM_COLORS[t];
    Color32::from(egui::Rgba::from_rgb(c[0] * 1.15, c[1] * 1.15, c[2] * 1.15))
}

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}
fn semi() -> FontFamily {
    FontFamily::Name("semi".into())
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let add = |fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add(&mut fonts, "barlow-medium", include_bytes!("../assets/fonts/Barlow-Medium.ttf"));
    add(&mut fonts, "barlow-semibold", include_bytes!("../assets/fonts/Barlow-SemiBold.ttf"));
    add(&mut fonts, "barlow-bold", include_bytes!("../assets/fonts/Barlow-Bold.ttf"));
    // Barlow everywhere; egui's built-in fonts stay as fallback for symbols (▶ ⏸ ⟲).
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (fam, primary) in [
        (FontFamily::Proportional, "barlow-medium"),
        (FontFamily::Monospace, "barlow-medium"),
        (semi(), "barlow-semibold"),
        (bold(), "barlow-bold"),
    ] {
        let mut list = vec![primary.to_owned()];
        list.extend(fallback.iter().cloned());
        fonts.families.insert(fam, list);
    }
    ctx.set_fonts(fonts);
}

pub fn setup_style(ctx: &egui::Context) {
    setup_fonts(ctx);
    let mut style = (*ctx.style()).clone();
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL_BG;
    v.window_fill = PANEL_BG;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.selection.bg_fill = ACCENT.linear_multiply(0.5);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.inactive.weak_bg_fill = CARD_BG;
    v.widgets.inactive.bg_fill = CARD_BG;
    v.widgets.hovered.weak_bg_fill = CARD_HOVER;
    v.widgets.hovered.bg_fill = CARD_HOVER;
    v.widgets.active.weak_bg_fill = Color32::from_rgb(44, 49, 58);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(6);
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.slider_trailing_fill = true;
    style.visuals = v;
    style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(15.0));
    style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(15.0));
    style.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.slider_width = 105.0;
    ctx.set_style(style);
}

fn panel_frame() -> egui::Frame {
    egui::Frame::default().fill(PANEL_BG).inner_margin(Margin::same(14))
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).size(12.5).family(semi()).color(TEXT_DIM));
    ui.add_space(2.0);
}

/// A color from the linear values the battlefield shader uses.
fn lin(r: f32, g: f32, b: f32) -> Color32 {
    Color32::from(egui::Rgba::from_rgb(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)))
}

/// Draws in a troop's own frame, the way the battlefield shader does: x
/// forward, y to its right, in units of its radius.
struct Pen<'a> {
    p: &'a egui::Painter,
    c: Pos2,
    r: f32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.c + Vec2::new(x, y) * self.r
    }
    fn bx(&self, x: f32, y: f32, hx: f32, hy: f32, round: f32, col: Color32) {
        self.p.rect_filled(Rect::from_center_size(self.at(x, y), Vec2::new(hx, hy) * 2.0 * self.r), round * self.r, col);
    }
    fn disc(&self, x: f32, y: f32, rad: f32, col: Color32) {
        self.p.circle_filled(self.at(x, y), rad * self.r, col);
    }
    fn ring(&self, x: f32, y: f32, rad: f32, w: f32, col: Color32) {
        self.p.circle_stroke(self.at(x, y), rad * self.r, Stroke::new(w * self.r, col));
    }
    fn ell(&self, x: f32, y: f32, rx: f32, ry: f32, col: Color32) {
        self.p.add(egui::Shape::ellipse_filled(self.at(x, y), Vec2::new(rx, ry) * self.r, col));
    }
    fn line(&self, pts: &[(f32, f32)], w: f32, col: Color32) {
        let pts = pts.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.p.add(egui::Shape::line(pts, Stroke::new(w * self.r, col)));
    }
    fn poly(&self, pts: &[(f32, f32)], col: Color32) {
        let pts = pts.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
    }
    /// Part of a circle, from angle `a0` to `a1`.
    fn arc(&self, x: f32, y: f32, rad: f32, a0: f32, a1: f32, w: f32, col: Color32) {
        let pts: Vec<(f32, f32)> = (0..=12).map(|k| a0 + (a1 - a0) * k as f32 / 12.0).map(|a| (x + a.cos() * rad, y + a.sin() * rad)).collect();
        self.line(&pts, w, col);
    }
}

/// Tiny troop icon: each one drawn with the shapes and colors it has on the
/// battlefield (see units.wgsl), facing right.
fn paint_kind_icon(p: &egui::Painter, c: Pos2, r: f32, kind: Kind, team: Color32) {
    let t = egui::Rgba::from(team);
    let tl = [t.r() / 1.15, t.g() / 1.15, t.b() / 1.15];
    // The team's color times `k`, and that mixed toward `o` by `m`.
    let tm = |k: f32| lin(tl[0] * k, tl[1] * k, tl[2] * k);
    let tmix = |k: f32, o: [f32; 3], m: f32| lin(tl[0] * k * (1.0 - m) + o[0] * m, tl[1] * k * (1.0 - m) + o[1] * m, tl[2] * k * (1.0 - m) + o[2] * m);
    let gunmetal = lin(0.035, 0.035, 0.04);
    let cap = tmix(0.55, [0.10, 0.11, 0.07], 0.3);
    let pen = |s: f32, dx: f32, dy: f32| Pen { p, c: c + Vec2::new(dx, dy) * r * s, r: r * s };
    match kind {
        Kind::Barracks => {
            // An empty one: a bare grey roof, its door boarded up.
            let d = pen(1.15, 0.0, 0.0);
            let base = [0.30, 0.29, 0.27];
            let shade = |k: f32| lin(base[0] * k, base[1] * k, base[2] * k);
            d.bx(0.0, 0.0, 0.88, 1.06, 0.03, lin(0.16, 0.155, 0.14));
            d.bx(0.0, -0.49, 0.83, 0.5, 0.03, shade(1.04));
            d.bx(0.0, 0.49, 0.83, 0.5, 0.03, shade(0.52));
            for k in 1..10 {
                let x = -0.83 + k as f32 / 6.0;
                d.line(&[(x, -0.98), (x, 0.98)], 0.03, shade(0.8));
            }
            d.bx(0.0, 0.0, 0.83, 0.04, 0.0, shade(0.5));
            d.bx(0.83, 0.0, 0.05, 0.22, 0.0, lin(0.10, 0.08, 0.06));
            d.line(&[(0.8, -0.2), (0.86, 0.2)], 0.04, lin(0.45, 0.36, 0.22));
            d.line(&[(0.8, 0.2), (0.86, -0.2)], 0.04, lin(0.45, 0.36, 0.22));
        }
        Kind::Flag => {
            // Stone base with a band of the team's color, pole, gold finial, cloth.
            let d = pen(0.72, -0.69, 0.68);
            d.disc(0.0, 0.35, 0.72, lin(0.10, 0.095, 0.085));
            d.disc(0.0, 0.35, 0.6, lin(0.30, 0.28, 0.25));
            d.ring(0.0, 0.35, 0.43, 0.12, tm(0.8));
            d.poly(&[(0.0, -2.3), (1.05, -2.2), (2.1, -2.26), (2.1, -0.96), (1.05, -0.9), (0.0, -1.0)], tm(1.05));
            d.bx(0.0, -1.0, 0.125, 1.45, 0.0, lin(0.05, 0.045, 0.04));
            d.bx(0.0, -1.0, 0.075, 1.4, 0.0, lin(0.62, 0.58, 0.50));
            d.disc(0.0, -2.42, 0.13, lin(0.95, 0.62, 0.12));
        }
        Kind::MgNest | Kind::MortarNest => {
            let d = pen(1.0, 0.0, 0.0);
            d.disc(0.0, 0.0, 0.75, lin(0.055, 0.047, 0.033));
            d.ring(0.0, 0.0, 0.88, 0.42, lin(0.255, 0.205, 0.12));
            for k in 0..13 {
                let a = k as f32 / 13.0 * std::f32::consts::TAU;
                d.line(&[(a.cos() * 0.68, a.sin() * 0.68), (a.cos() * 1.08, a.sin() * 1.08)], 0.04, lin(0.15, 0.12, 0.07));
            }
            if kind == Kind::MgNest {
                d.line(&[(-0.1, 0.3), (0.2, 0.0), (-0.1, -0.3)], 0.06, lin(0.07, 0.07, 0.075));
                d.bx(0.25, 0.0, 0.3, 0.11, 0.02, gunmetal);
                d.bx(0.72, 0.0, 0.22, 0.06, 0.0, gunmetal);
                d.bx(1.0, 0.0, 0.3, 0.035, 0.0, gunmetal);
                d.bx(0.25, 0.24, 0.12, 0.1, 0.02, lin(0.14, 0.15, 0.08));
                d.disc(-0.28, 0.0, 0.3, tm(1.0));
                d.disc(-0.28, 0.0, 0.19, cap);
            } else {
                d.disc(-0.05, 0.0, 0.2, lin(0.08, 0.08, 0.085));
                d.bx(0.22, 0.0, 0.35, 0.14, 0.03, lin(0.10, 0.11, 0.09));
                d.disc(0.54, 0.0, 0.07, lin(0.01, 0.01, 0.01));
                for k in 0..3 {
                    d.bx(-0.52, -0.14 + k as f32 * 0.14, 0.13, 0.065, 0.02, lin(0.42, 0.32, 0.10));
                }
                for s in [-1.0, 1.0] {
                    d.disc(-0.12, 0.44 * s, 0.22, tm(1.0));
                    d.disc(-0.12, 0.44 * s, 0.14, cap);
                }
            }
        }
        Kind::Tank => {
            let d = pen(0.9, -0.3, 0.0);
            for s in [-1.0, 1.0] {
                d.bx(0.0, 0.8 * s, 1.26, 0.28, 0.04, lin(0.05, 0.05, 0.055));
                for k in 0..8 {
                    let x = -1.1 + k as f32 / 3.2;
                    d.line(&[(x, 0.8 * s - 0.24), (x, 0.8 * s + 0.24)], 0.08, lin(0.035, 0.035, 0.04));
                }
            }
            d.bx(0.0, 0.0, 1.16, 0.66, 0.06, tmix(0.85, [0.14, 0.145, 0.10], 0.3));
            d.bx(-0.78, 0.0, 0.16, 0.36, 0.0, lin(0.05, 0.05, 0.05));
            d.bx(1.2, 0.0, 0.92, 0.095, 0.02, lin(0.08, 0.085, 0.08));
            d.bx(2.08, 0.0, 0.09, 0.13, 0.01, lin(0.06, 0.06, 0.06));
            d.bx(-0.05, 0.0, 0.57, 0.49, 0.15, tmix(1.0, [0.16, 0.17, 0.12], 0.2));
            d.disc(-0.18, 0.14, 0.13, tm(0.45));
        }
        Kind::MgTruck | Kind::MortarTruck => {
            let d = pen(1.0, 0.0, 0.0);
            for (x, y) in [(-0.92, -0.63), (-0.92, 0.63), (0.92, -0.63), (0.92, 0.63)] {
                d.bx(x, y, 0.27, 0.13, 0.03, lin(0.03, 0.03, 0.033));
            }
            let body = [0.9 * (tl[0] * 0.82 + 0.036), 0.9 * (tl[1] * 0.82 + 0.032), 0.9 * (tl[2] * 0.82 + 0.025)];
            d.bx(0.0, 0.0, 1.47, 0.65, 0.13, lin(body[0], body[1], body[2]));
            d.bx(-0.74, 0.0, 0.62, 0.48, 0.02, lin(0.085, 0.07, 0.05));
            for s in [-1.0, 1.0] {
                d.bx(1.42, 0.44 * s, 0.05, 0.11, 0.02, lin(1.0, 0.92, 0.65));
            }
            d.bx(0.36, 0.0, 0.47, 0.55, 0.05, lin(0.05, 0.075, 0.09));
            d.bx(0.27, 0.0, 0.3, 0.46, 0.06, lin(body[0] * 1.12, body[1] * 1.12, body[2] * 1.12));
            if kind == Kind::MgTruck {
                d.disc(-0.58, 0.0, 0.16, lin(0.07, 0.07, 0.075));
                d.disc(-0.92, 0.0, 0.29, tm(1.0));
                d.disc(-0.92, 0.0, 0.19, cap);
                d.bx(-0.4, 0.0, 0.3, 0.075, 0.015, gunmetal);
                d.bx(0.17, 0.0, 0.36, 0.035, 0.0, gunmetal);
                d.bx(-0.56, 0.17, 0.1, 0.07, 0.01, lin(0.14, 0.15, 0.08));
            } else {
                d.disc(-0.58, 0.0, 0.24, lin(0.08, 0.08, 0.085));
                d.bx(-0.38, 0.0, 0.31, 0.13, 0.03, lin(0.10, 0.11, 0.09));
                d.disc(-0.12, 0.0, 0.07, lin(0.01, 0.01, 0.01));
                d.disc(-0.62, 0.36, 0.23, tm(1.0));
                d.disc(-0.62, 0.36, 0.15, cap);
                for k in 0..3 {
                    d.bx(-1.18, -0.30 + k as f32 * 0.15, 0.11, 0.06, 0.02, lin(0.42, 0.32, 0.10));
                }
            }
        }
        Kind::Carrier => {
            // Cab up front, a long canvas-covered bed on six wheels.
            let d = pen(0.92, 0.1, 0.0);
            for x in [1.12, -0.55, -1.12] {
                for s in [-1.0, 1.0] {
                    d.bx(x, 0.72 * s, 0.27, 0.14, 0.03, lin(0.03, 0.03, 0.033));
                }
            }
            let bc = [0.9 * (tl[0] * 0.8 + 0.04), 0.9 * (tl[1] * 0.8 + 0.036), 0.9 * (tl[2] * 0.8 + 0.028)];
            d.bx(-0.05, 0.0, 1.7, 0.68, 0.08, lin(bc[0] * 0.8, bc[1] * 0.8, bc[2] * 0.8));
            d.bx(1.18, 0.0, 0.52, 0.68, 0.1, lin(bc[0], bc[1], bc[2]));
            d.bx(1.04, 0.0, 0.16, 0.52, 0.04, lin(0.05, 0.075, 0.09));
            for s in [-1.0, 1.0] {
                d.bx(1.62, 0.46 * s, 0.05, 0.11, 0.02, lin(1.0, 0.92, 0.65));
            }
            let cv = [0.20 * 0.75 + tl[0] * 0.15, 0.19 * 0.75 + tl[1] * 0.15, 0.12 * 0.75 + tl[2] * 0.15];
            d.bx(-0.48, 0.0, 1.18, 0.68, 0.04, lin(cv[0], cv[1], cv[2]));
            for k in 0..4 {
                let x = -1.55 + (k as f32 + 0.5) / 1.4;
                d.line(&[(x, -0.64), (x, 0.64)], 0.06, lin(cv[0] * 0.8, cv[1] * 0.8, cv[2] * 0.8));
            }
            d.bx(-0.48, 0.0, 1.1, 0.04, 0.0, lin(cv[0] * 1.15, cv[1] * 1.15, cv[2] * 1.15));
        }
        _ => paint_foot_icon(&pen(1.0, 0.0, 0.0), kind, &tm, &tmix, gunmetal),
    }
}

/// Anyone on foot: gear under them, the body, then weapon and headgear.
fn paint_foot_icon(d: &Pen, kind: Kind, tm: &dyn Fn(f32) -> Color32, tmix: &dyn Fn(f32, [f32; 3], f32) -> Color32, gunmetal: Color32) {
    let olive_helmet = tmix(0.55, [0.10, 0.11, 0.07], 0.3);
    match kind {
        Kind::Heavy => d.bx(-0.72, 0.0, 0.38, 0.63, 0.08, lin(0.06, 0.06, 0.04)),
        Kind::Engineer => d.bx(-0.75, 0.0, 0.32, 0.56, 0.06, lin(0.22, 0.10, 0.04)),
        Kind::Railgunner => {
            d.bx(-0.74, 0.0, 0.32, 0.54, 0.06, lin(0.08, 0.085, 0.095));
            d.bx(-0.82, 0.0, 0.05, 0.34, 0.0, tm(1.8));
        }
        Kind::Zeus => d.disc(0.0, 0.0, 1.55, Color32::from_rgba_unmultiplied(44, 46, 58, 120)),
        Kind::Flamer => {
            for s in [-1.0, 1.0] {
                d.disc(-0.78, 0.27 * s, 0.27, lin(0.26, 0.24, 0.12));
                d.disc(-0.78, 0.27 * s, 0.08, lin(0.05, 0.05, 0.04));
            }
        }
        _ => {}
    }
    // The body: a team-colored uniform, except for these.
    let body = match kind {
        Kind::Shardbearer => lin(0.50, 0.53, 0.58),
        Kind::Zeus => lin(0.80, 0.78, 0.72),
        Kind::General => tmix(1.0, [0.11, 0.11, 0.08], 0.35),
        Kind::SuperRailgunner => lin(0.42, 0.45, 0.50),
        _ => tm(1.0),
    };
    d.disc(0.0, 0.0, 1.0, body);
    d.ring(0.0, 0.0, 0.94, 0.12, tm(0.45));
    match kind {
        Kind::Infantry => {
            d.bx(0.9, 0.3, 0.77, 0.095, 0.02, gunmetal);
            d.disc(-0.05, 0.0, 0.47, olive_helmet);
        }
        Kind::Sniper => {
            for (x, y) in [(0.3, -0.5), (-0.45, 0.4), (0.5, 0.55), (-0.6, -0.3)] {
                d.disc(x, y, 0.22, tmix(1.0, [0.05, 0.07, 0.03], 0.55));
            }
            d.bx(1.2, 0.28, 1.12, 0.07, 0.015, gunmetal);
            d.bx(0.55, 0.28, 0.24, 0.11, 0.02, lin(0.02, 0.02, 0.025));
            d.disc(-0.08, 0.0, 0.46, tmix(0.45, [0.06, 0.08, 0.035], 0.5));
        }
        Kind::Railgunner => {
            // Twin rails with glowing coils, dark helmet, lit visor.
            let glow = tm(1.8);
            d.bx(1.2, 0.2, 0.86, 0.05, 0.01, gunmetal);
            d.bx(1.2, 0.38, 0.86, 0.05, 0.01, gunmetal);
            for k in 0..4 {
                d.bx(0.72 + k as f32 * 0.38, 0.29, 0.045, 0.12, 0.0, glow);
            }
            d.bx(0.32, 0.29, 0.27, 0.18, 0.03, lin(0.06, 0.065, 0.075));
            d.disc(-0.05, 0.0, 0.47, tmix(0.4, [0.10, 0.11, 0.12], 0.6));
            d.bx(0.27, 0.0, 0.05, 0.22, 0.0, tm(2.0));
        }
        Kind::SuperRailgunner => {
            // Steel robot: striped shoulder plates, railgun arm, squat head, lit eye.
            let glow = tm(1.8);
            for s in [-1.0, 1.0] {
                d.bx(-0.05, 0.7 * s, 0.4, 0.28, 0.06, lin(0.34, 0.36, 0.40));
                d.bx(-0.1, 0.7 * s, 0.26, 0.05, 0.0, tm(1.0));
            }
            d.bx(1.3, 0.52, 0.86, 0.06, 0.01, gunmetal);
            d.bx(1.3, 0.74, 0.86, 0.06, 0.01, gunmetal);
            for k in 0..4 {
                d.bx(0.95 + k as f32 * 0.4, 0.63, 0.05, 0.14, 0.0, glow);
            }
            d.bx(0.45, 0.63, 0.34, 0.24, 0.04, lin(0.22, 0.23, 0.26));
            d.bx(0.05, 0.0, 0.38, 0.35, 0.08, lin(0.55, 0.58, 0.63));
            d.bx(0.33, 0.0, 0.05, 0.2, 0.0, tm(2.0));
        }
        Kind::Swordsman => {
            // Sword held out to the right, shield on the left, plumed helmet.
            let (cs, sn) = (0.55f32.cos(), 0.55f32.sin());
            let rot = |x: f32, y: f32| (0.2 + x * cs - y * sn, 0.6 + x * sn + y * cs);
            d.line(&[rot(0.0, 0.0), rot(1.35, 0.0)], 0.12, lin(0.70, 0.72, 0.76));
            d.line(&[rot(0.12, -0.2), rot(0.12, 0.2)], 0.1, lin(0.25, 0.2, 0.08));
            d.ell(0.5, -0.5, 0.28, 0.62, tm(0.9));
            d.ell(0.5, -0.5, 0.2, 0.54, lin(0.32, 0.33, 0.36));
            d.disc(-0.05, 0.0, 0.5, lin(0.42, 0.43, 0.46));
            d.bx(-0.05, 0.0, 0.42, 0.08, 0.0, tm(1.1));
        }
        Kind::Heavy => {
            d.bx(0.95, 0.24, 0.81, 0.16, 0.03, gunmetal);
            d.bx(0.5, 0.55, 0.23, 0.18, 0.03, lin(0.14, 0.15, 0.08));
            d.disc(-0.05, 0.0, 0.58, lin(0.07, 0.07, 0.075));
            d.ring(-0.05, 0.0, 0.42, 0.1, tm(0.8));
        }
        Kind::General => {
            let gold = lin(0.9, 0.68, 0.18);
            for s in [-1.0, 1.0] {
                d.bx(-0.08, 0.7 * s, 0.22, 0.18, 0.05, gold);
            }
            d.bx(0.74, 0.3, 0.36, 0.12, 0.025, lin(0.40, 0.41, 0.44));
            d.ell(0.3, 0.0, 0.24, 0.4, lin(0.03, 0.03, 0.03));
            d.disc(-0.05, 0.0, 0.5, tmix(0.4, [0.08, 0.08, 0.06], 0.5));
            d.ring(-0.05, 0.0, 0.43, 0.1, gold);
            // A star on the cap, point forward.
            let star: Vec<(f32, f32)> = (0..10)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::PI / 5.0;
                    let r = if k % 2 == 0 { 0.26 } else { 0.11 };
                    (-0.05 + a.cos() * r, a.sin() * r)
                })
                .collect();
            for k in 0..5 {
                let (p, l, n) = (star[2 * k], star[(2 * k + 9) % 10], star[2 * k + 1]);
                d.poly(&[(-0.05, 0.0), l, p, n], lin(1.0, 0.8, 0.25));
            }
        }
        Kind::Medic => {
            d.bx(0.65, 0.28, 0.27, 0.085, 0.02, gunmetal);
            d.disc(-0.05, 0.0, 0.52, lin(0.80, 0.80, 0.78));
            d.bx(-0.05, 0.0, 0.3, 0.085, 0.0, lin(0.75, 0.04, 0.04));
            d.bx(-0.05, 0.0, 0.085, 0.3, 0.0, lin(0.75, 0.04, 0.04));
        }
        Kind::Rocket => {
            d.bx(0.45, 0.45, 1.07, 0.16, 0.02, lin(0.30, 0.33, 0.20));
            d.bx(1.48, 0.45, 0.05, 0.17, 0.0, gunmetal);
            d.bx(-0.58, 0.45, 0.05, 0.17, 0.0, gunmetal);
            d.ell(1.66, 0.45, 0.22, 0.14, lin(0.22, 0.24, 0.15));
            d.disc(-0.05, 0.0, 0.47, olive_helmet);
        }
        Kind::Engineer => {
            d.bx(0.75, 0.28, 0.47, 0.085, 0.02, gunmetal);
            d.disc(-0.05, 0.0, 0.5, lin(0.85, 0.62, 0.10));
            d.bx(-0.05, 0.0, 0.42, 0.06, 0.0, lin(0.55, 0.38, 0.05));
        }
        Kind::Flash => {
            // Crackling with his team-colored lightning, fists, cowl, amber visor.
            let bolt = tm(4.0);
            for (a0, a1) in [(-2.6f32, -1.7f32), (-0.4, 0.5), (1.5, 2.3)] {
                let pts: Vec<(f32, f32)> = (0..=6)
                    .map(|k| {
                        let a = a0 + (a1 - a0) * k as f32 / 6.0;
                        let rad = 1.32 + if k % 2 == 0 { 0.12 } else { -0.12 };
                        (a.cos() * rad, a.sin() * rad)
                    })
                    .collect();
                d.line(&pts, 0.1, bolt);
            }
            for s in [-1.0, 1.0] {
                d.disc(0.85, 0.38 * s, 0.17, tm(0.8));
            }
            d.disc(-0.02, 0.0, 0.46, tm(0.75));
            d.ring(-0.02, 0.0, 0.45, 0.05, tm(0.35));
            d.arc(-0.02, 0.0, 0.36, -1.35, 1.35, 0.14, lin(1.0, 0.75, 0.2));
            d.line(&[(-0.1, 0.0), (-0.55, 0.0)], 0.12, tm(0.5));
        }
        Kind::Shardbearer => {
            // Greatsword held out to the right, pauldrons, tabard, visor.
            let (cs, sn) = (0.75f32.cos(), 0.75f32.sin());
            let at = |a: f32, n: f32| (0.25 + a * cs - n * sn, 0.55 + a * sn + n * cs);
            d.poly(&[at(0.3, -0.2), at(2.25, -0.05), at(2.25, 0.05), at(0.3, 0.2)], lin(0.80, 0.85, 0.92));
            d.line(&[at(0.28, 0.35), at(0.28, -0.35)], 0.14, lin(0.25, 0.26, 0.3));
            for s in [-1.0, 1.0] {
                d.ell(-0.05, 0.72 * s, 0.53, 0.43, tm(0.85));
                d.ell(-0.05, 0.72 * s, 0.47, 0.37, lin(0.56, 0.59, 0.65));
            }
            d.bx(-0.15, 0.0, 0.75, 0.2, 0.0, tm(0.9));
            d.disc(0.0, 0.0, 0.48, lin(0.62, 0.65, 0.71));
            d.bx(0.3, 0.0, 0.05, 0.26, 0.0, lin(0.55, 0.8, 1.0));
        }
        Kind::Zeus => {
            // Robe with a sash, bare arms, a thunderbolt in his right hand,
            // white hair and beard under a gold laurel.
            d.line(&[(0.71, -0.59), (-0.77, 0.51)], 0.4, tm(1.0));
            let skin = lin(0.50, 0.30, 0.18);
            d.line(&[(0.05, 0.85), (0.75, 0.95)], 0.34, skin);
            d.line(&[(0.05, -0.85), (0.6, -0.75)], 0.34, skin);
            let bolt = [(-0.25, 1.15), (0.6, 0.81), (0.87, 1.11), (1.7, 0.85)];
            d.line(&bolt, 0.3, Color32::from_rgba_unmultiplied(255, 236, 170, 90));
            d.line(&bolt, 0.12, lin(1.0, 0.95, 0.7));
            d.ell(0.4, 0.0, 0.34, 0.27, lin(0.78, 0.78, 0.8));
            d.ell(-0.12, 0.0, 0.575, 0.5, lin(0.86, 0.86, 0.88));
            d.arc(-0.02, 0.0, 0.4, 0.64, std::f32::consts::TAU - 0.64, 0.12, lin(0.95, 0.66, 0.16));
        }
        Kind::Scout => {
            // Both hands holding binoculars up, wide-brimmed hat with a team band.
            for s in [-1.0, 1.0] {
                d.bx(0.98, 0.2 * s, 0.35, 0.15, 0.05, gunmetal);
                d.ell(1.32, 0.2 * s, 0.06, 0.12, lin(0.25, 0.55, 0.8));
                d.disc(0.78, 0.42 * s, 0.16, lin(0.42, 0.26, 0.17));
            }
            d.disc(-0.08, 0.0, 0.72, lin(0.19, 0.14, 0.07));
            d.ring(-0.08, 0.0, 0.42, 0.1, tm(0.8));
            d.disc(-0.08, 0.0, 0.37, lin(0.26, 0.20, 0.10));
        }
        Kind::Bomber => {
            // Sticks of explosive with red caps, strap, wire, balaclava, blinking light.
            for k in -1..=1 {
                let y = k as f32 * 0.38;
                d.bx(0.62, y, 0.39, 0.15, 0.03, lin(0.52, 0.36, 0.16));
                d.bx(0.96, y, 0.06, 0.14, 0.02, lin(0.30, 0.05, 0.03));
            }
            d.bx(0.52, 0.0, 0.05, 0.62, 0.0, gunmetal);
            d.arc(0.2, 0.0, 0.62, -1.4, 1.4, 0.05, lin(0.45, 0.03, 0.02));
            d.disc(-0.18, 0.0, 0.45, lin(0.045, 0.042, 0.04));
            d.ring(-0.18, 0.0, 0.36, 0.08, tm(0.95));
            d.disc(0.55, 0.0, 0.1, lin(1.0, 0.05, 0.02));
        }
        Kind::Shotgunner => {
            // Bandolier of red shells, short barrel with a wooden pump, flat cap.
            let (cx, cy, ux, uy) = (-0.077, -0.064, -0.64, 0.77);
            d.line(&[(cx - ux * 0.85, cy - uy * 0.85), (cx + ux * 0.85, cy + uy * 0.85)], 0.22, lin(0.10, 0.055, 0.03));
            for k in -2..=2 {
                let s = k as f32 / 3.6;
                d.disc(cx + ux * s, cy + uy * s, 0.085, lin(0.55, 0.06, 0.04));
            }
            d.bx(0.85, 0.3, 0.64, 0.13, 0.02, gunmetal);
            d.bx(0.98, 0.3, 0.23, 0.18, 0.03, lin(0.26, 0.12, 0.045));
            d.ell(0.36, 0.0, 0.22, 0.36, lin(0.075, 0.05, 0.03));
            d.disc(-0.05, 0.0, 0.5, tmix(0.35, [0.17, 0.11, 0.065], 0.75));
        }
        Kind::Flamer => {
            // A stubby wand with a pilot light, gas mask under a dark helmet.
            d.bx(0.85, 0.3, 0.62, 0.105, 0.02, gunmetal);
            d.bx(0.55, 0.3, 0.12, 0.15, 0.02, lin(0.2, 0.17, 0.1));
            d.disc(1.5, 0.3, 0.14, lin(1.0, 0.6, 0.15));
            d.disc(-0.05, 0.0, 0.5, lin(0.08, 0.085, 0.07));
            d.ring(-0.05, 0.0, 0.36, 0.09, tm(0.85));
            d.disc(0.42, 0.0, 0.15, lin(0.14, 0.14, 0.12));
        }
        _ => {}
    }
}

/// Two troops, one behind the other.
fn paint_duplicate_icon(p: &egui::Painter, rect: Rect, team: Color32) {
    let c = rect.center();
    paint_kind_icon(p, c + Vec2::new(-4.0, -3.5), 5.5, Kind::Infantry, team.linear_multiply(0.55));
    paint_kind_icon(p, c + Vec2::new(-1.0, 3.5), 5.5, Kind::Infantry, team);
}

/// Two swap arrows, the lower one in the destination team's color.
fn paint_convert_icon(p: &egui::Painter, rect: Rect, team: Color32) {
    let c = rect.center();
    let w = rect.width() * 0.34;
    let s1 = Stroke::new(2.0_f32, Color32::from_gray(200));
    let s2 = Stroke::new(2.0_f32, team);
    let y1 = c.y - rect.height() * 0.16;
    let y2 = c.y + rect.height() * 0.16;
    p.line_segment([Pos2::new(c.x - w, y1), Pos2::new(c.x + w, y1)], s1);
    p.line_segment([Pos2::new(c.x + w, y1), Pos2::new(c.x + w - 4.0, y1 - 4.0)], s1);
    p.line_segment([Pos2::new(c.x + w, y1), Pos2::new(c.x + w - 4.0, y1 + 4.0)], s1);
    p.line_segment([Pos2::new(c.x + w, y2), Pos2::new(c.x - w, y2)], s2);
    p.line_segment([Pos2::new(c.x - w, y2), Pos2::new(c.x - w + 4.0, y2 - 4.0)], s2);
    p.line_segment([Pos2::new(c.x - w, y2), Pos2::new(c.x - w + 4.0, y2 + 4.0)], s2);
}

/// A little keep with battlements and a flag on top.
fn paint_fort_icon(p: &egui::Painter, r: Rect, team: Color32) {
    let c = r.center() + Vec2::new(0.0, 3.0);
    let stone = Color32::from_rgb(150, 152, 158);
    p.rect_filled(Rect::from_center_size(c + Vec2::new(0.0, 2.0), Vec2::new(20.0, 11.0)), 0.0, stone);
    for x in [-8.0, 0.0, 8.0] {
        p.rect_filled(Rect::from_center_size(c + Vec2::new(x, -5.0), Vec2::new(4.0, 4.0)), 0.0, stone);
    }
    p.rect_filled(Rect::from_center_size(c + Vec2::new(0.0, 4.5), Vec2::new(5.0, 6.0)), 0.0, Color32::from_rgb(28, 30, 36));
    p.line_segment([c + Vec2::new(0.0, -6.0), c + Vec2::new(0.0, -15.0)], Stroke::new(1.2_f32, TEXT));
    p.rect_filled(Rect::from_min_size(c + Vec2::new(0.6, -15.0), Vec2::new(7.0, 4.5)), 0.0, team);
}

fn paint_tile_icon(p: &egui::Painter, rect: Rect, t: Option<Tile>) {
    match t {
        Some(Tile::Wall) => {
            p.rect_filled(rect.shrink(2.0).translate(Vec2::new(2.0, 2.0)), 2.0, Color32::from_black_alpha(120));
            p.rect_filled(rect.shrink(2.0), 2.0, Color32::from_rgb(120, 120, 124));
            p.rect_stroke(rect.shrink(2.0), 2.0, Stroke::new(1.0_f32, Color32::from_rgb(70, 70, 74)), egui::StrokeKind::Inside);
        }
        Some(Tile::Sandbag) => {
            let r = rect.shrink(3.0);
            for row in 0..3 {
                for col in 0..2 {
                    let off = if row % 2 == 0 { 0.0 } else { r.width() * 0.25 };
                    let x = r.left() + off + col as f32 * r.width() * 0.5;
                    let y = r.top() + row as f32 * r.height() / 3.0;
                    let b = Rect::from_min_size(Pos2::new(x, y), Vec2::new(r.width() * 0.48, r.height() / 3.0 - 1.0));
                    if b.right() <= r.right() + 1.0 {
                        p.rect_filled(b, 3.0, Color32::from_rgb(150, 128, 88));
                    }
                }
            }
        }
        Some(Tile::HalfWall) => {
            let r = rect.shrink(2.0);
            let slab = Rect::from_min_max(Pos2::new(r.left(), r.center().y - r.height() * 0.22), Pos2::new(r.right(), r.center().y + r.height() * 0.22));
            p.rect_filled(slab.translate(Vec2::new(2.0, 2.0)), 2.0, Color32::from_black_alpha(110));
            p.rect_filled(slab, 2.0, Color32::from_rgb(160, 158, 150));
            p.line_segment([slab.center_top(), slab.center_bottom()], Stroke::new(1.0_f32, Color32::from_rgb(120, 118, 112)));
            p.rect_stroke(slab, 2.0, Stroke::new(1.0_f32, Color32::from_rgb(110, 108, 102)), egui::StrokeKind::Inside);
        }
        Some(Tile::Wire) => {
            let r = rect.shrink(3.0);
            let s = Stroke::new(1.2_f32, Color32::from_rgb(160, 160, 165));
            for i in 0..4 {
                let x = r.left() + i as f32 * r.width() / 3.0;
                p.line_segment([Pos2::new(x - 4.0, r.top()), Pos2::new(x + 4.0, r.bottom())], s);
                p.line_segment([Pos2::new(x + 4.0, r.top()), Pos2::new(x - 4.0, r.bottom())], s);
            }
        }
        _ => {
            let r = rect.shrink(4.0);
            p.circle_stroke(r.center(), r.width() * 0.45, Stroke::new(1.5_f32, Color32::from_rgb(230, 90, 80)));
            p.line_segment(
                [r.left_top() + Vec2::splat(4.0), r.right_bottom() - Vec2::splat(4.0)],
                Stroke::new(1.5_f32, Color32::from_rgb(230, 90, 80)),
            );
        }
    }
}

/// A land mine: a squat disc with a pressure plate in the team's color.
fn paint_mine_icon(p: &egui::Painter, rect: Rect, team: Color32) {
    let c = rect.center();
    p.circle_filled(c + Vec2::new(1.5, 1.5), 9.0, Color32::from_black_alpha(110));
    p.circle_filled(c, 9.0, Color32::from_rgb(78, 82, 70));
    p.circle_stroke(c, 9.0, Stroke::new(1.0_f32, Color32::from_rgb(50, 53, 46)));
    for k in 0..6 {
        let a = k as f32 * std::f32::consts::TAU / 6.0;
        p.circle_filled(c + Vec2::angled(a) * 6.5, 1.1, Color32::from_rgb(120, 124, 110));
    }
    p.circle_filled(c, 3.6, team);
}

/// A patch of land: meadow, a river with a bridge over it, and trees.
fn paint_terrain_icon(p: &egui::Painter, rect: Rect) {
    let r = rect.shrink(2.0);
    p.rect_filled(r, 3.0, Color32::from_rgb(92, 112, 70));
    let water = Stroke::new(4.0_f32, Color32::from_rgb(60, 110, 160));
    let pts: Vec<Pos2> = (0..=8).map(|k| {
        let t = k as f32 / 8.0;
        Pos2::new(r.left() + t * r.width(), r.center().y + (t * 7.0).sin() * 3.0 + 2.0)
    }).collect();
    p.add(egui::Shape::line(pts, water));
    p.rect_filled(Rect::from_center_size(Pos2::new(r.left() + r.width() * 0.62, r.center().y + 2.0), Vec2::new(4.0, 10.0)), 0.0, Color32::from_rgb(150, 118, 78));
    for (x, y) in [(0.2, 0.22), (0.38, 0.18), (0.28, 0.32), (0.78, 0.78), (0.62, 0.86), (0.86, 0.9)] {
        p.circle_filled(Pos2::new(r.left() + x * r.width(), r.top() + y * r.height()), 3.0, Color32::from_rgb(38, 74, 42));
    }
}

/// A full-width selectable card with an icon area on the left.
fn tool_card(
    ui: &mut egui::Ui,
    selected: bool,
    title: &str,
    hotkey: &str,
    sub: &str,
    icon: impl FnOnce(&egui::Painter, Rect),
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
    let p = ui.painter();
    let bg = if selected {
        ACCENT.linear_multiply(0.22)
    } else if resp.hovered() {
        CARD_HOVER
    } else {
        CARD_BG
    };
    p.rect_filled(rect, 6.0, bg);
    if selected {
        p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, ACCENT), egui::StrokeKind::Inside);
    }
    let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + 22.0, rect.center().y), Vec2::splat(26.0));
    icon(p, icon_rect);
    p.text(
        Pos2::new(rect.left() + 44.0, rect.top() + 5.0),
        Align2::LEFT_TOP,
        title,
        FontId::new(15.5, semi()),
        if selected { Color32::WHITE } else { TEXT },
    );
    p.text(Pos2::new(rect.left() + 44.0, rect.bottom() - 5.0), Align2::LEFT_BOTTOM, sub, FontId::proportional(12.0), TEXT_DIM);
    p.text(Pos2::new(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, hotkey, FontId::proportional(12.5), TEXT_DIM);
    resp
}

/// Boxes that show up when they're empty, too.
fn visible_checkboxes(ui: &mut egui::Ui) {
    let w = &mut ui.style_mut().visuals.widgets;
    w.inactive.bg_fill = Color32::from_rgb(44, 49, 58);
    for v in [&mut w.inactive, &mut w.hovered, &mut w.active] {
        v.bg_stroke = Stroke::new(1.0_f32, TEXT_DIM);
        v.corner_radius = CornerRadius::same(3);
    }
}

/// "Label  [slider] value" that always fits the panel width.
/// The slider covers the usual values; the number beside it takes any.
fn slider_row(ui: &mut egui::Ui, label: &str, slider: egui::Slider<'_>) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(Vec2::new(52.0, 18.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, FontId::proportional(11.5), TEXT);
        ui.spacing_mut().slider_width = (ui.available_width() - 52.0).max(40.0);
        // As tall as the value box, so slider and value line up.
        ui.spacing_mut().interact_size.y = 18.0;
        ui.add(slider.clamping(egui::SliderClamping::Never));
    })
    .response
}

/// A label and a box to type into. Gives back what it says whenever that
/// changes; once you're done typing it shows `value` again.
fn text_box_row(ui: &mut egui::Ui, label: &str, value: &str, hint: &str) -> Option<String> {
    let (r, _) = ui.allocate_exact_size(Vec2::new(68.0, 18.0), Sense::hover());
    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, FontId::proportional(11.5), TEXT);
    let id = egui::Id::new(("text box", label));
    let (typed, fresh) = (id.with("typed"), id.with("fresh"));
    let mut text = ui.data(|d| d.get_temp::<String>(typed)).filter(|_| ui.memory(|m| m.has_focus(id))).unwrap_or_else(|| value.to_string());
    let te = egui::TextEdit::singleline(&mut text)
        .id(id)
        .hint_text(hint)
        .desired_width(84.0)
        .background_color(Color32::from_rgb(14, 15, 19))
        .margin(Margin::symmetric(5, 2));
    let out = ui
        .scope(|ui| {
            let v = ui.visuals_mut();
            v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(78, 83, 96));
            v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(130, 136, 152));
            v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
            te.show(ui)
        })
        .inner;
    let re = out.response;
    // The first click takes hold of all of it, so typing replaces it.
    if re.gained_focus() {
        ui.data_mut(|d| d.insert_temp(fresh, true));
    }
    if !ui.input(|i| i.pointer.any_down()) && re.has_focus() && ui.data_mut(|d| d.remove_temp::<bool>(fresh)).is_some() {
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
        let mut state = out.state;
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
        ui.ctx().request_repaint();
    }
    let changed = re.changed().then(|| text.clone());
    ui.data_mut(|d| d.insert_temp(typed, text));
    changed
}

/// Any number from zero up, however big.
fn read_number(text: &str) -> Option<f64> {
    text.replace([',', ' '], "").parse::<f64>().ok().filter(|v| *v >= 0.0)
}

fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    let w = ui.available_width();
    let n = options.len() as f32;
    let bw = (w - (n - 1.0) * 3.0) / n;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (v, label) in options {
            let sel = *value == *v;
            let text = RichText::new(*label).size(11.5).color(if sel { Color32::WHITE } else { TEXT });
            let b = egui::Button::new(text).fill(if sel { ACCENT.linear_multiply(0.35) } else { CARD_BG });
            if ui.add_sized([bw, 19.0], b).clicked() {
                *value = *v;
            }
        }
    });
}

/// Square icon button with three bars (menu), drawn rather than a font glyph.
fn menu_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 30.0), Sense::click());
    let p = ui.painter();
    let bg = if resp.hovered() { CARD_HOVER } else { CARD_BG };
    p.rect_filled(rect, 6.0, bg);
    let c = if active { ACCENT } else { TEXT };
    for i in -1..=1 {
        let y = rect.center().y + i as f32 * 5.5;
        p.line_segment([Pos2::new(rect.left() + 9.0, y), Pos2::new(rect.right() - 9.0, y)], Stroke::new(2.0_f32, c));
    }
    resp
}

/// Speaker icon toggle, drawn rather than a font glyph.
/// Square button with a hand-drawn icon (fonts lack consistent glyphs).
/// Disabled buttons are dimmed and ignore clicks but still show their tooltip.
fn icon_button(ui: &mut egui::Ui, enabled: bool, paint: fn(&egui::Painter, Pos2, Color32)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 30.0), Sense::click());
    let p = ui.painter();
    let hovered = enabled && resp.hovered();
    p.rect_filled(rect, 6.0, if hovered { CARD_HOVER } else { CARD_BG });
    let col = if !enabled { TEXT_DIM.linear_multiply(0.55) } else if hovered { Color32::WHITE } else { TEXT };
    paint(p, rect.center(), col);
    if enabled && hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled {
        resp
    } else {
        // Keep the hover text, drop the click.
        let mut r = resp;
        r.flags.remove(egui::response::Flags::CLICKED);
        r
    }
}

/// Arrowhead with its tip at `tip`, pointing along unit vector `d`.
fn arrow_head(p: &egui::Painter, tip: Pos2, d: Vec2, size: f32, col: Color32) {
    let n = Vec2::new(-d.y, d.x);
    p.add(egui::Shape::convex_polygon(
        vec![tip, tip - d * size + n * size * 0.75, tip - d * size - n * size * 0.75],
        col,
        Stroke::NONE,
    ));
}

/// Arc around `c` from angle `a0` to `a1` (screen space, y down). Returns the
/// end point and the direction of travel there.
fn arc(p: &egui::Painter, c: Pos2, r: f32, a0: f32, a1: f32, col: Color32) -> (Pos2, Vec2) {
    let n = 18;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            c + Vec2::new(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.8_f32, col)));
    let end = c + Vec2::new(a1.cos(), a1.sin()) * r;
    let s = (a1 - a0).signum();
    (end, Vec2::new(-a1.sin(), a1.cos()) * s)
}

fn paint_undo(p: &egui::Painter, c: Pos2, col: Color32) {
    use std::f32::consts::PI;
    let c = c + Vec2::new(0.0, 2.0);
    let (end, d) = arc(p, c, 6.0, 2.0 * PI + 0.5, PI + 0.15, col);
    arrow_head(p, end + d * 2.5, d, 4.0, col);
}

fn paint_redo(p: &egui::Painter, c: Pos2, col: Color32) {
    use std::f32::consts::PI;
    let c = c + Vec2::new(0.0, 2.0);
    let (end, d) = arc(p, c, 6.0, PI - 0.5, 2.0 * PI - 0.15, col);
    arrow_head(p, end + d * 2.5, d, 4.0, col);
}

fn paint_reset(p: &egui::Painter, c: Pos2, col: Color32) {
    use std::f32::consts::PI;
    let (end, d) = arc(p, c, 6.5, 0.2 * PI, -1.35 * PI, col);
    arrow_head(p, end + d * 2.0, d, 4.0, col);
}

fn paint_trash(p: &egui::Painter, c: Pos2, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    // Lid and handle.
    p.line_segment([c + Vec2::new(-7.0, -5.0), c + Vec2::new(7.0, -5.0)], s);
    p.line_segment([c + Vec2::new(-2.5, -7.5), c + Vec2::new(2.5, -7.5)], s);
    p.line_segment([c + Vec2::new(-2.5, -7.5), c + Vec2::new(-2.5, -5.0)], s);
    p.line_segment([c + Vec2::new(2.5, -7.5), c + Vec2::new(2.5, -5.0)], s);
    // Can, slightly tapered, with ribs.
    let body = vec![c + Vec2::new(-5.5, -3.0), c + Vec2::new(5.5, -3.0), c + Vec2::new(4.5, 8.0), c + Vec2::new(-4.5, 8.0)];
    p.add(egui::Shape::closed_line(body, s));
    for x in [-2.0f32, 2.0] {
        p.line_segment([c + Vec2::new(x, -0.5), c + Vec2::new(x * 0.85, 5.5)], Stroke::new(1.2_f32, col));
    }
}

fn speaker_button(ui: &mut egui::Ui, muted: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 28.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 6.0, if resp.hovered() { CARD_HOVER } else { CARD_BG });
    let c = rect.center() + Vec2::new(-4.0, 0.0);
    let col = if muted { TEXT_DIM } else { TEXT };
    p.rect_filled(Rect::from_center_size(c + Vec2::new(-4.0, 0.0), Vec2::new(4.0, 6.0)), 1.0, col);
    p.add(egui::Shape::convex_polygon(
        vec![c + Vec2::new(-2.0, -3.0), c + Vec2::new(3.0, -7.0), c + Vec2::new(3.0, 7.0), c + Vec2::new(-2.0, 3.0)],
        col,
        Stroke::NONE,
    ));
    if muted {
        let s = Stroke::new(1.6_f32, Color32::from_rgb(230, 90, 80));
        let o = c + Vec2::new(9.0, 0.0);
        p.line_segment([o + Vec2::new(-3.0, -3.0), o + Vec2::new(3.0, 3.0)], s);
        p.line_segment([o + Vec2::new(-3.0, 3.0), o + Vec2::new(3.0, -3.0)], s);
    } else {
        for (r, a) in [(6.0f32, 0.9f32), (10.0, 0.6)] {
            let pts: Vec<Pos2> = (0..=8)
                .map(|i| {
                    let t = -0.8 + 1.6 * i as f32 / 8.0;
                    c + Vec2::new(2.0 + r * t.cos(), r * t.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, Stroke::new(1.5_f32, col.linear_multiply(a))));
        }
    }
    resp
}

pub fn draw(ctx: &egui::Context, game: &mut Game) {
    // Never let a clicked button keep keyboard focus, otherwise Space would
    // both "press" it and fire the Start/Pause hotkey. Boxes to type into do
    // keep it: unlike buttons and sliders, they can be both clicked and dragged.
    if let Some(id) = ctx.memory(|m| m.focused()) {
        if !ctx.read_response(id).is_some_and(|r| r.sense.senses_click() && r.sense.senses_drag()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
    }
    top_bar(ctx, game);
    if game.show_left {
        left_panel(ctx, game);
    }
    if game.show_right {
        army_panel(ctx, game);
    }
    tool_options(ctx, game);
    overlays(ctx, game);
    terrain_editor(ctx, game);
    // Free map area between the panels, so "fit" centers the map there.
    let r = ctx.available_rect();
    let ppp = ctx.pixels_per_point();
    game.cam.free_min = glam::Vec2::new(r.min.x * ppp, r.min.y * ppp);
    game.cam.free_max = glam::Vec2::new(r.max.x * ppp, r.max.y * ppp);
    if game.fit_frames > 0 {
        game.cam.map = game.world.size();
        if game.start_fit_whole_map {
            game.cam.fit(game.world.arena, game.world.size());
        } else {
            game.cam.home();
        }
        game.fit_frames -= 1;
    }
}

fn top_bar(ctx: &egui::Context, game: &mut Game) {
    egui::TopBottomPanel::top("top")
        .frame(egui::Frame::default().fill(PANEL_BG).inner_margin(Margin::symmetric(12, 8)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if menu_button(ui, game.show_left).on_hover_text("Show / hide tools (H)").clicked() {
                    game.show_left = !game.show_left;
                }
                ui.add_space(4.0);
                ui.label(RichText::new("WARX").size(24.0).family(bold()).color(ACCENT));
                ui.add_space(20.0);

                let (label, fill) = match game.phase {
                    Phase::Setup => ("▶  START BATTLE", Color32::from_rgb(196, 64, 40)),
                    Phase::Running => ("⏸  PAUSE", Color32::from_rgb(60, 66, 78)),
                    Phase::Paused => ("▶  RESUME", Color32::from_rgb(52, 140, 70)),
                };
                let b = egui::Button::new(RichText::new(label).size(15.5).family(bold()).color(Color32::WHITE)).fill(fill);
                if ui.add_sized([156.0, 30.0], b).on_hover_text(if game.controlled().is_some() { "P" } else { "Space" }).clicked() {
                    game.start_or_toggle();
                }
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                let can_undo = game.can_undo();
                if icon_button(ui, can_undo, paint_undo).on_hover_text("Undo (⌘Z)").clicked() {
                    game.undo();
                }
                let can_redo = game.can_redo();
                if icon_button(ui, can_redo, paint_redo).on_hover_text("Redo (Shift ⌘Z)").clicked() {
                    game.redo();
                }
                ui.add_space(6.0);
                let can_reset = game.phase != Phase::Setup;
                if icon_button(ui, can_reset, paint_reset)
                    .on_hover_text("Reset: put everything back to how it was when you pressed Start (R)")
                    .clicked()
                {
                    game.reset();
                }
                if icon_button(ui, true, paint_trash).on_hover_text("Clear: remove all troops, defenses and mines").clicked() {
                    game.clear();
                }
                ui.spacing_mut().item_spacing.x = 8.0;

                ui.add_space(18.0);
                ui.label(RichText::new("SPEED").size(12.5).family(semi()).color(TEXT_DIM));
                ui.spacing_mut().item_spacing.x = 3.0;
                for (s, l) in [(1.0, "1×"), (2.0, "2×"), (4.0, "4×"), (10.0, "10×")] {
                    let sel = (game.speed - s).abs() < 1e-3;
                    let b = egui::Button::new(RichText::new(l).size(14.5).color(if sel { Color32::WHITE } else { TEXT }))
                        .fill(if sel { ACCENT.linear_multiply(0.4) } else { CARD_BG });
                    if ui.add_sized([36.0, 28.0], b).clicked() {
                        game.speed = s;
                    }
                }
                ui.spacing_mut().item_spacing.x = 8.0;

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let sel = game.show_right;
                    let armies_resp;
                    let b = egui::Button::new(
                        RichText::new("ARMIES").size(13.5).family(semi()).color(if sel { Color32::WHITE } else { TEXT }),
                    )
                    .fill(if sel { ACCENT.linear_multiply(0.35) } else { CARD_BG });
                    armies_resp = ui.add_sized([84.0, 28.0], b).on_hover_text("Show / hide the armies bar (J)");
                    if armies_resp.clicked() {
                        game.show_right = !game.show_right;
                    }
                    ui.add_space(14.0);
                    let speaker = speaker_button(ui, game.muted).on_hover_text("Mute / unmute (M)");
                    ui.add_space(6.0);
                    if ui.available_width() > 60.0 {
                        ui.label(RichText::new(format!("{} FPS", game.fps.round() as i32)).size(13.0).family(semi()).color(TEXT_DIM));
                    }
                    if speaker.clicked() {
                        game.muted = !game.muted;
                    }
                });
            });
        });
}

fn left_panel(ctx: &egui::Context, game: &mut Game) {
    egui::SidePanel::left("tools").resizable(false).exact_width(LEFT_W).frame(panel_frame()).show(ctx, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            section(ui, "TEAM");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for t in 0..MAX_TEAMS {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(25.0), Sense::click());
                    let p = ui.painter();
                    let c = team_color32(t);
                    let sel = game.team as usize == t;
                    p.circle_filled(rect.center(), if sel { 10.0 } else { 8.5 }, c);
                    if sel {
                        p.circle_stroke(rect.center(), 12.0, Stroke::new(2.0_f32, Color32::WHITE));
                    } else if resp.hovered() {
                        p.circle_stroke(rect.center(), 11.0, Stroke::new(1.0_f32, Color32::from_gray(150)));
                    }
                    if resp.on_hover_text(TEAM_NAMES[t]).clicked() {
                        game.team = t as u8;
                    }
                }
            });
            ui.label(
                RichText::new(format!("Placing for {} team   ·   Tab to cycle", TEAM_NAMES[game.team as usize]))
                    .size(13.0)
                    .color(team_color32(game.team as usize)),
            );

            section(ui, "TROOPS");
            let team_c = team_color32(game.team as usize);
            for (i, kind) in Kind::ALL.iter().enumerate() {
                if *kind == Kind::Tank {
                    section(ui, "VEHICLES");
                }
                if *kind == Kind::MgNest {
                    section(ui, "EMPLACEMENTS");
                }
                if kind.is_special() && !Kind::ALL[i - 1].is_special() {
                    section(ui, "SPECIAL");
                }
                let s = kind.stats();
                let sel = game.tool == Tool::Troop(*kind);
                let sub = troop_subtitle(*kind);
                let k = *kind;
                let key = kind.hotkey();
                let resp = tool_card(ui, sel, s.name, &key, &sub, |p, r| {
                    paint_kind_icon(p, r.center() - Vec2::new(3.0, 0.0), 7.5, k, team_c)
                });
                if resp.on_hover_text(s.blurb).clicked() {
                    game.select(Tool::Troop(*kind));
                }
                ui.add_space(1.0);
                if *kind == Kind::Flag {
                    let sel = game.tool == Tool::Fort;
                    if tool_card(ui, sel, "Fort", "O", "Walls, wire, guns and a flag", |p, r| paint_fort_icon(p, r, team_c)).clicked() {
                        game.select(Tool::Fort);
                    }
                    ui.add_space(1.0);
                }
            }

            section(ui, "DEFENSES & TOOLS");
            let defs: [(Tool, &str, &str, &str); 6] = [
                (Tool::Defense(Tile::Wall), "Wall", "Z", "Blocks movement and bullets"),
                (Tool::Defense(Tile::HalfWall), "Half Wall", "G", "Tough cover; can be shot over"),
                (Tool::Defense(Tile::Sandbag), "Sandbags", "C", "Cover; can be shot over"),
                (Tool::Defense(Tile::Wire), "Barbed Wire", "V", "Slows troops to a crawl"),
                (Tool::Mine, "Land Mine", "", "Goes off under enemies"),
                (Tool::Erase, "Eraser", "X", "Removes troops, defenses & mines"),
            ];
            for (tool, name, key, sub) in defs {
                let sel = game.tool == tool;
                let resp = tool_card(ui, sel, name, key, sub, |p, r| match tool {
                    Tool::Defense(t) => paint_tile_icon(p, r, Some(t)),
                    Tool::Mine => paint_mine_icon(p, r, team_c),
                    _ => paint_tile_icon(p, r, None),
                });
                if resp.clicked() {
                    game.select(tool);
                }
                ui.add_space(1.0);
            }
            let editing = game.tool == Tool::Edit;
            let tc = team_color32(game.team as usize);
            if tool_card(ui, editing, "Edit", "T", "Changes placed troops", |p, r| paint_convert_icon(p, r, tc)).clicked() {
                game.select(Tool::Edit);
            }
            ui.add_space(1.0);
            let copying = game.tool == Tool::Duplicate;
            if tool_card(ui, copying, "Duplicate", "`", "Copies a placed troop", |p, r| paint_duplicate_icon(p, r, tc)).clicked() {
                game.select(Tool::Duplicate);
            }

            section(ui, "MAP");
            if tool_card(ui, game.terrain_open, "Terrain Editor", "", "Size, rivers, forests, bridges", paint_terrain_icon).clicked() {
                game.terrain_open = true;
            }

            section(ui, "PRESETS");
            presets_section(ui, game);

            section(ui, "CONTROLS");
            for (k, d) in [
                ("Drag (nothing selected)", "move map"),
                ("Two-finger swipe", "move map"),
                ("Right / middle drag", "move map"),
                ("Pinch / wheel / + −", "zoom"),
                ("Drag with a tool", "place / draw"),
                ("Shift while placing", "keep tool"),
                ("Esc", "put tool away"),
                ("1–9, 0", "troops"),
                ("Z  /  G", "wall / half wall"),
                ("C  /  V", "sandbags / wire"),
                ("N", "scout"),
                ("K", "suicide bomber"),
                ("B", "barracks"),
                ("L", "flag"),
                ("O", "fort"),
                ("X", "eraser"),
                ("Click a troop", "follow it"),
                ("T", "convert team"),
                ("⌘Z  /  Shift ⌘Z", "undo / redo"),
                ("Space", "start / pause"),
                ("R", "reset battle"),
                ("F", "fit map"),
                ("H  /  J", "hide menus"),
                ("Y", "what the side knows"),
                ("M", "mute"),
            ] {
                key_row(ui, k, d);
            }
            section(ui, "IN CONTROL OF A TROOP");
            for (k, d) in [
                ("W A S D", "move"),
                ("Cursor", "aim"),
                ("Space / click", "attack"),
                ("E / two-finger click", "second ability"),
                ("Q  /  F", "more abilities"),
                ("Shift", "sprint"),
                ("F as Flash", "Flashtime on / off"),
                ("I", "immortal"),
                ("P", "pause"),
                ("Esc", "release"),
            ] {
                key_row(ui, k, d);
            }
        });
    });
}

fn key_row(ui: &mut egui::Ui, key: &str, what: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(13.0).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(what).size(13.0).color(TEXT_DIM));
        });
    });
}

fn troop_subtitle(kind: Kind) -> String {
    let s = kind.stats();
    if kind == Kind::Barracks {
        format!("HP {}  ·  turns out troops", s.hp as i32)
    } else if kind == Kind::Flag {
        format!("HP {}  ·  changes hands", fmt_num(s.hp as usize))
    } else if kind == Kind::Flash {
        format!("HP {}  ·  Mach {:.0}  ·  heals {}/s", s.hp as i32, s.speed / 343.0, s.regen as i32)
    } else if kind == Kind::Zeus {
        format!("HP {}  ·  {} m  ·  calls storms", s.hp as i32, s.range as i32)
    } else if kind.kills_outright() {
        format!("HP {}  ·  {} m  ·  one-hit kills", fmt_num(s.hp as usize), s.range as i32)
    } else if kind == Kind::Shardbearer {
        format!("HP {}  ·  cuts walls", s.hp as i32)
    } else if kind == Kind::Scout {
        format!("HP {}  ·  sees {} m  ·  {:.1} m/s", s.hp as i32, s.acquire as i32, s.speed)
    } else if kind == Kind::Bomber {
        format!("HP {}  ·  {} m blast  ·  {:.1} m/s", s.hp as i32, s.splash, s.speed)
    } else if s.melee {
        format!("HP {}  ·  melee  ·  {:.1} m/s", s.hp as i32, s.speed)
    } else if s.heal > 0.0 {
        format!("HP {}  ·  heals {}/s  ·  {:.1} m/s", s.hp as i32, s.heal as i32, s.speed)
    } else if s.repair > 0.0 {
        format!("HP {}  ·  builds & repairs", s.hp as i32)
    } else if kind == Kind::MortarTruck {
        format!("HP {}  ·  {}–{} m  ·  {:.1} m/s", s.hp as i32, s.min_range as i32, s.range as i32, s.speed)
    } else if s.min_range > 0.0 {
        format!("HP {}  ·  {}–{} m  ·  fixed", s.hp as i32, s.min_range as i32, s.range as i32)
    } else if kind.is_static() {
        format!("HP {}  ·  range {} m  ·  fixed", s.hp as i32, s.range as i32)
    } else {
        format!("HP {}  ·  {} m  ·  {:.1} m/s", s.hp as i32, s.range as i32, s.speed)
    }
}

/// Placement options for the selected tool, in a small window at the top left
/// of the map, under the title bar. It goes away with the tool once something is placed.
fn tool_options(ctx: &egui::Context, game: &mut Game) {
    let editing = game.tool == Tool::Edit && (!game.world.selected.is_empty() || !game.world.selected_mines.is_empty());
    if !editing && !matches!(game.tool, Tool::Troop(k) if k != Kind::Flag) && !matches!(game.tool, Tool::Defense(_) | Tool::Fort) {
        return;
    }
    let free = ctx.available_rect().shrink(10.0);
    egui::Area::new(egui::Id::new("tool_options"))
        .order(egui::Order::Foreground)
        .fixed_pos(free.left_top())
        .constrain_to(free)
        .fade_in(false)
        .show(ctx, |ui| {
            egui::Frame::default()
                .fill(PANEL_BG.to_opaque())
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(60, 64, 74)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(216.0);
                    let st = ui.style_mut();
                    st.override_font_id = Some(FontId::proportional(11.5));
                    st.spacing.button_padding = Vec2::new(4.0, 1.0);
                    st.spacing.item_spacing.y = 3.0;
                    // Only what would make no sense, or cover more than the map.
                    let map = game.world.size() * 1.5;
                    game.spacing = game.spacing.max(0.0).min(map);
                    game.brush_radius = game.brush_radius.max(0.5).min(map);
                    game.wall_radius = game.wall_radius.max(1.0).min(map);
                    game.block = game.block.max(1);
                    if let Tool::Defense(_) = game.tool {
                        segmented(ui, &mut game.wall_line, &[(true, "Line"), (false, "Paint")]);
                        slider_row(ui, "Thickness", egui::Slider::new(&mut game.wall_radius, 1.0..=8.0).suffix(" m"));
                        return;
                    }
                    if editing {
                        edit_options(ui, game);
                        return;
                    }
                    if game.tool == Tool::Fort {
                        segmented(ui, &mut game.fort, &[(Fort::Simple, "Simple"), (Fort::Advanced, "Advanced")]);
                        ui.label(RichText::new("Gate").size(11.5).color(TEXT));
                        segmented(ui, &mut game.fort_gate, &[(Gate::Up, "Up"), (Gate::Right, "Right"), (Gate::Down, "Down"), (Gate::Left, "Left")]);
                        return;
                    }
                    let Tool::Troop(kind) = game.tool else { return };
                    // The rest goes by the troop dropped into it.
                    if kind == Kind::Barracks {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let every = game.barracks_every.to_string();
                            if let Some(v) = text_box_row(ui, "Spawn every", &every, "").and_then(|t| read_number(&t)) {
                                game.barracks_every = v as f32;
                            }
                            ui.label("s");
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let cap = if game.barracks_cap == crate::sim::NONE { String::new() } else { game.barracks_cap.to_string() };
                            if let Some(t) = text_box_row(ui, "Limit", &cap, "Unlimited") {
                                if t.trim().is_empty() {
                                    game.barracks_cap = crate::sim::NONE;
                                } else if let Some(v) = read_number(&t) {
                                    game.barracks_cap = v as u32;
                                }
                            }
                        });
                        return;
                    }
                    if kind == Kind::Carrier {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let load = game.carrier_load.to_string();
                            if let Some(v) = text_box_row(ui, "Carries", &load, "").and_then(|t| read_number(&t)) {
                                game.carrier_load = v.min(crate::sim::world::HOLDS as f64) as u32;
                            }
                            ui.label("troops");
                        });
                    }
                    // Scouts go and find out; everyone else can start with it.
                    if kind == Kind::Scout {
                        ui.horizontal(|ui| {
                            visible_checkboxes(ui);
                            ui.checkbox(&mut game.last_seen, "Realistic").on_hover_text(
                                "Reports where it saw the enemy, not where the enemy is now.",
                            );
                        });
                    } else {
                        ui.horizontal(|ui| {
                            visible_checkboxes(ui);
                            // Objects hand theirs to the troops inside.
                            if kind != Kind::Carrier {
                                ui.checkbox(&mut game.intel, "Intel");
                            }
                            if !kind.is_static() && kind != Kind::Carrier {
                                ui.checkbox(&mut game.defend, "Defend");
                            }
                        });
                    }
                    segmented(
                        ui,
                        &mut game.place_mode,
                        &[(PlaceMode::Box, "Box"), (PlaceMode::Formation, "Formation"), (PlaceMode::Brush, "Brush"), (PlaceMode::Single, "Single")],
                    );
                    match game.place_mode {
                        PlaceMode::Box => {
                            slider_row(ui, "Spacing", egui::Slider::new(&mut game.spacing, 1.0..=5.0).suffix(" m"));
                        }
                        PlaceMode::Formation => {
                            slider_row(ui, "Block", egui::Slider::new(&mut game.block, 2..=30));
                            slider_row(ui, "Spacing", egui::Slider::new(&mut game.spacing, 1.0..=5.0).suffix(" m"));
                        }
                        PlaceMode::Brush => {
                            slider_row(ui, "Radius", egui::Slider::new(&mut game.brush_radius, 1.0..=60.0).suffix(" m"));
                            slider_row(ui, "Per frame", egui::Slider::new(&mut game.brush_rate, 1..=400));
                        }
                        PlaceMode::Single => {}
                    }
                });
        });
}

/// What the troops picked with the Edit tool are, to change as if placing them.
fn edit_options(ui: &mut egui::Ui, game: &mut Game) {
    use crate::sim::world::edit::Change;
    let picked: Vec<crate::sim::world::Unit> = game.world.selection().copied().collect();
    let n = picked.len() + game.world.selected_mines.len();
    ui.label(RichText::new(format!("{} selected", fmt_num(n))).size(12.0).family(semi()).color(TEXT));
    let mut change = None;
    // The same for all of them, if it is.
    fn all<T: PartialEq + Copy>(v: impl Iterator<Item = T>) -> Option<T> {
        let mut v = v.peekable();
        let first = *v.peek()?;
        v.all(|x| x == first).then_some(first)
    }
    let mine_teams = game.world.mines.iter().filter(|m| game.world.selected_mines.contains(&m.pos)).map(|m| m.team);
    let team = all(picked.iter().map(|u| u.team).chain(mine_teams));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for t in 0..MAX_TEAMS {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            let p = ui.painter();
            let on = team == Some(t as u8);
            p.circle_filled(rect.center(), if on { 8.5 } else { 7.0 }, team_color32(t));
            if on {
                p.circle_stroke(rect.center(), 10.5, Stroke::new(1.5_f32, Color32::WHITE));
            } else if resp.hovered() {
                p.circle_stroke(rect.center(), 9.5, Stroke::new(1.0_f32, Color32::from_gray(150)));
            }
            if resp.on_hover_text(TEAM_NAMES[t]).clicked() {
                change = Some(Change::Team(t as u8));
            }
        }
    });
    if !picked.is_empty() {
        let kind = all(picked.iter().map(|u| u.kind));
        egui::ComboBox::from_id_salt("edit kind")
            .width(150.0)
            .selected_text(kind.map_or("Mixed", |k| k.name()))
            .show_ui(ui, |ui| {
                for k in Kind::ALL {
                    if ui.selectable_label(kind == Some(k), k.name()).clicked() {
                        change = Some(Change::Kind(k));
                    }
                }
            });
        // A box for each order any of them takes; partly ticked when only some have it.
        let mut tick = |ui: &mut egui::Ui, label: &str, of: &dyn Fn(&crate::sim::world::Unit) -> Option<bool>, make: fn(bool) -> Change| {
            let v: Vec<bool> = picked.iter().filter_map(of).collect();
            if v.is_empty() {
                return;
            }
            let (some, every) = (v.iter().any(|&b| b), v.iter().all(|&b| b));
            let mut on = every;
            if ui.add(egui::Checkbox::new(&mut on, label).indeterminate(some && !every)).clicked() {
                change = Some(make(on));
            }
        };
        ui.horizontal(|ui| {
            visible_checkboxes(ui);
            tick(ui, "Intel", &|u| (!matches!(u.kind, Kind::Scout | Kind::Flag | Kind::Carrier | Kind::Barracks)).then_some(u.omni), Change::Intel);
            tick(ui, "Defend", &|u| (!u.kind.is_static() && u.kind != Kind::Carrier).then_some(u.defend), Change::Defend);
            tick(ui, "Realistic", &|u| (u.kind == Kind::Scout).then_some(u.last_seen), Change::Realistic);
        });
        let barracks: Vec<_> = picked.iter().filter(|u| u.kind == Kind::Barracks).collect();
        if !barracks.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let every = all(barracks.iter().map(|u| 1.0 / u.rate.max(1e-6))).map_or(String::new(), |v| format!("{}", (v * 100.0).round() / 100.0));
                if let Some(v) = text_box_row(ui, "Spawn every", &every, "Mixed").and_then(|t| read_number(&t)) {
                    change = Some(Change::Rate(1.0 / (v as f32).max(1e-3)));
                }
                ui.label("s");
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let cap = match all(barracks.iter().map(|u| u.cap)) {
                    Some(crate::sim::NONE) => String::new(),
                    Some(c) => c.to_string(),
                    None => "Mixed".into(),
                };
                if let Some(t) = text_box_row(ui, "Limit", &cap, "Unlimited") {
                    if t.trim().is_empty() {
                        change = Some(Change::Cap(crate::sim::NONE));
                    } else if let Some(v) = read_number(&t) {
                        change = Some(Change::Cap(v.min(u32::MAX as f64 - 1.0) as u32));
                    }
                }
            });
        }
        let carriers: Vec<_> = picked.iter().filter(|u| u.kind == Kind::Carrier).collect();
        if !carriers.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let load = all(carriers.iter().map(|u| u.cap)).map_or(String::new(), |c| c.to_string());
                if let Some(v) = text_box_row(ui, "Carries", &load, "Mixed").and_then(|t| read_number(&t)) {
                    change = Some(Change::Load(v.min(u32::MAX as f64) as u32));
                }
                ui.label("troops");
            });
        }
    }
    if let Some(c) = change {
        game.edit(c);
    }
}

/// Ground colors for the terrain preview, by tile.
fn terrain_color(t: u8) -> Color32 {
    match t {
        5 => Color32::from_rgb(50, 92, 136),
        6 => Color32::from_rgb(36, 70, 40),
        7 | 8 => Color32::from_rgb(146, 114, 76),
        9 => Color32::from_rgb(96, 138, 156),
        _ => Color32::from_rgb(96, 114, 72),
    }
}

/// Picture of the land `s` makes, a pixel for every `step` cells.
/// The editor's picture of the land: the last one made, while one for the
/// settings as they are now is made in the background.
#[derive(Default)]
struct Preview {
    shown: Option<(crate::sim::terrain::Settings, egui::TextureHandle)>,
    making: Option<(crate::sim::terrain::Settings, std::sync::mpsc::Receiver<egui::ColorImage>)>,
}

fn terrain_preview(ctx: &egui::Context, s: &crate::sim::terrain::Settings) -> Option<egui::TextureHandle> {
    use std::sync::{mpsc, Arc, Mutex};
    let id = egui::Id::new("terrain preview");
    let p = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Preview>>>(id).clone());
    let mut p = p.lock().unwrap();
    let show = |img| ctx.load_texture("terrain preview", img, egui::TextureOptions::NEAREST);
    if let Some((had, made)) = p.making.take() {
        match made.try_recv() {
            Ok(img) => p.shown = Some((had, show(img))),
            Err(mpsc::TryRecvError::Empty) => {
                p.making = Some((had, made));
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
    }
    let current = p.shown.as_ref().is_some_and(|(had, _)| had == s) || p.making.as_ref().is_some_and(|(had, _)| had == s);
    if !current && p.making.is_none() {
        // The first picture of a map no bigger than the least is quick enough to wait for.
        if p.shown.is_none() && crate::sim::map_cells(s.size) <= crate::sim::NAV_W {
            p.shown = Some((*s, show(preview_image(s))));
        } else {
            let (send, made) = mpsc::channel();
            let at = *s;
            std::thread::spawn(move || send.send(preview_image(&at)));
            p.making = Some((*s, made));
            ctx.request_repaint();
        }
    }
    p.shown.as_ref().map(|(_, tex)| tex.clone())
}

/// The land `s` makes, about 256 pixels across.
fn preview_image(s: &crate::sim::terrain::Settings) -> egui::ColorImage {
    let tiles = crate::sim::terrain::picture(s);
    let n = crate::sim::map_cells(s.size);
    let step = n.div_ceil(256).max(1);
    let side = n / step;
    let (mn, mx) = crate::sim::terrain::arena(s.size);
    let mut px = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            // Beyond the battlefield, dimmed as on the map.
            let at = (glam::Vec2::new(x as f32, y as f32) + 0.5) * (step as f32 * crate::sim::CELL);
            let out = at.cmplt(mn).any() || at.cmpgt(mx).any();
            let cells = (0..step * step).map(|k| tiles[(y * step + k / step) * n + x * step + k % step]);
            let c = if step <= 2 {
                // Whatever's most telling in the block: a bridge over water, water over trees.
                let rank = |t: u8| [0, 0, 0, 0, 0, 3, 1, 4, 4, 2, 0][t as usize % 11];
                terrain_color(cells.max_by_key(|&t| rank(t)).unwrap_or(0))
            } else {
                // Too many cells to a pixel for any one to stand out: their mix.
                let sum = cells.fold([0u32; 3], |a, t| {
                    let c = terrain_color(t);
                    [a[0] + c.r() as u32, a[1] + c.g() as u32, a[2] + c.b() as u32]
                });
                let k = (step * step) as u32;
                Color32::from_rgb((sum[0] / k) as u8, (sum[1] / k) as u8, (sum[2] / k) as u8)
            };
            px.push(if out { c.gamma_multiply(0.62) } else { c });
        }
    }
    egui::ColorImage { size: [side, side], pixels: px }
}

/// The terrain editor: a window in the middle of the screen, the rest dimmed.
fn terrain_editor(ctx: &egui::Context, game: &mut Game) {
    if !game.terrain_open {
        return;
    }
    enum Then {
        Stay,
        Make,
        Blank,
        Close,
    }
    let mut then = Then::Stay;
    let frame = egui::Frame::default()
        .fill(PANEL_BG.to_opaque())
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(60, 64, 74)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18));
    let modal = egui::Modal::new(egui::Id::new("terrain editor")).frame(frame).backdrop_color(Color32::from_black_alpha(160)).show(ctx, |ui| {
        ui.label(RichText::new("TERRAIN EDITOR").size(15.0).family(bold()).color(TEXT));
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            ui.vertical(|ui| {
                ui.set_width(270.0);
                let st = ui.style_mut();
                st.override_font_id = Some(FontId::proportional(12.5));
                st.spacing.item_spacing.y = 6.0;
                let t = &mut game.terrain;
                let max = crate::sim::MAX_ARENA;
                slider_row(ui, "Size", egui::Slider::new(&mut t.size, 64.0..=max).logarithmic(true).suffix(" m").step_by(2.0));
                slider_row(
                    ui,
                    "Forests",
                    egui::Slider::new(&mut t.trees, 0.0..=1.0)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                        .custom_parser(|s| s.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)),
                );
                slider_row(ui, "Rivers", egui::Slider::new(&mut t.rivers, 0..=6));
                slider_row(ui, "Bridges", egui::Slider::new(&mut t.bridges, 0..=6)).on_hover_text("On each river");
                slider_row(ui, "Fords", egui::Slider::new(&mut t.fords, 0..=6)).on_hover_text("On each river");
                slider_row(ui, "Lakes", egui::Slider::new(&mut t.lakes, 0..=10));
                t.size = t.size.max(0.0);
                t.trees = t.trees.max(0.0);
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let seed = t.seed.to_string();
                    if let Some(v) = text_box_row(ui, "Seed", &seed, "").and_then(|s| s.trim().parse::<u64>().ok()) {
                        t.seed = v;
                    }
                    if ui.add(egui::Button::new(RichText::new("Random").size(12.5)).fill(CARD_BG)).clicked() {
                        t.seed = fastrand::u64(..) % 1_000_000;
                    }
                });
            });
            match terrain_preview(ui.ctx(), &game.terrain) {
                Some(tex) => ui.add(egui::Image::new(&tex).fit_to_exact_size(Vec2::splat(256.0)).corner_radius(4)),
                None => ui.allocate_exact_size(Vec2::splat(256.0), egui::Sense::hover()).1,
            };
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let make = egui::Button::new(RichText::new("Generate").size(14.0).family(semi()).color(Color32::WHITE)).fill(ACCENT.linear_multiply(0.55));
            if ui.add_sized([110.0, 30.0], make).clicked() {
                then = Then::Make;
            }
            if ui.add_sized([90.0, 30.0], egui::Button::new(RichText::new("Blank").size(14.0)).fill(CARD_BG)).on_hover_text("Open ground, the whole map").clicked() {
                then = Then::Blank;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_sized([90.0, 30.0], egui::Button::new(RichText::new("Cancel").size(14.0)).fill(CARD_BG)).clicked() {
                    then = Then::Close;
                }
            });
        });
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !ui.ctx().wants_keyboard_input() {
            then = Then::Make;
        }
    });
    if modal.should_close() && matches!(then, Then::Stay) {
        then = Then::Close;
    }
    match then {
        Then::Stay => {}
        Then::Make => game.make_terrain(false),
        Then::Blank => game.make_terrain(true),
        Then::Close => game.terrain_open = false,
    }
}

fn presets_section(ui: &mut egui::Ui, game: &mut Game) {
    let setup = game.phase == Phase::Setup;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let te = egui::TextEdit::singleline(&mut game.preset_name)
            .hint_text("Preset name")
            .font(FontId::proportional(14.5))
            .margin(Margin::symmetric(8, 5))
            .desired_width(ui.available_width() - 64.0 - 16.0);
        let resp = ui.add_enabled(setup, te);
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let can = game.can_save_preset();
        let b = egui::Button::new(RichText::new("Save").size(14.5).family(semi()).color(Color32::WHITE))
            .fill(if can { ACCENT.linear_multiply(0.55) } else { CARD_BG });
        let clicked = ui.add_enabled(can, b).on_hover_text("Save every troop and defense on the map").clicked();
        if (clicked || enter) && can {
            game.save_preset();
        }
    });
    if !setup {
        ui.label(RichText::new("Reset the battle to save its starting layout.").size(12.5).color(TEXT_DIM));
    }
    if game.presets.is_empty() {
        ui.label(RichText::new("No saved presets yet.").size(12.5).color(TEXT_DIM));
        return;
    }
    ui.add_space(2.0);
    let names = game.presets.clone();
    for name in names {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let confirming = game.pending_delete.as_deref() == Some(name.as_str());
            let del_w = if confirming { 70.0 } else { 28.0 };
            let load = egui::Button::new(RichText::new(&name).size(14.5).color(TEXT)).fill(CARD_BG);
            if ui
                .add_sized([ui.available_width() - del_w - 4.0, 28.0], load)
                .on_hover_text("Load this layout (replaces the current map)")
                .clicked()
            {
                game.pending_delete = None;
                game.load_preset(&name);
            }
            let resp = if confirming {
                let del = egui::Button::new(RichText::new("Delete?").size(14.0).color(Color32::WHITE))
                    .fill(Color32::from_rgb(170, 50, 40));
                ui.add_sized([del_w, 28.0], del)
            } else {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(del_w, 28.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, 4.0, if resp.hovered() { CARD_HOVER } else { CARD_BG });
                let c = rect.center();
                let k = 4.5;
                let col = if resp.hovered() { Color32::from_rgb(235, 100, 90) } else { TEXT_DIM };
                let st = Stroke::new(1.6_f32, col);
                p.line_segment([c + Vec2::new(-k, -k), c + Vec2::new(k, k)], st);
                p.line_segment([c + Vec2::new(-k, k), c + Vec2::new(k, -k)], st);
                resp
            };
            if resp.on_hover_text("Delete preset").clicked() {
                if confirming {
                    game.delete_preset(&name);
                } else {
                    game.pending_delete = Some(name.clone());
                }
            }
        });
    }
}

fn army_panel(ctx: &egui::Context, game: &mut Game) {
    egui::SidePanel::right("armies").resizable(false).exact_width(RIGHT_W).frame(panel_frame()).show(ctx, |ui| {
        let w = &game.world;
        let teams: Vec<usize> = (0..MAX_TEAMS).filter(|&t| w.team_total(t) > 0 || w.losses[t] > 0).collect();
        section(ui, "ARMIES");
        if teams.is_empty() {
            ui.label(RichText::new("No troops on the field yet.").size(13.5).color(TEXT_DIM));
            return;
        }

        // Relative strength bar.
        let total: u32 = teams.iter().map(|&t| w.team_total(t)).sum();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 3.0, Color32::from_rgb(30, 32, 38));
        if total > 0 {
            let mut x = rect.left();
            for &t in &teams {
                let f = w.team_total(t) as f32 / total as f32;
                let r = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(rect.width() * f, rect.height()));
                p.rect_filled(r, 0.0, team_color32(t));
                x += rect.width() * f;
            }
        }
        ui.add_space(8.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for &t in &teams {
                let alive = w.team_total(t);
                let tc = team_color32(t);
                let dim = alive == 0;
                egui::Frame::default()
                    .fill(CARD_BG)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 18.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 5.0, if dim { tc.linear_multiply(0.35) } else { tc });
                            ui.label(
                                RichText::new(TEAM_NAMES[t].to_uppercase())
                                    .size(16.0)
                                    .family(bold())
                                    .color(if dim { tc.linear_multiply(0.45) } else { tc }),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(fmt_num(alive as usize))
                                        .size(16.0)
                                        .family(bold())
                                        .color(if dim { TEXT_DIM } else { Color32::WHITE }),
                                );
                            });
                        });
                        ui.add_space(2.0);
                        for kind in Kind::ALL.iter() {
                            let n = w.counts[t][*kind as usize];
                            if n == 0 {
                                continue;
                            }
                            let c = TEXT;
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                ui.label(RichText::new(kind.name()).size(13.5).color(c));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new(fmt_num(n as usize)).size(13.5).color(c));
                                });
                            });
                        }
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            ui.label(RichText::new("Kills").size(13.5).family(semi()).color(ACCENT));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(fmt_num(w.kills[t] as usize)).size(13.5).family(semi()).color(ACCENT));
                            });
                        });
                    });
                ui.add_space(6.0);
            }
        });
    });
}

fn overlays(ctx: &egui::Context, game: &mut Game) {
    let ppp = ctx.pixels_per_point();
    let to_pt = |px: glam::Vec2| Pos2::new(px.x / ppp, px.y / ppp);
    let painter = ctx.layer_painter(egui::LayerId::background());
    let team_c = team_color32(game.team as usize);
    let zoom_pt = game.cam.zoom / ppp;

    if game.show_intel {
        intel_overlay(&painter.with_clip_rect(ctx.available_rect()), game, &to_pt);
    }

    if game.tool == Tool::Edit {
        // What's picked, ringed.
        let (lo, hi) = (game.cam.screen_to_world(glam::Vec2::ZERO), game.cam.screen_to_world(game.cam.viewport));
        let ring = Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(240, 242, 248, 200));
        for u in game.world.selection().filter(|u| u.pos.cmpge(lo - 4.0).all() && u.pos.cmple(hi + 4.0).all()).take(20_000) {
            let r = (u.kind.stats().radius * zoom_pt + 2.5).max(4.0);
            painter.circle_stroke(to_pt(game.cam.world_to_screen(u.pos)), r, ring);
        }
        for &m in &game.world.selected_mines {
            painter.circle_stroke(to_pt(game.cam.world_to_screen(m)), (0.45 * zoom_pt + 2.5).max(4.0), ring);
        }
    }
    if !game.pointer_over_ui || game.drag.is_some() {
        let mw = game.mouse_world;
        let mp = to_pt(game.cam.world_to_screen(mw));
        match game.tool {
            Tool::Troop(kind) if kind.is_building() => {
                painter.circle_stroke(mp, (kind.stats().radius * zoom_pt).max(4.0), Stroke::new(1.5_f32, team_c));
            }
            Tool::Troop(kind) => match game.place_mode {
                PlaceMode::Box | PlaceMode::Formation => {
                    if let Some(d) = game.drag {
                        let a = to_pt(game.cam.world_to_screen(d.start));
                        let r = Rect::from_two_pos(a, mp);
                        painter.rect_filled(r, 2.0, team_c.linear_multiply(0.12));
                        painter.rect_stroke(r, 2.0, Stroke::new(1.5_f32, team_c), egui::StrokeKind::Inside);
                        let n = game.formation_preview().map_or(1, |pv| scenarios::preview_count(&pv));
                        let label = format!("{} {}", fmt_num(n), kind.name());
                        painter.text(r.center_top() - Vec2::new(0.0, 6.0), Align2::CENTER_BOTTOM, label, FontId::new(16.0, semi()), Color32::WHITE);
                    } else {
                        painter.circle_stroke(mp, (kind.stats().radius * zoom_pt).max(3.0), Stroke::new(1.5_f32, team_c));
                    }
                }
                PlaceMode::Brush => {
                    painter.circle_stroke(mp, game.brush_radius * zoom_pt, Stroke::new(1.5_f32, team_c));
                }
                PlaceMode::Single => {
                    painter.circle_stroke(mp, (kind.stats().radius * zoom_pt).max(3.0), Stroke::new(1.5_f32, team_c));
                }
            },
            Tool::Defense(_) => {
                let r = game.wall_radius * zoom_pt;
                let col = Color32::from_rgba_unmultiplied(220, 220, 225, 90);
                if let (true, Some(d)) = (game.wall_line, game.drag) {
                    let a = to_pt(game.cam.world_to_screen(d.start));
                    painter.line_segment([a, mp], Stroke::new((r * 2.0).max(2.0), col));
                    let len = d.start.distance(mw);
                    painter.text(mp + Vec2::new(12.0, -12.0), Align2::LEFT_BOTTOM, format!("{:.0} m", len), FontId::new(15.0, semi()), Color32::WHITE);
                }
                painter.circle_stroke(mp, r.max(3.0), Stroke::new(1.5_f32, Color32::from_rgb(220, 220, 225)));
            }
            // Placed on the press: nothing to preview until it's released.
            Tool::Fort if game.drag.is_some() => {}
            Tool::Fort => {
                for (a, b, t) in game.fort.outline(mw, game.fort_gate, game.world.walls.w) {
                    let r = Rect::from_min_max(to_pt(game.cam.world_to_screen(a)), to_pt(game.cam.world_to_screen(b)));
                    let col = match t {
                        Tile::Wall => Color32::from_rgba_unmultiplied(225, 225, 230, 130),
                        Tile::Wire => Color32::from_rgba_unmultiplied(225, 225, 230, 25),
                        _ => Color32::from_rgba_unmultiplied(225, 225, 230, 75),
                    };
                    painter.rect_filled(r, 0.0, col);
                }
            }
            Tool::Erase | Tool::Edit => {
                let red = if game.tool == Tool::Edit { Color32::from_rgb(225, 228, 235) } else { Color32::from_rgb(235, 90, 80) };
                if let Some((a, _)) = game.erase_preview() {
                    let a = to_pt(game.cam.world_to_screen(a));
                    let r = Rect::from_two_pos(a, mp);
                    painter.rect_filled(r, 2.0, red.linear_multiply(0.14));
                    painter.rect_stroke(r, 2.0, Stroke::new(1.5_f32, red), egui::StrokeKind::Inside);
                } else {
                    // Crosshair cursor.
                    let k = 7.0;
                    painter.line_segment([mp - Vec2::new(k, 0.0), mp + Vec2::new(k, 0.0)], Stroke::new(1.5_f32, red));
                    painter.line_segment([mp - Vec2::new(0.0, k), mp + Vec2::new(0.0, k)], Stroke::new(1.5_f32, red));
                }
            }
            Tool::Duplicate => {
                // Ring whoever a click would copy.
                if let Some(u) = game.unit_near(mw).map(|i| game.world.units[i]) {
                    let r = (u.kind.stats().radius * zoom_pt + 2.5).max(4.0);
                    painter.circle_stroke(to_pt(game.cam.world_to_screen(u.pos)), r, Stroke::new(1.5_f32, Color32::from_rgb(225, 228, 235)));
                }
            }
            Tool::Mine => {
                let from = game.drag.map_or(mw, |d| d.start);
                let row = crate::game::mine_row(from, mw);
                let r = (0.45 * zoom_pt).max(3.0);
                for q in &row {
                    painter.circle_stroke(to_pt(game.cam.world_to_screen(*q)), r, Stroke::new(1.5_f32, team_c));
                }
                if row.len() > 1 {
                    painter.text(mp + Vec2::new(12.0, -12.0), Align2::LEFT_BOTTOM, format!("{} mines", row.len()), FontId::new(15.0, semi()), Color32::WHITE);
                }
            }
            Tool::None => {}
        }
    }

    // Labels on the map itself stay clear of the side panels.
    let map_painter = painter.with_clip_rect(ctx.available_rect());
    // Barracks: what each one trains, once zoomed in enough to read it.
    if zoom_pt > 2.5 {
        let w = &game.world;
        let labelled = w.barracks_indices().iter().chain(w.carrier_indices()).filter_map(|&b| w.units.get(b as usize));
        for u in labelled {
            let carrier = u.kind == Kind::Carrier;
            if !matches!(u.kind, Kind::Barracks | Kind::Carrier) || carrier && game.phase != Phase::Setup {
                continue;
            }
            let top = to_pt(game.cam.world_to_screen(u.pos - glam::Vec2::new(0.0, u.kind.stats().radius * 1.15)));
            let (text, col) = match Kind::from_u8(u.garrison) {
                Some(k) if carrier => (format!("{} {}", fmt_num(u.cap as usize), k.name()), team_color32(u.team as usize)),
                Some(k) => (k.name().to_string(), team_color32(u.team as usize)),
                None => ("Empty".to_string(), TEXT_DIM),
            };
            let galley = map_painter.layout_no_wrap(text, FontId::new(13.0, semi()), Color32::WHITE);
            let r = Rect::from_center_size(top - Vec2::new(0.0, galley.size().y * 0.5 + 4.0), galley.size() + Vec2::new(12.0, 4.0));
            map_painter.rect_filled(r, 4.0, Color32::from_black_alpha(160));
            map_painter.rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), 1.0, col);
            map_painter.galley(r.min + Vec2::new(7.0, 2.0), galley, Color32::WHITE);
        }
    }

    // Follow camera: ring the followed troop.
    if let Some(u) = game.followed() {
        let c = to_pt(game.cam.world_to_screen(u.look(game.world.lag).pos));
        let r = (u.kind.stats().radius * zoom_pt * 1.6).max(7.0);
        let pulse = 0.6 + 0.4 * (game.time * 4.0).sin().abs();
        map_painter.circle_stroke(c, r, Stroke::new(1.5_f32, Color32::WHITE.linear_multiply(pulse)));
    }

    // Centered over the free map area.
    let free = ctx.available_rect();
    let center_off = free.center() - ctx.screen_rect().center();
    let mut bottom = 28.0;
    if game.controlled().is_some() {
        bottom += control_hud(ctx, game, free) + 12.0;
    } else if game.can_take_control() {
        let label = RichText::new("TAKE CONTROL").size(16.0).family(bold()).color(Color32::WHITE);
        let button = egui::Button::new(label).fill(Color32::from_rgb(196, 64, 40)).stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(60)));
        let r = egui::Area::new(egui::Id::new("take_control"))
            .anchor(Align2::CENTER_BOTTOM, [center_off.x, -bottom])
            .fade_in(false)
            .show(ctx, |ui| ui.add_sized([190.0, 42.0], button));
        if r.inner.clicked() {
            game.take_control();
        }
        bottom += 54.0;
    }
    // A carrier being followed: who's inside.
    if let Some(u) = game.followed().filter(|u| u.kind == Kind::Carrier) {
        let inside = game.world.carrier_contents(game.world.follow as usize);
        let total: u32 = inside.iter().map(|e| e.1).sum();
        let text = if total == 0 {
            "Empty".to_string()
        } else {
            let list: Vec<String> = inside.iter().map(|(k, n)| format!("{} {}", fmt_num(*n as usize), k.name())).collect();
            format!("{}/{}  ·  {}", total, crate::sim::world::HOLDS, list.join(", "))
        };
        let stripe = if total == 0 { TEXT_DIM } else { team_color32(u.team as usize) };
        let r = egui::Area::new(egui::Id::new("carrier_load"))
            .anchor(Align2::CENTER_BOTTOM, [center_off.x, -bottom])
            .fade_in(false)
            .show(ctx, |ui| {
                egui::Frame::default().fill(Color32::from_black_alpha(170)).corner_radius(6.0).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (bar, _) = ui.allocate_exact_size(Vec2::new(3.0, 18.0), Sense::hover());
                        ui.painter().rect_filled(bar, 1.0, stripe);
                        ui.label(RichText::new(text).size(14.0).family(semi()).color(Color32::WHITE));
                    });
                })
            });
        bottom += r.response.rect.height() + 8.0;
    }

    // Small, unobtrusive scale bar tucked into the bottom-left corner.
    {
        let target_pt = 48.0;
        let nice = [1.0f32, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];
        let meters = nice.iter().copied().min_by(|a, b| (a * zoom_pt - target_pt).abs().total_cmp(&(b * zoom_pt - target_pt).abs())).unwrap_or(10.0);
        let len = meters * zoom_pt;
        let a = Pos2::new(free.left() + 8.0, free.bottom() - 7.0);
        let b = a + Vec2::new(len, 0.0);
        let line = Stroke::new(1.0_f32, Color32::from_white_alpha(130));
        painter.line_segment([a, b], line);
        painter.line_segment([a, a - Vec2::new(0.0, 4.0)], line);
        painter.line_segment([b, b - Vec2::new(0.0, 4.0)], line);
        painter.text(b + Vec2::new(4.0, 1.0), Align2::LEFT_BOTTOM, format!("{} m", meters as i32), FontId::proportional(10.5), Color32::from_white_alpha(140));
    }

    if let Some((msg, t)) = &game.toast {
        let a = (*t).min(1.0);
        egui::Area::new(egui::Id::new("toast"))
            .anchor(Align2::CENTER_BOTTOM, [center_off.x, -bottom])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(14, 16, 20, (220.0 * a) as u8))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        // Never wrap: the area remembers last frame's width, which
                        // would otherwise break a longer new message mid-word.
                        ui.add(
                            egui::Label::new(RichText::new(msg).size(16.0).family(semi()).color(TEXT.linear_multiply(a)))
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    });
            });
    }

    if let Some(w) = game.winner {
        egui::Area::new(egui::Id::new("winner"))
            .anchor(Align2::CENTER_TOP, [center_off.x, 90.0])
            .interactable(false)
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(10, 11, 14, 225))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(32, 12))
                    .stroke(Stroke::new(1.5_f32, w.map(|t| team_color32(t as usize)).unwrap_or(TEXT_DIM)))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| match w {
                            Some(t) => {
                                ui.label(
                                    RichText::new(format!("{} TEAM WINS", TEAM_NAMES[t as usize].to_uppercase()))
                                        .size(34.0)
                                        .family(bold())
                                        .color(team_color32(t as usize)),
                                );
                            }
                            None => {
                                ui.label(RichText::new("MUTUAL ANNIHILATION").size(34.0).family(bold()).color(TEXT));
                            }
                        });
                    });
            });
    }
}

/// The key for each of a troop's buttons.
/// What the side being placed knows: the enemy where it has seen them,
/// fading where it saw them last (red), the walls, sandbags and wire it
/// hasn't seen (washed out), and where its flanking group is going.
fn intel_overlay(painter: &egui::Painter, game: &Game, to_pt: &dyn Fn(glam::Vec2) -> Pos2) {
    use crate::sim::{CELL, NAV_W};
    let w = &game.world;
    let t = game.team as usize;
    let bit = 1u8 << t;
    let (lo, hi) = (game.cam.screen_to_world(glam::Vec2::ZERO), game.cam.screen_to_world(game.cam.viewport));
    let rect = |a: glam::Vec2, b: glam::Vec2| Rect::from_min_max(to_pt(game.cam.world_to_screen(a)), to_pt(game.cam.world_to_screen(b)));
    let b = &w.brain;
    let cw = b.cw;
    let cells = cw * cw;
    if cw > 0 && b.picture.len() >= cells * MAX_TEAMS && b.sight().len() >= cells && b.fire_map().len() >= cells {
        let k = crate::sim::flow::COARSE as f32 * CELL;
        let span = |a: f32, b: f32| ((a / k).floor().max(0.0) as usize, ((b / k).ceil().max(0.0) as usize).min(cw));
        let ((x0, x1), (y0, y1)) = (span(lo.x, hi.x), span(lo.y, hi.y));
        let cell = |x: usize, y: usize| glam::Vec2::new(x as f32, y as f32) * k;
        // What it can't see from anywhere, darkened; where it knows the
        // enemy's fire reaches, tinted red and edged. In runs along each row.
        let fog = Color32::from_rgba_unmultiplied(4, 6, 12, 125);
        let fire = Color32::from_rgba_unmultiplied(235, 50, 35, 20);
        let edge = Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(240, 70, 50, 150));
        let hot = |x: usize, y: usize| b.fire_map()[y * cw + x] & bit != 0;
        for y in y0..y1 {
            for x in x0..x1 {
                if !hot(x, y) {
                    continue;
                }
                let (a, z) = (cell(x, y), cell(x + 1, y + 1));
                let line = |p: glam::Vec2, q: glam::Vec2| painter.line_segment([to_pt(game.cam.world_to_screen(p)), to_pt(game.cam.world_to_screen(q))], edge);
                if x == 0 || !hot(x - 1, y) {
                    line(a, glam::Vec2::new(a.x, z.y));
                }
                if x + 1 == cw || !hot(x + 1, y) {
                    line(glam::Vec2::new(z.x, a.y), z);
                }
                if y == 0 || !hot(x, y - 1) {
                    line(a, glam::Vec2::new(z.x, a.y));
                }
                if y + 1 == cw || !hot(x, y + 1) {
                    line(glam::Vec2::new(a.x, z.y), z);
                }
            }
        }
        for y in y0..y1 {
            for (map, color, unseen) in [(b.sight(), fog, true), (b.fire_map(), fire, false)] {
                let mut from = None;
                for x in x0..=x1 {
                    let on = x < x1 && (map[y * cw + x] & bit != 0) != unseen;
                    match (on, from) {
                        (true, None) => from = Some(x),
                        (false, Some(f)) => {
                            painter.rect_filled(rect(cell(f, y), cell(x, y + 1)), 0.0, color);
                            from = None;
                        }
                        _ => {}
                    }
                }
            }
        }
        // The enemy it knows of: filled where it sees them now, outlined where
        // it saw them last, fading.
        for y in y0..y1 {
            for x in x0..x1 {
                let s = b.picture[t * cells + y * cw + x];
                if s <= 0.0 {
                    continue;
                }
                let a = ((s / 6.0).min(1.0) * 170.0) as u8 + 60;
                let r = rect(cell(x, y), cell(x + 1, y + 1)).shrink(1.0);
                if b.sight()[y * cw + x] & bit != 0 {
                    painter.rect_filled(r, 2.0, Color32::from_rgba_unmultiplied(255, 190, 50, a / 3));
                }
                painter.rect_stroke(r, 2.0, Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(255, 200, 70, a)), egui::StrokeKind::Inside);
            }
        }
    }
    // Walls and such it hasn't seen, in blocks big enough to see at this zoom.
    let n = w.walls.w;
    if w.beliefs.seen.len() == w.walls.tile.len() && n > 0 {
        let step = ((2.0 / (game.cam.zoom * CELL)).ceil() as usize).clamp(1, NAV_W);
        let span = |a: f32, b: f32| ((a / CELL).floor().max(0.0) as usize, ((b / CELL).ceil().max(0.0) as usize).min(n));
        let ((x0, x1), (y0, y1)) = (span(lo.x, hi.x), span(lo.y, hi.y));
        // Washed out, as if in fog.
        let dim = Color32::from_rgba_unmultiplied(214, 222, 236, 175);
        let mut drawn = std::collections::HashSet::new();
        for &k in w.beliefs.unseen(t) {
            let i = k as usize;
            let (x, y) = (i % n, i / n);
            if x < x0 || x >= x1 || y < y0 || y >= y1 || w.walls.tile[i] == 0 || w.beliefs.tile(&w.walls, i, bit) != 0 {
                continue;
            }
            let (bx, by) = (x / step * step, y / step * step);
            if drawn.insert((bx, by)) {
                let p = glam::Vec2::new(bx as f32, by as f32) * CELL;
                painter.rect_filled(rect(p, p + step as f32 * CELL), 0.0, dim);
            }
        }
    }
    // Where its flanking group goes.
    let cmd = &b.command[t];
    let c = team_color32(t);
    if let Some(f) = cmd.flank {
        painter.circle_stroke(to_pt(game.cam.world_to_screen(f)), 9.0, Stroke::new(2.0_f32, c));
        painter.circle_filled(to_pt(game.cam.world_to_screen(f)), 3.0, c);
    }
    // Whose view this is, and what its commander is doing.
    let mut says = vec![format!("{}'S VIEW", TEAM_NAMES[t].to_uppercase())];
    let doing = [
        (cmd.fire > 0.0, "UNDER FIRE"),
        (cmd.siege, "SIEGE"),
        (cmd.regroup, "REGROUPING"),
        (cmd.gathering() && !cmd.regroup, "GATHERING"),
        (cmd.reserve, "RESERVE HELD BACK"),
        (cmd.flank.is_some(), "FLANKING"),
    ];
    says.extend(doing.iter().filter(|d| d.0).map(|d| d.1.to_string()));
    let text = says.join("   ·   ");
    let top = painter.clip_rect().center_top() + Vec2::new(0.0, 24.0);
    let galley = painter.layout_no_wrap(text, FontId::new(14.0, semi()), c);
    let r = Rect::from_center_size(top, galley.size() + Vec2::new(22.0, 10.0));
    painter.rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(12, 14, 20, 215));
    painter.rect_stroke(r, 6.0, Stroke::new(1.0_f32, c.linear_multiply(0.7)), egui::StrokeKind::Inside);
    painter.galley(r.center() - galley.size() * 0.5, galley, c);
}

fn key_name(b: Button) -> &'static str {
    match b {
        Button::Fire => "SPACE",
        Button::Alt => "E",
        Button::Q => "Q",
        Button::F => "F",
    }
}

/// While controlling a troop: its state and abilities along the bottom, and the
/// sights. Returns how high the panel is.
fn control_hud(ctx: &egui::Context, game: &mut Game, free: Rect) -> f32 {
    let Some(u) = game.controlled().copied() else { return 0.0 };
    let s = u.kind.stats();
    sights(ctx, game, &u, free);

    // Painted, not a widget: clicks here still belong to the map.
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new("control_hud")));
    let text = |t: &str, size: f32, family: FontFamily| p.layout_no_wrap(t.to_owned(), FontId::new(size, family), Color32::WHITE);
    let chips: Vec<_> = pilot::abilities(u.kind)
        .iter()
        .map(|&(b, name)| (b, text(key_name(b), 12.0, bold()), text(name, 14.0, semi())))
        .collect();
    let (pad, gap, inset) = (12.0, 8.0, 8.0);
    let chip_w = |key: &egui::Galley, name: &egui::Galley| inset * 2.0 + (key.size().x + 10.0).max(22.0) + 7.0 + name.size().x;
    let row: f32 = chips.iter().map(|(_, k, n)| chip_w(k, n) + gap).sum::<f32>() - gap;
    let name = text(&u.kind.name().to_uppercase(), 16.0, bold());
    let n = game.world.score.kills as usize;
    let kills = text(&format!("{} {}", fmt_num(n), if n == 1 { "KILL" } else { "KILLS" }), 14.0, bold());
    let w = row.max(name.size().x + kills.size().x + 130.0).max(300.0) + pad * 2.0;
    let h = 96.0;
    let panel = Rect::from_min_size(Pos2::new(free.center().x - w * 0.5, free.bottom() - 28.0 - h), Vec2::new(w, h));
    p.rect_filled(panel, 9.0, PANEL_BG.to_opaque());
    let team = team_color32(u.team as usize);
    p.rect_stroke(panel, 9.0, Stroke::new(1.0_f32, team.linear_multiply(0.6)), egui::StrokeKind::Inside);

    let y = panel.top() + 9.0;
    let checkbox = Pos2::new(panel.left() + pad + name.size().x + 14.0, panel.top() + 8.0);
    p.galley_with_override_text_color(Pos2::new(panel.left() + pad, y), name, team);
    p.galley_with_override_text_color(Pos2::new(panel.right() - pad - kills.size().x, y + 1.0), kills, ACCENT);

    // Health.
    let bar = Rect::from_min_size(Pos2::new(panel.left() + pad, panel.top() + 34.0), Vec2::new(w - pad * 2.0, 14.0));
    let k = (u.hp / s.hp).clamp(0.0, 1.0);
    p.rect_filled(bar, 4.0, Color32::from_rgb(40, 22, 22));
    let full = egui::lerp(egui::Rgba::from(Color32::from_rgb(205, 52, 40))..=egui::Rgba::from(Color32::from_rgb(72, 170, 82)), (k * 1.4 - 0.2).clamp(0.0, 1.0));
    let full = if game.world.immortal { Color32::from_rgb(206, 158, 44) } else { full.into() };
    p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * k, bar.height())), 4.0, full);
    let hp = format!("{} / {}", fmt_num(u.hp.ceil().max(0.0) as usize), fmt_num(s.hp as usize));
    p.text(bar.center(), Align2::CENTER_CENTER, hp, FontId::new(11.5, bold()), Color32::WHITE);

    // Abilities, each filling up as it recharges.
    let mut x = panel.center().x - row * 0.5;
    for (b, key, name) in chips {
        let r = Rect::from_min_size(Pos2::new(x, panel.top() + 56.0), Vec2::new(chip_w(&key, &name), 30.0));
        let ready = pilot::charge(&u, b);
        let on = b == Button::Alt && game.scoped() || b == Button::F && game.flashtime();
        p.rect_filled(r, 6.0, CARD_BG);
        if ready < 1.0 {
            p.rect_filled(Rect::from_min_size(r.min, Vec2::new(r.width() * ready, r.height())), 6.0, Color32::from_rgb(52, 58, 70));
        }
        let edge = if on { ACCENT } else if ready >= 1.0 { Color32::from_rgb(86, 94, 110) } else { BORDER };
        p.rect_stroke(r, 6.0, Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
        let cap = Rect::from_min_size(r.min + Vec2::new(inset, 6.0), Vec2::new((key.size().x + 10.0).max(22.0), 18.0));
        let bright = ready >= 1.0;
        p.rect_filled(cap, 4.0, if bright { Color32::from_rgb(222, 226, 232) } else { Color32::from_rgb(92, 98, 110) });
        p.galley_with_override_text_color(cap.center() - key.size() * 0.5, key, Color32::from_rgb(16, 18, 22));
        let at = Pos2::new(cap.right() + 7.0, r.center().y - name.size().y * 0.5);
        p.galley_with_override_text_color(at, name, if bright { TEXT } else { TEXT_DIM });
        x += r.width() + gap;
    }

    egui::Area::new(egui::Id::new("immortal"))
        .order(egui::Order::Foreground)
        .fixed_pos(checkbox)
        .fade_in(false)
        .show(ctx, |ui| {
            visible_checkboxes(ui);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().interact_size.y = 20.0;
            ui.checkbox(&mut game.world.immortal, RichText::new("Immortal").size(13.5).family(semi())).on_hover_text("I");
        });

    let release = egui::Button::new(RichText::new("RELEASE").size(12.5).family(bold()).color(TEXT)).fill(PANEL_BG.to_opaque()).stroke(Stroke::new(1.0_f32, BORDER));
    let clicked = egui::Area::new(egui::Id::new("release_control"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(panel.right() + 8.0, panel.bottom() - 30.0))
        .constrain_to(free)
        .fade_in(false)
        .show(ctx, |ui| ui.add_sized([78.0, 30.0], release).on_hover_text("Esc").clicked())
        .inner;
    if clicked {
        game.let_go();
    }
    h
}

/// Crosshair, how far the weapon reaches, and who it's locked on to.
fn sights(ctx: &egui::Context, game: &Game, u: &crate::sim::world::Unit, free: Rect) {
    let ppp = ctx.pixels_per_point();
    let to_pt = |px: glam::Vec2| Pos2::new(px.x / ppp, px.y / ppp);
    let zoom = game.cam.zoom / ppp;
    let p = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(free);
    let world = &game.world;
    let own = to_pt(game.cam.world_to_screen(u.look(world.lag).pos));
    // Which one it is, in a crowd.
    let top = own - Vec2::new(0.0, (u.kind.stats().radius * zoom * 1.6).max(7.0) + 5.0);
    arrow_head(&p, top + Vec2::new(0.0, 1.5), Vec2::Y, 13.0, Color32::from_black_alpha(170));
    arrow_head(&p, top, Vec2::Y, 10.0, Color32::WHITE);

    if let Some((near, far)) = pilot::reach(u.kind) {
        let c = own;
        for r in [near, far] {
            if r > 0.0 {
                p.circle_stroke(c, r * zoom, Stroke::new(1.0_f32, Color32::from_white_alpha(34)));
            }
        }
    }
    // The edges darken as time slows down.
    if game.slowed() > 0.0 {
        let (dark, clear) = (Color32::from_rgba_unmultiplied(6, 8, 26, (game.slowed() * 190.0) as u8), Color32::TRANSPARENT);
        let inner = free.shrink2(free.size() * 0.22);
        let mut mesh = egui::Mesh::default();
        for (r, col) in [(free, dark), (inner, clear)] {
            for c in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
                mesh.colored_vertex(c, col);
            }
        }
        for k in 0..4 {
            let next = (k + 1) % 4;
            mesh.add_triangle(k, next, 4 + k);
            mesh.add_triangle(next, 4 + next, 4 + k);
        }
        p.add(mesh);
    }
    let red = Color32::from_rgb(255, 84, 60);
    if let Some(t) = world.units.get(u.target as usize) {
        let c = to_pt(game.cam.world_to_screen(t.look(world.lag).pos));
        let r = (t.kind.stats().radius * zoom * 1.7).max(8.0);
        for k in 0..4 {
            let a = (k as f32 + 0.5) * std::f32::consts::FRAC_PI_2;
            arc(&p, c, r, a - 0.4, a + 0.4, red);
        }
    }

    if game.pointer_over_ui || game.tool != Tool::None || game.phase != Phase::Running {
        return;
    }
    ctx.set_cursor_icon(egui::CursorIcon::None);
    let c = to_pt(game.mouse_px);
    let ready = pilot::charge(u, Button::Fire);
    let tick = |d: Vec2, a: f32, b: f32, col: Color32| {
        p.line_segment([c + d * (a - 1.0), c + d * (b + 1.0)], Stroke::new(3.5_f32, Color32::from_black_alpha(150)));
        p.line_segment([c + d * a, c + d * b], Stroke::new(1.5_f32, col));
    };
    let col = if u.target != crate::sim::NONE { red } else { Color32::WHITE };
    for d in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
        tick(d, 5.0, 11.0, col);
    }
    p.circle_filled(c, 2.0, Color32::from_black_alpha(150));
    p.circle_filled(c, 1.2, col);
    // Not for what's ready again in the blink of an eye.
    if ready < 1.0 && u.kind.stats().cooldown > 0.3 {
        let top = -std::f32::consts::FRAC_PI_2;
        p.circle_stroke(c, 17.0, Stroke::new(3.0_f32, Color32::from_black_alpha(90)));
        arc(&p, c, 17.0, top, top + std::f32::consts::TAU * ready, Color32::WHITE);
    }
    if let Some((at, killed)) = world.score.hit {
        let age = world.clock - at;
        if age < if killed { 0.35 } else { 0.15 } {
            for d in [Vec2::new(0.7, 0.7), Vec2::new(-0.7, 0.7), Vec2::new(0.7, -0.7), Vec2::new(-0.7, -0.7)] {
                tick(d, 8.0, if killed { 18.0 } else { 14.0 }, if killed { red } else { Color32::WHITE });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton};

    #[test]
    fn side_panels_close_and_open() {
        for w in [900.0f32, 1600.0] {
            let ctx = egui::Context::default();
            setup_style(&ctx);
            let mut g = Game::new(glam::Vec2::new(w, 800.0));
            let mut time = 0.0;
            let mut frame = |g: &mut Game, events: Vec<egui::Event>| {
                time += 0.02;
                let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 800.0)));
                let _ = ctx.run(egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() }, |c| draw(c, g));
            };
            let mut click = |g: &mut Game, x: f32, y: f32| {
                let pos = Pos2::new(x, y);
                frame(g, vec![]);
                frame(g, vec![egui::Event::PointerMoved(pos)]);
                for pressed in [true, false] {
                    let button = egui::PointerButton::Primary;
                    frame(g, vec![egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }]);
                }
                (g.show_left, g.show_right)
            };
            // The buttons in the top bar.
            assert_eq!(click(&mut g, 28.0, 23.0), (false, true));
            assert_eq!(click(&mut g, w - 50.0, 23.0), (false, false));
            assert_eq!(click(&mut g, 28.0, 23.0), (true, false));
            assert_eq!(click(&mut g, w - 50.0, 23.0), (true, true));
        }
    }

    fn frame(ctx: &egui::Context, g: &mut Game, events: Vec<Event>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))), events, ..Default::default() };
        let _ = ctx.run(input, |ctx| draw(ctx, g));
    }

    fn click_at(ctx: &egui::Context, g: &mut Game, at: Pos2) {
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for e in [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![], vec![]] {
            frame(ctx, g, e);
        }
    }

    fn key(key: egui::Key) -> Vec<Event> {
        vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]
    }

    fn set_up(tool: Tool) -> (egui::Context, Game) {
        let ctx = egui::Context::default();
        setup_style(&ctx);
        let mut g = Game::new(glam::Vec2::new(1400.0, 900.0));
        g.tool = tool;
        (0..3).for_each(|_| frame(&ctx, &mut g, vec![]));
        (ctx, g)
    }

    #[test]
    fn click_spawn_time_or_limit_and_type_a_number() {
        let (ctx, mut g) = set_up(Tool::Troop(Kind::Barracks));
        let at = |label: &str| ctx.read_response(egui::Id::new(("text box", label))).unwrap().rect.center();
        let (every, limit) = (at("Spawn every"), at("Limit"));

        click_at(&ctx, &mut g, every);
        assert!(ctx.wants_keyboard_input(), "hotkeys stay out of it");
        for c in ["2", "5", "0", ".", "5"] {
            frame(&ctx, &mut g, vec![Event::Text(c.into())]);
        }
        assert_eq!(g.barracks_every, 250.5);
        click_at(&ctx, &mut g, limit);
        frame(&ctx, &mut g, vec![Event::Text("1000000".into())]);
        assert_eq!((g.barracks_every, g.barracks_cap), (250.5, 1_000_000));
        // Nonsense changes nothing.
        click_at(&ctx, &mut g, every);
        frame(&ctx, &mut g, vec![Event::Text("abc".into())]);
        assert_eq!(g.barracks_every, 250.5);
        // Emptied: no limit. Enter lets go of the keyboard, and so does
        // clicking somewhere else.
        click_at(&ctx, &mut g, limit);
        frame(&ctx, &mut g, key(egui::Key::Backspace));
        assert_eq!(g.barracks_cap, crate::sim::NONE);
        frame(&ctx, &mut g, key(egui::Key::Enter));
        frame(&ctx, &mut g, vec![]);
        assert!(!ctx.wants_keyboard_input());
        click_at(&ctx, &mut g, every);
        assert!(ctx.wants_keyboard_input());
        click_at(&ctx, &mut g, Pos2::new(700.0, 600.0));
        assert!(!ctx.wants_keyboard_input());
    }

    #[test]
    fn take_control_and_release_with_the_buttons() {
        let (ctx, mut g) = set_up(Tool::None);
        g.fit_frames = 0;
        let at = glam::Vec2::splat(500.0);
        g.world.spawn(Kind::Sniper, 0, at, glam::Vec2::X);
        g.world.spawn(Kind::Barracks, 1, glam::Vec2::splat(900.0), glam::Vec2::X);
        g.cam.center = at;
        g.world.recount();
        // Below the middle of the map area, where the button will be.
        let spot = Pos2::new((g.cam.free_min.x + g.cam.free_max.x) * 0.5, 900.0 - 49.0);
        click_at(&ctx, &mut g, spot);
        assert!(g.world.hands.is_none(), "not without following anyone");
        g.world.follow = 0;
        (0..3).for_each(|_| frame(&ctx, &mut g, vec![]));
        click_at(&ctx, &mut g, spot);
        assert!(g.controlled().is_some() && g.phase == Phase::Running);
        // The panel in its place doesn't get in the way of shooting.
        frame(&ctx, &mut g, vec![Event::PointerMoved(spot)]);
        frame(&ctx, &mut g, vec![]);
        assert!(!ctx.is_pointer_over_area());
        // The checkbox.
        let r = ctx.memory(|m| m.area_rect(egui::Id::new("immortal"))).unwrap();
        for on in [true, false, true] {
            click_at(&ctx, &mut g, r.center());
            assert_eq!(g.world.immortal, on);
        }
        // Every kind's panel fits between the side panels.
        for kind in Kind::ALL.into_iter().filter(|k| pilot::can_control(*k)) {
            g.world.units[0].kind = kind;
            (0..3).for_each(|_| frame(&ctx, &mut g, vec![]));
            let r = ctx.memory(|m| m.area_rect(egui::Id::new("release_control"))).unwrap();
            assert!(r.right() <= g.cam.free_max.x, "{kind:?}: {r}");
        }
        let r = ctx.memory(|m| m.area_rect(egui::Id::new("release_control"))).unwrap();
        click_at(&ctx, &mut g, r.center());
        assert!(g.controlled().is_none() && g.followed().is_some() && !g.world.immortal);
    }

    #[test]
    fn slider_numbers_can_be_typed_and_buttons_never_take_the_keyboard() {
        let (ctx, mut g) = set_up(Tool::Troop(Kind::Infantry));
        let mut typed = false;
        let left = 262.0;
        for y in (60..180).step_by(6) {
            for x in (0..24).map(|k| left + 10.0 + k as f32 * 10.0) {
                let (mode, tool) = (g.place_mode, g.tool);
                click_at(&ctx, &mut g, Pos2::new(x, y as f32));
                if ctx.wants_keyboard_input() {
                    g.spacing = 1.0;
                    frame(&ctx, &mut g, vec![Event::Text("7".into())]);
                    frame(&ctx, &mut g, key(egui::Key::Enter));
                    frame(&ctx, &mut g, vec![]);
                    assert!(!ctx.wants_keyboard_input());
                    typed |= g.spacing == 7.0;
                }
                (g.place_mode, g.tool) = (mode, tool);
            }
        }
        assert!(typed, "no number box took what was typed");
    }
}
