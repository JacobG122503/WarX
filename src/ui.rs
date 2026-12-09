//! egui overlay: tool palette (left), battle controls (top), armies (right),
//! placement previews.

use crate::game::{fmt_num, Game, Phase, PlaceMode, Tool};
use crate::scenarios;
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
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.selection.bg_fill = ACCENT.linear_multiply(0.5);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.widgets.inactive.weak_bg_fill = CARD_BG;
    v.widgets.inactive.bg_fill = CARD_BG;
    v.widgets.hovered.weak_bg_fill = CARD_HOVER;
    v.widgets.hovered.bg_fill = CARD_HOVER;
    v.widgets.active.weak_bg_fill = Color32::from_rgb(44, 49, 58);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(6);
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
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

/// Tiny procedural troop icon.
fn paint_kind_icon(p: &egui::Painter, c: Pos2, r: f32, kind: Kind, team: Color32) {
    let gun = Color32::from_rgb(20, 20, 22);
    if kind == Kind::Heavy {
        p.rect_filled(Rect::from_center_size(c + Vec2::new(-r * 0.75, 0.0), Vec2::new(r * 0.6, r * 1.1)), 2.0, Color32::from_rgb(30, 30, 22));
    }
    p.circle_filled(c, r, team);
    p.circle_stroke(c, r, Stroke::new(1.0, team.linear_multiply(0.4)));
    match kind {
        Kind::Infantry => {
            p.line_segment([c + Vec2::new(r * 0.2, r * 0.3), c + Vec2::new(r * 1.7, r * 0.3)], Stroke::new(r * 0.18, gun));
            p.circle_filled(c, r * 0.52, Color32::from_rgb(60, 66, 44));
        }
        Kind::Sniper => {
            p.line_segment([c + Vec2::new(r * 0.2, r * 0.28), c + Vec2::new(r * 2.3, r * 0.28)], Stroke::new(r * 0.12, gun));
            p.rect_filled(Rect::from_center_size(c + Vec2::new(r * 0.6, r * 0.28), Vec2::new(r * 0.45, r * 0.22)), 1.0, gun);
            p.circle_filled(c, r * 0.5, Color32::from_rgb(40, 50, 30));
        }
        Kind::Swordsman => {
            p.line_segment([c + Vec2::new(r * 0.2, r * 0.6), c + Vec2::new(r * 1.7, r * 0.1)], Stroke::new(r * 0.14, Color32::from_rgb(210, 214, 222)));
            p.circle_filled(c + Vec2::new(r * 0.5, -r * 0.5), r * 0.45, Color32::from_rgb(100, 104, 112));
            p.circle_filled(c, r * 0.48, Color32::from_rgb(140, 144, 150));
        }
        Kind::Heavy => {
            p.line_segment([c + Vec2::new(r * 0.1, r * 0.25), c + Vec2::new(r * 1.8, r * 0.25)], Stroke::new(r * 0.3, gun));
            p.circle_filled(c, r * 0.58, Color32::from_rgb(28, 28, 30));
        }
        Kind::Medic => {
            p.circle_filled(c, r * 0.55, Color32::from_rgb(230, 230, 226));
            p.rect_filled(Rect::from_center_size(c, Vec2::new(r * 0.6, r * 0.18)), 0.0, Color32::from_rgb(200, 20, 20));
            p.rect_filled(Rect::from_center_size(c, Vec2::new(r * 0.18, r * 0.6)), 0.0, Color32::from_rgb(200, 20, 20));
        }
    }
}

fn paint_tile_icon(p: &egui::Painter, rect: Rect, t: Option<Tile>) {
    match t {
        Some(Tile::Wall) => {
            p.rect_filled(rect.shrink(2.0).translate(Vec2::new(2.0, 2.0)), 2.0, Color32::from_black_alpha(120));
            p.rect_filled(rect.shrink(2.0), 2.0, Color32::from_rgb(120, 120, 124));
            p.rect_stroke(rect.shrink(2.0), 2.0, Stroke::new(1.0, Color32::from_rgb(70, 70, 74)), egui::StrokeKind::Inside);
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
        Some(Tile::Wire) => {
            let r = rect.shrink(3.0);
            let s = Stroke::new(1.2, Color32::from_rgb(160, 160, 165));
            for i in 0..4 {
                let x = r.left() + i as f32 * r.width() / 3.0;
                p.line_segment([Pos2::new(x - 4.0, r.top()), Pos2::new(x + 4.0, r.bottom())], s);
                p.line_segment([Pos2::new(x + 4.0, r.top()), Pos2::new(x - 4.0, r.bottom())], s);
            }
        }
        _ => {
            let r = rect.shrink(4.0);
            p.circle_stroke(r.center(), r.width() * 0.45, Stroke::new(1.5, Color32::from_rgb(230, 90, 80)));
            p.line_segment(
                [r.left_top() + Vec2::splat(4.0), r.right_bottom() - Vec2::splat(4.0)],
                Stroke::new(1.5, Color32::from_rgb(230, 90, 80)),
            );
        }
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
        p.rect_stroke(rect, 6.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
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

fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    let w = ui.available_width();
    let n = options.len() as f32;
    let bw = (w - (n - 1.0) * 4.0) / n;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (v, label) in options {
            let sel = *value == *v;
            let text = RichText::new(*label).size(14.0).color(if sel { Color32::WHITE } else { TEXT });
            let b = egui::Button::new(text).fill(if sel { ACCENT.linear_multiply(0.35) } else { CARD_BG });
            if ui.add_sized([bw, 26.0], b).clicked() {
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
        p.line_segment([Pos2::new(rect.left() + 9.0, y), Pos2::new(rect.right() - 9.0, y)], Stroke::new(2.0, c));
    }
    resp
}

pub fn draw(ctx: &egui::Context, game: &mut Game) {
    // No text inputs anywhere: never let a clicked button keep keyboard focus,
    // otherwise Space would both "press" it and fire the Start/Pause hotkey.
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    top_bar(ctx, game);
    if game.show_left {
        left_panel(ctx, game);
    }
    if game.show_right {
        army_panel(ctx, game);
    }
    overlays(ctx, game);
    // Free map area between the panels, so "fit" centers the map there.
    let r = ctx.available_rect();
    let ppp = ctx.pixels_per_point();
    game.cam.free_min = glam::Vec2::new(r.min.x * ppp, r.min.y * ppp);
    game.cam.free_max = glam::Vec2::new(r.max.x * ppp, r.max.y * ppp);
    if game.fit_frames > 0 {
        game.cam.fit();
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
                if ui.add_sized([156.0, 30.0], b).on_hover_text("Space").clicked() {
                    game.start_or_toggle();
                }
                let can_reset = game.phase != Phase::Setup;
                if ui
                    .add_enabled(can_reset, egui::Button::new(RichText::new("⟲  Reset").size(15.0)).min_size(Vec2::new(0.0, 30.0)))
                    .on_hover_text("Restore the field to how it was when you pressed Start (R)")
                    .clicked()
                {
                    game.reset();
                }
                if ui
                    .add(egui::Button::new(RichText::new("Clear").size(15.0)).min_size(Vec2::new(0.0, 30.0)))
                    .on_hover_text("Remove everything")
                    .clicked()
                {
                    game.clear();
                }

                ui.add_space(18.0);
                ui.label(RichText::new("SPEED").size(12.5).family(semi()).color(TEXT_DIM));
                ui.spacing_mut().item_spacing.x = 3.0;
                for (s, l) in [(0.25, "¼×"), (0.5, "½×"), (1.0, "1×"), (2.0, "2×"), (4.0, "4×")] {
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
                    let b = egui::Button::new(
                        RichText::new("ARMIES").size(13.5).family(semi()).color(if sel { Color32::WHITE } else { TEXT }),
                    )
                    .fill(if sel { ACCENT.linear_multiply(0.35) } else { CARD_BG });
                    if ui.add_sized([84.0, 28.0], b).on_hover_text("Show / hide the armies bar (J)").clicked() {
                        game.show_right = !game.show_right;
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
                        p.circle_stroke(rect.center(), 12.0, Stroke::new(2.0, Color32::WHITE));
                    } else if resp.hovered() {
                        p.circle_stroke(rect.center(), 11.0, Stroke::new(1.0, Color32::from_gray(150)));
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
                let s = kind.stats();
                let sel = game.tool == Tool::Troop(*kind);
                let sub = if s.melee {
                    format!("HP {}  ·  melee  ·  {:.1} m/s", s.hp as i32, s.speed)
                } else if s.heal > 0.0 {
                    format!("HP {}  ·  heals {}/s  ·  {:.1} m/s", s.hp as i32, s.heal as i32, s.speed)
                } else {
                    format!("HP {}  ·  range {} m  ·  {:.1} m/s", s.hp as i32, s.range as i32, s.speed)
                };
                let k = *kind;
                let resp = tool_card(ui, sel, s.name, &format!("{}", i + 1), &sub, |p, r| {
                    paint_kind_icon(p, r.center() - Vec2::new(3.0, 0.0), 7.5, k, team_c)
                });
                if resp.on_hover_text(s.blurb).clicked() {
                    game.tool = Tool::Troop(*kind);
                }
                ui.add_space(1.0);
            }
            if let Tool::Troop(_) = game.tool {
                ui.add_space(4.0);
                segmented(
                    ui,
                    &mut game.place_mode,
                    &[(PlaceMode::Formation, "Formation"), (PlaceMode::Brush, "Brush"), (PlaceMode::Single, "Single")],
                );
                match game.place_mode {
                    PlaceMode::Formation => {
                        ui.add(egui::Slider::new(&mut game.spacing, 1.0..=5.0).text("spacing").suffix(" m"));
                        ui.label(RichText::new("Drag a rectangle to fill it with troops.").size(12.5).color(TEXT_DIM));
                    }
                    PlaceMode::Brush => {
                        ui.add(egui::Slider::new(&mut game.brush_radius, 1.0..=60.0).text("radius").suffix(" m"));
                        ui.add(egui::Slider::new(&mut game.brush_rate, 1..=400).text("per frame"));
                    }
                    PlaceMode::Single => {
                        ui.label(RichText::new("Click to place one troop.").size(12.5).color(TEXT_DIM));
                    }
                }
            }

            section(ui, "DEFENSES");
            let defs: [(Option<Tile>, &str, &str, &str); 4] = [
                (Some(Tile::Wall), "Wall", "6", "Blocks movement and bullets"),
                (Some(Tile::Sandbag), "Sandbags", "7", "Cover; can be shot over"),
                (Some(Tile::Wire), "Barbed Wire", "8", "Slows troops to a crawl"),
                (None, "Eraser", "X", "Removes troops & defenses"),
            ];
            for (t, name, key, sub) in defs {
                let tool = match t {
                    Some(t) => Tool::Defense(t),
                    None => Tool::Erase,
                };
                let sel = game.tool == tool;
                if tool_card(ui, sel, name, key, sub, |p, r| paint_tile_icon(p, r, t)).clicked() {
                    game.tool = tool;
                }
                ui.add_space(1.0);
            }
            match game.tool {
                Tool::Defense(_) => {
                    ui.add_space(4.0);
                    let mut line = game.wall_line;
                    segmented(ui, &mut line, &[(true, "Line"), (false, "Paint")]);
                    game.wall_line = line;
                    ui.add(egui::Slider::new(&mut game.wall_radius, 1.0..=8.0).text("thickness").suffix(" m"));
                }
                Tool::Erase => {
                    ui.add_space(4.0);
                    ui.add(egui::Slider::new(&mut game.brush_radius, 1.0..=60.0).text("radius").suffix(" m"));
                }
                _ => {}
            }

            section(ui, "CONTROLS");
            for (k, d) in [
                ("Left drag", "place / draw"),
                ("Right / middle drag", "pan"),
                ("Scroll / pinch / + −", "zoom"),
                ("WASD / arrows", "pan"),
                ("Space", "start / pause"),
                ("R", "reset battle"),
                ("F", "fit map"),
                ("H  /  J", "hide menus"),
                ("[  ]", "brush size"),
            ] {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).size(13.0).color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(d).size(13.0).color(TEXT_DIM));
                    });
                });
            }
        });
    });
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
                        for (k, kind) in Kind::ALL.iter().enumerate() {
                            let n = w.counts[t][k];
                            let c = if n > 0 { TEXT } else { TEXT_DIM };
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

    if !game.pointer_over_ui || game.drag.is_some() {
        let mw = game.mouse_world;
        let mp = to_pt(game.cam.world_to_screen(mw));
        match game.tool {
            Tool::Troop(kind) => match game.place_mode {
                PlaceMode::Formation => {
                    if let Some(d) = game.drag {
                        let a = to_pt(game.cam.world_to_screen(d.start));
                        let r = Rect::from_two_pos(a, mp);
                        painter.rect_filled(r, 2.0, team_c.linear_multiply(0.12));
                        painter.rect_stroke(r, 2.0, Stroke::new(1.5, team_c), egui::StrokeKind::Inside);
                        let n = scenarios::rect_count(kind, d.start, mw, game.spacing);
                        let label = format!("{} {}", fmt_num(n), kind.name());
                        painter.text(r.center_top() - Vec2::new(0.0, 6.0), Align2::CENTER_BOTTOM, label, FontId::new(16.0, semi()), Color32::WHITE);
                    } else {
                        painter.circle_stroke(mp, (kind.stats().radius * zoom_pt).max(3.0), Stroke::new(1.5, team_c));
                    }
                }
                PlaceMode::Brush => {
                    painter.circle_stroke(mp, game.brush_radius * zoom_pt, Stroke::new(1.5, team_c));
                }
                PlaceMode::Single => {
                    painter.circle_stroke(mp, (kind.stats().radius * zoom_pt).max(3.0), Stroke::new(1.5, team_c));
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
                painter.circle_stroke(mp, r.max(3.0), Stroke::new(1.5, Color32::from_rgb(220, 220, 225)));
            }
            Tool::Erase => {
                painter.circle_stroke(mp, game.brush_radius * zoom_pt, Stroke::new(1.5, Color32::from_rgb(230, 90, 80)));
            }
        }
    }

    // Centered over the free map area.
    let free = ctx.available_rect();
    let center_off = free.center() - ctx.screen_rect().center();

    if let Some((msg, t)) = &game.toast {
        let a = (*t).min(1.0);
        egui::Area::new(egui::Id::new("toast"))
            .anchor(Align2::CENTER_BOTTOM, [center_off.x, -28.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(14, 16, 20, (220.0 * a) as u8))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.label(RichText::new(msg).size(16.0).family(semi()).color(TEXT.linear_multiply(a)));
                    });
            });
    }

    if game.show_help && game.world.units.is_empty() && game.phase == Phase::Setup {
        egui::Area::new(egui::Id::new("hint"))
            .anchor(Align2::CENTER_CENTER, [center_off.x, center_off.y])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(12, 14, 18, 215))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(26, 18))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("BUILD YOUR BATTLE").size(24.0).family(bold()).color(Color32::WHITE));
                            ui.add_space(6.0);
                            ui.label(RichText::new("Pick a team color and a troop type on the left,").size(15.0).color(TEXT));
                            ui.label(RichText::new("then drag on the map to deploy a formation.").size(15.0).color(TEXT));
                            ui.label(RichText::new("Add walls & defenses, then hit START BATTLE.").size(15.0).color(TEXT));
                        });
                    });
            });
    }

    if let Some(w) = game.winner {
        egui::Area::new(egui::Id::new("winner"))
            .anchor(Align2::CENTER_TOP, [center_off.x, 90.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(Color32::from_rgba_unmultiplied(10, 11, 14, 225))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(36, 16))
                    .stroke(Stroke::new(1.5, w.map(|t| team_color32(t as usize)).unwrap_or(TEXT_DIM)))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| match w {
                            Some(t) => {
                                ui.label(
                                    RichText::new(format!("{} TEAM WINS", TEAM_NAMES[t as usize].to_uppercase()))
                                        .size(34.0)
                                        .family(bold())
                                        .color(team_color32(t as usize)),
                                );
                                ui.label(RichText::new("R to replay  ·  Clear to start over").size(14.0).color(TEXT_DIM));
                            }
                            None => {
                                ui.label(RichText::new("MUTUAL ANNIHILATION").size(34.0).family(bold()).color(TEXT));
                            }
                        });
                    });
            });
    }
}
