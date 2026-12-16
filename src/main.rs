mod audio;
mod camera;
mod game;
mod presets;
mod render;
mod scenarios;
mod sim;
mod ui;

use game::{Game, Held, Phase, PlaceMode, Tool};
use glam::Vec2;
use sim::world::pilot::Button;
use sim::{Kind, Tile};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Frame-rate cap (vsync also applies, so slower displays run at their own rate).
const MAX_FPS: f64 = 120.0;
/// How long to keep drawing after any input, so whatever it set off plays out.
const STAY_AWAKE: Duration = Duration::from_millis(400);
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

struct Gfx {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: render::Renderer,
    egui_renderer: egui_wgpu::Renderer,
}

struct App {
    window: Option<Arc<Window>>,
    gfx: Option<Gfx>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    game: Option<Game>,
    audio: Option<audio::Audio>,
    last_frame: Instant,
    mods: winit::keyboard::ModifiersState,
    /// When the next frame is due (frame-rate cap).
    next_frame: Instant,
    /// Keep drawing until then: input just came in.
    awake_until: Instant,
    /// When the UI next wants a frame, if it does.
    ui_due: Option<Instant>,
    /// The window is covered or minimized.
    hidden: bool,
    /// How the last frame came about.
    pace: Pace,
}

/// What there is to do until something changes.
#[derive(Clone, Copy, PartialEq)]
enum Pace {
    /// Draw at the full frame rate.
    Full,
    /// Only small ambient animations on screen: draw at half that.
    Calm,
    /// Nothing to draw, but a battle or its sounds go on.
    Unseen,
    /// Nothing at all.
    Rest,
}

impl App {
    fn pace(&self, now: Instant) -> Pace {
        let (Some(game), Some(gfx)) = (&self.game, &self.gfx) else { return Pace::Full };
        let resting = game.at_rest();
        if self.hidden {
            // Skips drawing only.
        } else if !resting || now < self.awake_until || self.ui_due.is_some_and(|t| now >= t) {
            return Pace::Full;
        } else if gfx.renderer.animated || game.followed().is_some() {
            return Pace::Calm;
        }
        let quiet = self.audio.as_ref().is_none_or(|a| a.is_quiet());
        if resting && quiet { Pace::Rest } else { Pace::Unseen }
    }

    /// Move the game and its sounds along to now.
    fn advance(&mut self, pace: Pace) {
        let Some(game) = &mut self.game else { return };
        let now = Instant::now();
        // Time spent resting doesn't count.
        let dt = if self.pace == Pace::Rest { 1.0 / MAX_FPS as f32 } else { (now - self.last_frame).as_secs_f32() };
        self.last_frame = now;
        if (self.pace, pace) == (Pace::Full, Pace::Full) {
            game.note_frame(dt);
        }
        self.pace = pace;
        game.update(dt);
        if let Some(a) = &mut self.audio {
            let time_scale = if game.phase == Phase::Running { game.speed * game.time_scale() } else { 1.0 };
            a.update(&game.world.sounds, &game.cam, game.effective_volume(), dt, time_scale);
        }
        game.world.sounds.clear();
    }

    fn new() -> Self {
        let egui_ctx = egui::Context::default();
        ui::setup_style(&egui_ctx);
        Self { window: None, gfx: None, egui_ctx, egui_state: None, game: None, audio: None, last_frame: Instant::now(), mods: Default::default(), next_frame: Instant::now(), awake_until: Instant::now() + Duration::from_secs(1), ui_due: None, hidden: false, pace: Pace::Full }
    }

    fn init(&mut self, el: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("WarX")
            .with_inner_size(winit::dpi::LogicalSize::new(1600.0, 1000.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(900.0, 600.0));
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        let size = window.inner_size();

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("no GPU adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("warx"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .expect("request device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let renderer = render::Renderer::new(&device, &queue, format);
        let egui_renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);
        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(device.limits().max_texture_dimension_2d as usize),
        );

        self.game = Some(Game::new(Vec2::new(size.width as f32, size.height as f32)));
        self.audio = audio::Audio::new();
        if self.audio.is_none() {
            eprintln!("audio: no output device, running silent");
        }
        self.egui_state = Some(egui_state);
        self.gfx = Some(Gfx { surface, device, queue, config, renderer, egui_renderer });
        self.window = Some(window);
        self.last_frame = Instant::now();
    }

    fn resize(&mut self, w: u32, h: u32) {
        if let Some(gfx) = &mut self.gfx {
            gfx.config.width = w.max(1);
            gfx.config.height = h.max(1);
            gfx.surface.configure(&gfx.device, &gfx.config);
        }
        if let Some(game) = &mut self.game {
            game.cam.viewport = Vec2::new(w.max(1) as f32, h.max(1) as f32);
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        self.advance(match self.pace(now) {
            Pace::Calm => Pace::Calm,
            _ => Pace::Full,
        });
        let (Some(window), Some(gfx), Some(game), Some(egui_state)) =
            (&self.window, &mut self.gfx, &mut self.game, &mut self.egui_state)
        else {
            return;
        };
        let raw = egui_state.take_egui_input(window);
        let out = self.egui_ctx.run(raw, |ctx| ui::draw(ctx, game));
        game.pointer_over_ui = self.egui_ctx.is_pointer_over_area();
        egui_state.handle_platform_output(window, out.platform_output);
        self.ui_due = out.viewport_output.get(&egui::ViewportId::ROOT).and_then(|v| now.checked_add(v.repaint_delay));
        let ppp = out.pixels_per_point;
        let jobs = self.egui_ctx.tessellate(out.shapes, ppp);

        let frame = match gfx.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                gfx.surface.configure(&gfx.device, &gfx.config);
                self.awake_until = now + STAY_AWAKE;
                return;
            }
            Err(e) => {
                self.awake_until = now + STAY_AWAKE;
                eprintln!("surface error: {e:?}");
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let size = (gfx.config.width, gfx.config.height);
        let mut encoder = gfx.device.create_command_encoder(&Default::default());

        if game.world.fx.clear_decals {
            game.world.fx.clear_decals = false;
            gfx.renderer.clear_decals();
        }
        let decals = std::mem::take(&mut game.world.fx.new_decals);
        let grid_alpha = if game.phase == Phase::Setup { 0.10 } else { 0.0 };
        gfx.renderer.render(
            &gfx.device,
            &gfx.queue,
            &mut encoder,
            &view,
            size,
            &game.world,
            &decals,
            game.formation_preview(),
            &game.cam,
            game.time,
            grid_alpha,
        );

        for (id, delta) in &out.textures_delta.set {
            gfx.egui_renderer.update_texture(&gfx.device, &gfx.queue, *id, delta);
        }
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [size.0, size.1], pixels_per_point: ppp };
        let cmds = gfx.egui_renderer.update_buffers(&gfx.device, &gfx.queue, &mut encoder, &jobs, &sd);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let mut pass = pass.forget_lifetime();
            gfx.egui_renderer.render(&mut pass, &jobs, &sd);
        }
        gfx.queue.submit(cmds.into_iter().chain(std::iter::once(encoder.finish())));
        window.pre_present_notify();
        frame.present();
        for id in &out.textures_delta.free {
            gfx.egui_renderer.free_texture(id);
        }
    }

    fn key(&mut self, code: KeyCode, pressed: bool) {
        let mods = self.mods;
        let Some(game) = &mut self.game else { return };
        // Cmd/Ctrl+Z undo, Shift+Cmd/Ctrl+Z or Ctrl+Y redo.
        let cmd = mods.super_key() || mods.control_key();
        if cmd && pressed {
            match code {
                KeyCode::KeyZ if mods.shift_key() => game.redo(),
                KeyCode::KeyZ => game.undo(),
                KeyCode::KeyY => game.redo(),
                _ => {}
            }
            return;
        }
        // The terrain editor takes the keys it needs itself.
        if game.terrain_open && pressed {
            return;
        }
        match code {
            KeyCode::KeyW | KeyCode::ArrowUp => game.pan_keys.up = pressed,
            KeyCode::KeyS | KeyCode::ArrowDown => game.pan_keys.down = pressed,
            KeyCode::KeyA | KeyCode::ArrowLeft => game.pan_keys.left = pressed,
            KeyCode::KeyD | KeyCode::ArrowRight => game.pan_keys.right = pressed,
            _ => {}
        }
        if game.controlled().is_some() {
            control_key(game, code, pressed);
            return;
        }
        if !pressed {
            return;
        }
        match code {
            KeyCode::Space => game.start_or_toggle(),
            KeyCode::KeyR => game.reset(),
            KeyCode::KeyF => {
                game.stop_following();
                game.cam.fit(game.world.arena, game.world.size());
            }
            KeyCode::KeyH => game.show_left = !game.show_left,
            KeyCode::KeyJ => game.show_right = !game.show_right,
            KeyCode::KeyY => game.show_intel = !game.show_intel,
            KeyCode::KeyM => game.muted = !game.muted,
            KeyCode::Equal | KeyCode::NumpadAdd => {
                let c = game.cam.free_center();
                game.zoom_by(1.25, c);
            }
            KeyCode::Minus | KeyCode::NumpadSubtract => {
                let c = game.cam.free_center();
                game.zoom_by(0.8, c);
            }
            KeyCode::Tab => game.team = (game.team + 1) % sim::MAX_TEAMS as u8,
            KeyCode::Digit1 => game.select(Tool::Troop(Kind::DIGITS[0])),
            KeyCode::Digit2 => game.select(Tool::Troop(Kind::DIGITS[1])),
            KeyCode::Digit3 => game.select(Tool::Troop(Kind::DIGITS[2])),
            KeyCode::Digit4 => game.select(Tool::Troop(Kind::DIGITS[3])),
            KeyCode::Digit5 => game.select(Tool::Troop(Kind::DIGITS[4])),
            KeyCode::Digit6 => game.select(Tool::Troop(Kind::DIGITS[5])),
            KeyCode::Digit7 => game.select(Tool::Troop(Kind::DIGITS[6])),
            KeyCode::Digit8 => game.select(Tool::Troop(Kind::DIGITS[7])),
            KeyCode::Digit9 => game.select(Tool::Troop(Kind::DIGITS[8])),
            KeyCode::Digit0 => game.select(Tool::Troop(Kind::DIGITS[9])),
            KeyCode::KeyZ => game.select(Tool::Defense(Tile::Wall)),
            KeyCode::KeyC => game.select(Tool::Defense(Tile::Sandbag)),
            KeyCode::KeyV => game.select(Tool::Defense(Tile::Wire)),
            KeyCode::KeyG => game.select(Tool::Defense(Tile::HalfWall)),
            KeyCode::KeyB => game.select(Tool::Troop(Kind::Barracks)),
            KeyCode::KeyL => game.select(Tool::Troop(Kind::Flag)),
            KeyCode::KeyO => game.select(Tool::Fort),
            KeyCode::KeyP => game.select(Tool::Troop(Kind::Shotgunner)),
            KeyCode::KeyU => game.select(Tool::Troop(Kind::MgTruck)),
            KeyCode::KeyI => game.select(Tool::Troop(Kind::MortarTruck)),
            KeyCode::KeyN => game.select(Tool::Troop(Kind::Scout)),
            KeyCode::KeyK => game.select(Tool::Troop(Kind::Bomber)),
            KeyCode::KeyX => game.select(Tool::Erase),
            KeyCode::KeyT => game.select(Tool::Edit),
            KeyCode::Backquote => game.select(Tool::Duplicate),
            KeyCode::Escape => {
                if game.tool == Tool::None {
                    game.stop_following();
                }
                game.select(Tool::None);
            }
            KeyCode::KeyQ => game.place_mode = PlaceMode::Box,
            KeyCode::KeyE => game.place_mode = PlaceMode::Brush,
            KeyCode::BracketLeft => {
                game.brush_radius = (game.brush_radius / 1.25).max(1.0);
                game.wall_radius = (game.wall_radius / 1.25).max(1.0);
            }
            KeyCode::BracketRight => {
                game.brush_radius = (game.brush_radius * 1.25).min(game.world.size() * 1.5);
                game.wall_radius = (game.wall_radius * 1.25).min(game.world.size() * 1.5);
            }
            _ => {}
        }
    }
}

/// Keys while playing as a troop. The rest do nothing then: a slip of the
/// finger shouldn't reset the battle.
fn control_key(game: &mut Game, code: KeyCode, pressed: bool) {
    match code {
        KeyCode::Space if game.phase != Phase::Running => {
            if pressed {
                game.start_or_toggle();
            }
        }
        KeyCode::Space => game.press(Button::Fire, Held::Key, pressed),
        KeyCode::KeyE => game.press(Button::Alt, Held::Key, pressed),
        KeyCode::KeyQ => game.press(Button::Q, Held::Key, pressed),
        KeyCode::KeyF => game.press(Button::F, Held::Key, pressed),
        KeyCode::ShiftLeft | KeyCode::ShiftRight => game.set_run(pressed),
        _ if !pressed => {}
        KeyCode::KeyP => game.start_or_toggle(),
        KeyCode::KeyI => game.world.immortal = !game.world.immortal,
        KeyCode::Escape if game.tool != Tool::None => game.select(Tool::None),
        KeyCode::Escape => game.let_go(),
        KeyCode::KeyH => game.show_left = !game.show_left,
        KeyCode::KeyJ => game.show_right = !game.show_right,
        KeyCode::KeyY => game.show_intel = !game.show_intel,
        KeyCode::KeyM => game.muted = !game.muted,
        KeyCode::Equal | KeyCode::NumpadAdd => game.zoom_by(1.25, game.cam.free_center()),
        KeyCode::Minus | KeyCode::NumpadSubtract => game.zoom_by(0.8, game.cam.free_center()),
        _ => {}
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_none() {
            self.init(el);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let egui_consumed = match (&mut self.egui_state, &self.window) {
            (Some(s), Some(w)) => s.on_window_event(w, &event).consumed,
            _ => false,
        };
        if event != WindowEvent::RedrawRequested {
            self.awake_until = Instant::now() + STAY_AWAKE;
        }
        match event {
            WindowEvent::Occluded(hidden) => self.hidden = hidden,
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) => self.resize(size.width, size.height),
            WindowEvent::RedrawRequested => self.frame(),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(g) = &mut self.game {
                    g.mouse_moved(Vec2::new(position.x as f32, position.y as f32));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let over_ui = self.egui_ctx.is_pointer_over_area();
                if let Some(g) = &mut self.game {
                    let pressed = state == ElementState::Pressed;
                    match button {
                        MouseButton::Left => {
                            if pressed && !over_ui {
                                g.left_pressed();
                            } else if !pressed {
                                g.left_released();
                            }
                        }
                        MouseButton::Right | MouseButton::Middle => g.right_button(pressed, over_ui),
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let over_ui = self.egui_ctx.is_pointer_over_area();
                if let Some(g) = &mut self.game {
                    if debug_input() {
                        eprintln!("wheel {delta:?} over_ui={over_ui} zoom={:.2}", g.cam.zoom);
                    }
                    if !over_ui {
                        match delta {
                            // Mouse wheel: zoom toward the cursor.
                            MouseScrollDelta::LineDelta(_, y) => g.scroll(y),
                            // Trackpad two-finger swipe: move the map (pinch zooms).
                            MouseScrollDelta::PixelDelta(p) => g.pan_by(Vec2::new(p.x as f32, p.y as f32)),
                        }
                    }
                }
            }
            WindowEvent::PinchGesture { delta, .. } => {
                // Trackpad pinch (macOS).
                let over_ui = self.egui_ctx.is_pointer_over_area();
                if let Some(g) = &mut self.game {
                    if !over_ui {
                        let px = g.mouse_px;
                        g.zoom_by((1.0 + delta as f32).clamp(0.5, 2.0), px);
                    }
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                if let Some(g) = &mut self.game {
                    g.set_keep_tool(m.state().shift_key());
                }
            }
            WindowEvent::Focused(false) => {
                if let Some(g) = &mut self.game {
                    g.release_all();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // Don't fire hotkeys while typing a preset name, but never miss
                // a key being let go.
                let _ = egui_consumed;
                if !self.egui_ctx.wants_keyboard_input() || event.state == ElementState::Released {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        let repeatable = matches!(
                            code,
                            KeyCode::BracketLeft
                                | KeyCode::BracketRight
                                | KeyCode::Equal
                                | KeyCode::Minus
                                | KeyCode::NumpadAdd
                                | KeyCode::NumpadSubtract
                        );
                        if !event.repeat || repeatable {
                            self.key(code, event.state == ElementState::Pressed);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // Frames run on a fixed 120 Hz clock. Ask for each one a little early
        // and let vsync land it exactly on the display refresh: waking right on
        // the deadline (timers run late) misses refreshes and averages ~110.
        let interval = Duration::from_secs_f64(1.0 / MAX_FPS);
        let slack = Duration::from_micros(1500);
        let now = Instant::now();
        if now + slack >= self.next_frame {
            let pace = self.pace(now);
            let wait = if pace == Pace::Full { interval } else { interval * 2 };
            // Advance the clock; if we fell far behind, restart it from now.
            self.next_frame = (self.next_frame + wait).max(now);
            match pace {
                Pace::Full | Pace::Calm => {
                    el.set_control_flow(ControlFlow::Poll);
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
                Pace::Unseen => {
                    self.advance(pace);
                    el.set_control_flow(ControlFlow::WaitUntil(self.next_frame - slack));
                }
                Pace::Rest => {
                    // Until there's input, or the UI has something to show.
                    self.pace = pace;
                    el.set_control_flow(match self.ui_due {
                        Some(t) if !self.hidden => ControlFlow::WaitUntil(t),
                        _ => ControlFlow::Wait,
                    });
                }
            }
        } else {
            // Sleep until the next frame is due instead of spinning.
            el.set_control_flow(ControlFlow::WaitUntil(self.next_frame - slack));
        }
    }
}

fn debug_input() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WARX_DEBUG_INPUT").is_some())
}

// ---------------------------------------------------------------------- headless tools

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

/// `--bench [per_team]`: run the sim headless and report step timings.
fn bench(args: &[String]) {
    let per_team: usize = arg_value(args, "--bench").and_then(|v| v.parse().ok()).unwrap_or(25_000);
    let mut world = sim::World::new();
    match arg_value(args, "--preset") {
        Some(name) => { presets::load(&name, &mut world).expect("load preset"); }
        None if arg_value(args, "--scenario").as_deref() == Some("gods") => scenarios::gods_test(&mut world),
        None if arg_value(args, "--scenario").as_deref() == Some("bigsiege") => scenarios::big_siege_test(&mut world),
        None => { scenarios::stress(&mut world, per_team); }
    }
    println!("bench: {} units, {} threads", world.units.len(), rayon::current_num_threads());
    let steps = arg_value(args, "--steps").and_then(|v| v.parse().ok()).unwrap_or(1800);
    let mut took: Vec<f32> = Vec::new();
    for i in 0..steps {
        world.step(1.0 / 60.0);
        world.fx.new_decals.clear();
        world.sounds.clear();
        took.push(world.last_step_ms);
        if (i + 1) % 300 == 0 {
            took.sort_by(f32::total_cmp);
            let alive: Vec<String> = (0..sim::MAX_TEAMS).map(|t| world.team_total(t)).filter(|n| *n > 0).map(|n| n.to_string()).collect();
            println!(
                "t={:>5.1}s  step avg {:>5.2} ms  1 in 20 over {:>5.2} ms  worst {:>5.2} ms  alive [{}]  tracers {}  particles {}",
                world.time,
                took.iter().sum::<f32>() / took.len() as f32,
                took[took.len() * 19 / 20],
                took[took.len() - 1],
                alive.join(", "),
                world.tracers.len(),
                world.fx.particles.len()
            );
            took.clear();
        }
    }
}

/// `--shot out.png`: render a frame offscreen (with UI) to a PNG.
fn screenshot(args: &[String]) {
    let path = arg_value(args, "--shot").unwrap();
    let w: u32 = arg_value(args, "--w").and_then(|v| v.parse().ok()).unwrap_or(2400);
    let h: u32 = arg_value(args, "--h").and_then(|v| v.parse().ok()).unwrap_or(1500);
    let ppp: f32 = arg_value(args, "--ppp").and_then(|v| v.parse().ok()).unwrap_or(1.5);
    let secs: f32 = arg_value(args, "--seconds").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let scenario = arg_value(args, "--scenario").unwrap_or_else(|| "demo".into());

    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .expect("adapter");
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    ))
    .expect("device");
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = render::Renderer::new(&device, &queue, format);
    let mut egui_renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);
    let ctx = egui::Context::default();
    ui::setup_style(&ctx);

    let mut game = Game::new(Vec2::new(w as f32, h as f32));
    match scenario.as_str() {
        "empty" => {}
        "stress" => game.load_stress(25_000),
        "stress10" => game.load_stress(10_000),
        "cover" => scenarios::cover_test(&mut game.world),
        "tanks" => scenarios::tank_test(&mut game.world),
        "newtroops" => scenarios::new_troops_test(&mut game.world),
        "antitank" => scenarios::antitank_test(&mut game.world),
        "flash" => scenarios::flash_test(&mut game.world),
        "zeus" => scenarios::zeus_test(&mut game.world),
        "heroes" => scenarios::heroes_test(&mut game.world),
        "barracks" => scenarios::barracks_test(&mut game.world),
        "formation" => scenarios::formation_test(&mut game.world),
        "scouts" => scenarios::scout_test(&mut game.world),
        "flag" => scenarios::flag_test(&mut game.world),
        "fort" => scenarios::fort_test(&mut game.world, crate::sim::forts::Fort::Simple),
        "packed" => scenarios::packed_fort_test(&mut game.world),
        "fort2" => scenarios::fort_test(&mut game.world, crate::sim::forts::Fort::Advanced),
        "gods" => scenarios::gods_test(&mut game.world),
        "bigsiege" => scenarios::big_siege_test(&mut game.world),
        "siege" => scenarios::siege_test(&mut game.world),
        "guards" => scenarios::guards_test(&mut game.world),
        "trucks" => scenarios::trucks_test(&mut game.world),
        "shotguns" => scenarios::shotguns_test(&mut game.world),
        "bombers" => scenarios::bombers_test(&mut game.world),
        "flamers" => scenarios::flamers_test(&mut game.world),
        "flame1" => {
            let m = sim::MAP_SIZE * 0.5;
            game.world.spawn(Kind::Flamer, 0, Vec2::new(m - 4.0, m), Vec2::X);
            game.world.spawn(Kind::Heavy, 1, Vec2::new(m + 4.0, m), -Vec2::X);
            game.world.units[1].hp = 1e7;
        }
        "carriers" => scenarios::carriers_test(&mut game.world),
        "rides" => scenarios::rides_test(&mut game.world),
        "lineup" => scenarios::lineup(&mut game.world),
        "generals" => scenarios::generals(&mut game.world),
        "railguns" => scenarios::railguns(&mut game.world),
        "terrain" => {
            let seed = arg_value(args, "--seed").and_then(|v| v.parse().ok()).unwrap_or(7);
            let size = arg_value(args, "--size").and_then(|v| v.parse().ok()).unwrap_or(760.0);
            game.terrain = sim::terrain::Settings { seed, size, ..Default::default() };
            game.make_terrain(false);
            scenarios::terrain_armies(&mut game.world);
        }
        _ => game.load_demo(),
    }
    // `--preset NAME`: a saved layout instead; `--attack`: Blue assaults it from the east.
    if let Some(name) = arg_value(args, "--preset") {
        crate::presets::load(&name, &mut game.world).expect("load preset");
    }
    if arg_value(args, "--attack").is_some() {
        scenarios::attack_east(&mut game.world);
    }
    game.terrain_open = arg_value(args, "--editor").is_some();
    game.show_intel = arg_value(args, "--intel").is_some();
    if let Some(t) = arg_value(args, "--team").and_then(|v| v.parse().ok()) {
        game.team = t;
    }
    game.toast = None;
    game.pointer_over_ui = arg_value(args, "--mouse").is_none();
    game.start_fit_whole_map = arg_value(args, "--fit").is_some();
    if let Some(z) = arg_value(args, "--zoom").and_then(|v| v.parse().ok()) {
        game.cam.zoom = z;
        game.fit_frames = 0;
    }
    if let Some(c) = arg_value(args, "--center") {
        let v: Vec<f32> = c.split(',').filter_map(|s| s.parse().ok()).collect();
        if v.len() == 2 {
            game.cam.center = Vec2::new(v[0], v[1]);
        }
    }
    let mut decals = Vec::new();
    if secs > 0.0 {
        game.start_or_toggle();
        let steps = (secs * 60.0) as usize;
        for _ in 0..steps {
            game.world.step(1.0 / 60.0);
            decals.append(&mut game.world.fx.new_decals);
            game.world.sounds.clear();
        }
        game.time = game.world.time;
        if arg_value(args, "--paused").is_some() {
            game.phase = Phase::Paused;
        }
    }
    game.world.recount();
    // Play as the first troop of a kind (its number): `--control K`, aiming
    // `--aim x,y` meters away and holding the buttons `--press 0,1` for
    // `--for` seconds.
    if let Some(kind) = arg_value(args, "--control").and_then(|k| k.parse().ok()).and_then(Kind::from_u8) {
        let list = |name: &str| -> Vec<f32> { arg_value(args, name).iter().flat_map(|v| v.split(',')).filter_map(|v| v.parse().ok()).collect() };
        game.fit_frames = 0;
        (game.cam.free_min, game.cam.free_max) = (Vec2::new(262.0, 46.0) * ppp, Vec2::new(w as f32 - 236.0 * ppp, h as f32));
        game.world.follow = game.world.units.iter().position(|u| u.kind == kind).expect("nobody like that") as u32;
        game.pointer_over_ui = false;
        if arg_value(args, "--look").is_none() {
            game.take_control();
        }
        game.pan_keys.right = arg_value(args, "--go").is_some();
        let press = list("--press");
        for f in 0..(arg_value(args, "--for").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.5) * 60.0) as usize {
            if let [x, y] = list("--aim")[..] {
                game.mouse_moved(game.cam.free_center() + Vec2::new(x, y) * game.cam.zoom);
            }
            for (i, b) in [Button::Fire, Button::Alt, Button::Q, Button::F].into_iter().enumerate() {
                if f == 0 && press.contains(&(i as f32)) {
                    game.press(b, Held::Key, true);
                }
            }
            game.update(1.0 / 60.0);
            decals.append(&mut game.world.fx.new_decals);
        }
    }
    match arg_value(args, "--tool").as_deref() {
        Some("fort") => game.tool = Tool::Fort,
        Some("fort2") => {
            game.tool = Tool::Fort;
            game.fort = crate::sim::forts::Fort::Advanced;
        }
        Some("halfwall") => game.tool = Tool::Defense(Tile::HalfWall),
        Some(k) => game.tool = k.parse().ok().and_then(Kind::from_u8).map_or(Tool::None, Tool::Troop),
        None => {}
    }
    if arg_value(args, "--formation").is_some() {
        game.place_mode = PlaceMode::Formation;
    }
    // The Edit tool with what's in a box picked: `--select x0,y0,x1,y1`.
    if let Some(v) = arg_value(args, "--select") {
        let v: Vec<f32> = v.split(',').filter_map(|s| s.parse().ok()).collect();
        if v.len() == 4 {
            game.tool = Tool::Edit;
            game.world.select_rect(Vec2::new(v[0], v[1]), Vec2::new(v[2], v[3]));
        }
    }
    if let Some(m) = arg_value(args, "--mouse") {
        let v: Vec<f32> = m.split(',').filter_map(|s| s.parse().ok()).collect();
        game.mouse_moved(Vec2::new(v[0], v[1]));
    }

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shot"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());

    // Run egui a few frames so layout settles; apply every texture delta.
    let mut textures = Vec::new();
    let mut last = None;
    for _ in 0..3 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp))),
            ..Default::default()
        };
        ctx.set_pixels_per_point(ppp);
        let out = ctx.run(raw, |c| ui::draw(c, &mut game));
        textures.extend(out.textures_delta.set.clone());
        last = Some(out);
    }
    let out = last.unwrap();
    let jobs = ctx.tessellate(out.shapes, ppp);
    for (id, delta) in &textures {
        egui_renderer.update_texture(&device, &queue, *id, delta);
    }

    if let Some(frames) = arg_value(args, "--bench-draw").and_then(|v| v.parse::<usize>().ok()) {
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };
        // Each part left out in turn, then everything with the camera moving.
        let parts = ["everything", "ground", "shadows", "units", "effects", "bloom", "interface", "panning", "zooming"];
        let mut took = vec![Vec::new(); parts.len()];
        for f in 0..frames {
            renderer.skip = 0;
            let mut warm = device.create_command_encoder(&Default::default());
            renderer.render(&device, &queue, &mut warm, &view, (w, h), &game.world, &[], None, &game.cam, game.time, 0.0);
            queue.submit(std::iter::once(warm.finish()));
            device.poll(wgpu::Maintain::Wait);
            for (k, times) in took.iter_mut().enumerate() {
                let mut encoder = device.create_command_encoder(&Default::default());
                renderer.skip = if k < 7 { 1 << k } else { 0 };
                let mut cam = game.cam.clone();
                if k == 7 {
                    // From where the last frame was, so only this frame's move counts.
                    cam.center.x += 15.0 / cam.zoom;
                } else if k == 8 {
                    cam.zoom *= 1.01;
                }
                let t0 = Instant::now();
                renderer.render(&device, &queue, &mut encoder, &view, (w, h), &game.world, if f + k == 0 { &decals } else { &[] }, None, &cam, game.time, 0.0);
                let cmds = egui_renderer.update_buffers(&device, &queue, &mut encoder, &jobs, &sd);
                if k != 6 {
                    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("egui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    egui_renderer.render(&mut pass.forget_lifetime(), &jobs, &sd);
                }
                queue.submit(cmds.into_iter().chain(std::iter::once(encoder.finish())));
                device.poll(wgpu::Maintain::Wait);
                times.push(t0.elapsed().as_secs_f32() * 1000.0);
            }
        }
        for t in &mut took {
            t.sort_by(f32::total_cmp);
        }
        let mid = |t: &Vec<f32>| t[t.len() / 4];
        println!("{w}x{h}, {} units, {} particles: {:.2} ms a frame", game.world.units.len(), game.world.fx.particles.len(), mid(&took[0]));
        for (p, t) in parts.iter().zip(&took).take(7).skip(1) {
            println!("  {p:<10} {:>6.2} ms", mid(&took[0]) - mid(t));
        }
        for (p, t) in parts.iter().zip(&took).skip(7) {
            println!("  while {p}: {:.2} ms a frame", mid(t));
        }
        return;
    }

    let mut encoder = device.create_command_encoder(&Default::default());
    let preview = arg_value(args, "--preview").map(|v| {
        let n: Vec<f32> = v.split(',').filter_map(|s| s.parse().ok()).collect();
        scenarios::FormationPreview {
            kind: Kind::Infantry,
            team: 2,
            a: Vec2::new(n[0], n[1]),
            b: Vec2::new(n[2], n[3]),
            spacing: 1.3,
            block: if game.place_mode == PlaceMode::Formation { game.block } else { 0 },
            facing: Vec2::X,
        }
    });
    renderer.render(&device, &queue, &mut encoder, &view, (w, h), &game.world, &decals, preview, &game.cam, game.time, 0.0);
    let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };
    let cmds = egui_renderer.update_buffers(&device, &queue, &mut encoder, &jobs, &sd);
    if arg_value(args, "--noui").is_none() {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let mut pass = pass.forget_lifetime();
        egui_renderer.render(&mut pass, &jobs, &sd);
    }
    let bpr = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit(cmds.into_iter().chain(std::iter::once(encoder.finish())));
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::Maintain::Wait);
    let data = slice.get_mapped_range();
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let s = (row * bpr) as usize;
        pixels.extend_from_slice(&data[s..s + (w * 4) as usize]);
    }
    let file = std::fs::File::create(&path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&pixels).unwrap();
    println!("wrote {path} ({} units)", game.world.units.len());
    game.world.recount();
    for t in 0..sim::MAX_TEAMS {
        let n = game.world.team_total(t);
        if n > 0 {
            let c = game.world.centroids[t].unwrap_or_default();
            println!("  team {t}: {n} left {:?}, center ({:.0}, {:.0}), kills {}", game.world.counts[t], c.x, c.y, game.world.kills[t]);
            let machines: Vec<f32> = game.world.units.iter().filter(|u| u.team as usize == t && u.kind.is_machine()).map(|u| u.hp / u.kind.stats().hp).collect();
            if !machines.is_empty() {
                println!("    machines avg hp {:.0}%", 100.0 * machines.iter().sum::<f32>() / machines.len() as f32);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(dir) = arg_value(&args, "--export-sounds") {
        audio::export_bank(std::path::Path::new(&dir)).expect("export sounds");
        println!("wrote sounds to {dir}");
        return;
    }
    if args.iter().any(|a| a == "--bench") {
        bench(&args);
        return;
    }
    if args.iter().any(|a| a == "--shot") {
        screenshot(&args);
        return;
    }
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_in_control_of_a_troop() {
        let mut g = Game::new(Vec2::new(1600.0, 1000.0));
        g.world.spawn(Kind::Zeus, 0, Vec2::splat(500.0), Vec2::X);
        g.world.spawn(Kind::Barracks, 1, Vec2::splat(900.0), Vec2::X);
        g.world.follow = 0;
        g.take_control();
        for code in [KeyCode::KeyR, KeyCode::KeyX, KeyCode::Digit1, KeyCode::KeyT, KeyCode::KeyB] {
            control_key(&mut g, code, true);
            control_key(&mut g, code, false);
            assert!(g.controlled().is_some() && g.tool == Tool::None && g.phase == Phase::Running, "{code:?}");
        }
        // F is an ability here, not "fit the map".
        (0..120).for_each(|_| g.update(1.0 / 120.0));
        g.mouse_moved(g.cam.world_to_screen(Vec2::new(460.0, 500.0)));
        control_key(&mut g, KeyCode::KeyF, true);
        (0..120).for_each(|_| g.update(1.0 / 120.0));
        assert!(g.controlled().unwrap().pos.x < 480.0);
        control_key(&mut g, KeyCode::KeyI, true);
        assert!(g.world.immortal);
        // P pauses; Space goes on, and only then attacks.
        control_key(&mut g, KeyCode::KeyP, true);
        assert!(g.phase == Phase::Paused);
        control_key(&mut g, KeyCode::Space, true);
        assert!(g.phase == Phase::Running);
        control_key(&mut g, KeyCode::Escape, true);
        assert!(g.controlled().is_none() && g.followed().is_some());
    }
}
