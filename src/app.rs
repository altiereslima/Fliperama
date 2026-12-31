//! Janela, contexto OpenGL, laço principal e ciclo de vida das sessões de jogo.

use crate::assets::Assets;
use crate::audio::AudioOut;
use crate::capture::{self, Resolution};
use crate::config::Config;
use crate::detect::{self, Detection};
use crate::gfx::Video;
use crate::input::{Input, Nav};
use crate::libretro::{LoadParams, Runtime};
use crate::paths;
use crate::ui;
use anyhow::{Context as _, Result};
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, GlProfile, NotCurrentGlContext, PossiblyCurrentContext, PossiblyCurrentGlContext, Version};
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

pub enum Mode {
    Launcher,
    Play(PathBuf),
    Bench(Vec<PathBuf>, BenchOpts),
    /// Captura oculta da interface (verificação visual): pasta de saída + roteiro.
    Shot(PathBuf, Vec<String>),
    /// Prova do filtro Pixel AA contra as referências do Theme Hospital, numa
    /// janela oculta: pasta das referências + pasta de saída.
    PixelAaCheck(PathBuf, PathBuf),
}

/// Resultado do `--teste-pixel-aa` (verdadeiro se tudo bateu).
pub static PIXEL_AA_CHECK_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Roteiro de captura: `nav:Down`, `pad:Start`, `wait:N`, `shot:nome`, `raw:nome`, `native:nome`,
/// `launch:caminho`, `run:N`, `fps`.
pub struct ShotState {
    dir: PathBuf,
    script: std::collections::VecDeque<String>,
    wait: u32,
    pad_buttons: u16,
    fbo: glow::Framebuffer,
    w: u32,
    h: u32,
}

enum ShotCapture {
    Composed(String),
    Raw(String),
    Native(String),
}

#[derive(Clone, Copy)]
pub struct BenchOpts {
    pub max_seconds: f64,
}

pub struct GlState {
    pub window: Arc<Window>,
    pub ctx: Rc<GlCtx>,
    pub display: glutin::display::Display,
    pub gl: Arc<glow::Context>,
    pub swap: u32,
}

/// Superfície + contexto principal + contexto compartilhado para núcleos que
/// pedem `SET_HW_SHARED_CONTEXT` (ex.: pcsx2).
pub struct GlCtx {
    pub surface: Surface<WindowSurface>,
    pub main: PossiblyCurrentContext,
    pub core: Option<PossiblyCurrentContext>,
}

pub struct EguiState {
    pub ctx: egui::Context,
    pub state: egui_winit::State,
    pub painter: egui_glow::Painter,
}

/// Jogo em execução.
pub struct Session {
    pub rt: Box<Runtime>,
    pub det: Detection,
    pub started: Instant,
    pub paused: bool,
    pending_capture: Option<Resolution>,
    pub last_sram: Instant,
    pub deadline: Instant,
    pub fps_counter: (Instant, u64, f64),
    /// Botões do controle -> botões do console, para este sistema.
    pub remap: crate::input::Remap,
    pub stick_remap: crate::input::StickRemap,
}

/// Medição de abertura (testes de velocidade).
#[derive(Default, Debug, Clone)]
pub struct LaunchTimes {
    pub detect_ms: f64,
    pub core_ms: f64,
    pub bios_ms: f64,
    pub video_ms: f64,
    pub load_ms: f64,
}

pub struct App {
    mode: Mode,
    pub gl: Option<GlState>,
    pub egui: Option<EguiState>,
    pub assets: Assets,
    pub config: Config,
    pub input: Input,
    pub session: Option<Session>,
    pub ui: Option<ui::Ui>,
    pub refresh_hz: f32,
    pub quit: bool,
    bench_done: bool,
    last_launch: LaunchTimes,
    pub shot: Option<ShotState>,
    /// Ponteiro do mouse visível (escondido durante o jogo).
    cursor_shown: bool,
    mouse_active: bool,
    fast_forward_held: bool,
    print_screen_held: bool,
}

impl App {
    pub fn new(mode: Mode) -> App {
        let mut config = Config::load();
        crate::i18n::set_language(config.language);
        config.read_only = matches!(mode, Mode::Shot(..) | Mode::Bench(..) | Mode::PixelAaCheck(..));
        if !config.read_only {
            crate::paths::create_roms_folders();
        }
        App {
            mode,
            gl: None,
            egui: None,
            assets: Assets::open(),
            config,
            input: Input::new(),
            session: None,
            ui: None,
            refresh_hz: 60.0,
            quit: false,
            bench_done: false,
            last_launch: LaunchTimes::default(),
            shot: None,
            cursor_shown: true,
            mouse_active: true,
            fast_forward_held: false,
            print_screen_held: false,
        }
    }

    fn save_screenshot(session: &Session, resolution: Resolution) -> String {
        let root = paths::exe_dir().join("Screenshots");
        let [width, height] = resolution.size(&session.rt.video);
        let label = format!("{width}x{height} - {}", session.det.title());
        match capture::save(session, &root, &label, resolution) {
            Ok(path) => {
                log::info!("captura de tela salva em {}", path.display());
                crate::i18n::text("Captura salva · {} × {}", &[&width, &height])
            }
            Err(error) => {
                log::warn!("falha na captura de tela: {error:#}");
                crate::i18n::tr("Não foi possível salvar a captura de tela").into()
            }
        }
    }

    fn handle_key(&mut self, code: KeyCode, pressed: bool) {
        if code == KeyCode::F8 && self.session.is_some() {
            if pressed {
                self.handle_action(ui::Action::CaptureScreen);
            }
            return;
        }
        if code == KeyCode::F11 && pressed {
            self.handle_action(ui::Action::ToggleFullscreen);
        }
        if code == KeyCode::Space {
            if !pressed {
                self.fast_forward_held = false;
            } else if self.session.as_ref().is_some_and(|s| !s.paused)
                && !self.ui.as_ref().is_some_and(ui::Ui::overlay_open)
            {
                self.fast_forward_held = true;
                return;
            }
        }
        self.input.on_key(code, pressed);
    }

    fn is_bench(&self) -> bool {
        matches!(self.mode, Mode::Bench(..) | Mode::Shot(..) | Mode::PixelAaCheck(..))
    }

    fn create_window(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let bench = self.is_bench();
        let mut attrs = Window::default_attributes()
            .with_title("Fliperama")
            .with_inner_size(if matches!(self.mode, Mode::Shot(..)) {
                winit::dpi::Size::Physical(winit::dpi::PhysicalSize::new(1920, 1080))
            } else {
                winit::dpi::Size::Logical(winit::dpi::LogicalSize::new(1280.0, 720.0))
            })
            .with_visible(false);
        if let Some(icon) = load_icon() {
            attrs = attrs.with_window_icon(Some(icon));
        }
        if !bench && self.config.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let template = ConfigTemplateBuilder::new().with_alpha_size(8).prefer_hardware_accelerated(Some(true));
        let (window, gl_config) = DisplayBuilder::new()
            .with_window_attributes(Some(attrs))
            .build(el, template, |configs| {
                // Prefere: acelerado por hardware, sem MSAA, com depth/stencil.
                let score = |c: &glutin::config::Config| {
                    (c.hardware_accelerated() as i32) * 1000 - (c.num_samples() as i32) * 10 + (c.depth_size() >= 24) as i32 * 5 + (c.stencil_size() >= 8) as i32 * 5
                };
                configs.max_by_key(|c| score(c)).unwrap()
            })
            .map_err(|e| anyhow::anyhow!("falha criando janela/GL: {e}"))?;
        let window = Arc::new(window.context("sem janela")?);
        let display = gl_config.display();
        let rwh = raw_window_handle::HasWindowHandle::window_handle(&*window).ok().map(|h| h.as_raw());
        let try_ctx = |ver: Version, profile: GlProfile| {
            let a = ContextAttributesBuilder::new().with_context_api(ContextApi::OpenGl(Some(ver))).with_profile(profile).build(rwh);
            unsafe { display.create_context(&gl_config, &a) }
        };
        let not_current = try_ctx(Version::new(4, 6), GlProfile::Compatibility)
            .or_else(|_| try_ctx(Version::new(4, 3), GlProfile::Compatibility))
            .or_else(|_| try_ctx(Version::new(3, 3), GlProfile::Compatibility))
            .map_err(|e| anyhow::anyhow!("OpenGL indisponível: {e}"))?;
        let sattrs = window.build_surface_attributes(Default::default()).map_err(|e| anyhow::anyhow!("{e}"))?;
        let surface = unsafe { display.create_window_surface(&gl_config, &sattrs)? };
        let context = not_current.make_current(&surface)?;
        // Contexto compartilhado (texturas visíveis nos dois) para núcleos que pedem.
        let core_ctx = {
            let a = ContextAttributesBuilder::new()
                .with_sharing(&context)
                .with_context_api(ContextApi::OpenGl(Some(Version::new(4, 6))))
                .with_profile(GlProfile::Compatibility)
                .build(rwh);
            match unsafe { display.create_context(&gl_config, &a) } {
                Ok(c) => Some(c.treat_as_possibly_current()),
                Err(e) => {
                    log::warn!("sem contexto GL compartilhado: {e}");
                    None
                }
            }
        };
        let _ = surface.set_swap_interval(&context, if bench { SwapInterval::DontWait } else { SwapInterval::Wait(NonZeroU32::new(1).unwrap()) });
        let gl = Arc::new(unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s) as *const _) });
        unsafe {
            use glow::HasContext;
            log::info!("OpenGL: {} / {}", gl.get_parameter_string(glow::RENDERER), gl.get_parameter_string(glow::VERSION));
        }
        if let Some(m) = window.current_monitor() {
            if let Some(mhz) = m.refresh_rate_millihertz() {
                self.refresh_hz = mhz as f32 / 1000.0;
            }
        }
        if !bench {
            window.set_visible(true);
        }
        // egui
        let ctx = egui::Context::default();
        ui::theme::install(&ctx);
        let state = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, &*window, Some(window.scale_factor() as f32), None, Some(8192));
        let painter = egui_glow::Painter::new(gl.clone(), "", None, false).map_err(|e| anyhow::anyhow!("{e}"))?;
        self.egui = Some(EguiState { ctx, state, painter });
        self.gl = Some(GlState { window, ctx: Rc::new(GlCtx { surface, main: context, core: core_ctx }), display, gl, swap: 1 });
        Ok(())
    }

    fn set_swap(&mut self, n: u32) {
        if let Some(g) = &mut self.gl {
            if g.swap != n {
                let si = if n == 0 { SwapInterval::DontWait } else { SwapInterval::Wait(NonZeroU32::new(n).unwrap()) };
                match g.ctx.surface.set_swap_interval(&g.ctx.main, si) {
                    Ok(()) => g.swap = n,
                    Err(e) => log::warn!("VSync ({n}): {e}"),
                }
            }
        }
    }

    /// Abre um jogo: detecta o sistema, prepara núcleo/BIOS e carrega.
    pub fn launch(&mut self, path: &std::path::Path) -> Result<()> {
        self.fast_forward_held = false;
        self.session = None; // descarrega anterior
        let bench = self.is_bench();
        let t0 = Instant::now();
        let det = detect::detect(path)?;
        let t_detect = t0.elapsed();
        log::info!("abrindo {} -> {} ({}) [{}]", path.display(), det.system.info().name, det.core, det.reason);
        let core_path = self.assets.core_path(det.core)?;
        let t_core = t0.elapsed();
        let sysdir = self.assets.prepare_system(det.system, &det.source);
        let t_bios = t0.elapsed();
        let gls = self.gl.as_ref().context("sem GL")?;
        let mut video = Video::new(gls.gl.clone());
        if gls.ctx.core.is_some() {
            let (a, b) = (gls.ctx.clone(), gls.ctx.clone());
            video.shared = Some(crate::gfx::SharedCtx {
                to_core: Box::new(move || {
                    if let Some(c) = &a.core {
                        let _ = c.make_current(&a.surface);
                    }
                }),
                to_main: Box::new(move || {
                    let _ = b.main.make_current(&b.surface);
                }),
            });
        }
        video.filter = self.config.filter_for(det.system.info().id);
        video.scaling = self.config.scaling;
        video.framing = self.config.framing_for(&det.source);
        let t_video = t0.elapsed();
        let audio = if bench {
            AudioOut::null()
        } else {
            let a = AudioOut::new(self.config.volume);
            a.set_muted(self.config.muted);
            a
        };
        let display = gls.display.clone();
        if det.core == "xbox360" {
            crate::edge::Config::open()?.prepare()?;
        }
        let params = LoadParams {
            core_path,
            core_name: det.core,
            detection: &det,
            system_dir: sysdir,
            save_dir: save_dir_for(&det),
            options_file: paths::options_dir().join(format!("{}.opt", det.core)),
            refresh_rate: self.refresh_hz,
            get_proc_address: Box::new(move |s| display.get_proc_address(s) as *const std::ffi::c_void),
        };
        let rt = Runtime::load(params, video, audio)?;
        let t_load = t0.elapsed();
        self.last_launch = LaunchTimes {
            detect_ms: ms(t_detect),
            core_ms: ms(t_core - t_detect),
            bios_ms: ms(t_bios - t_core),
            video_ms: ms(t_video - t_bios),
            load_ms: ms(t_load - t_video),
        };
        // 2D: analógico também move o direcional
        self.input.stick_to_dpad = !matches!(
            det.system,
            crate::systems::System::N64 | crate::systems::System::Playstation | crate::systems::System::Playstation2 | crate::systems::System::Psp | crate::systems::System::Dreamcast | crate::systems::System::Saturn | crate::systems::System::Xbox360 | crate::systems::System::GameCube | crate::systems::System::Zeebo
        );
        let fps = rt.fps();
        let remap = self.config.remap_for(det.system.info().id);
        let stick_remap = self.config.stick_remap_for(det.system.info().id);
        self.session = Some(Session {
            rt,
            det,
            started: t0,
            paused: false,
            pending_capture: None,
            last_sram: Instant::now(),
            deadline: Instant::now(),
            fps_counter: (Instant::now(), 0, fps),
            remap,
            stick_remap,
        });
        if !bench {
            self.update_pacing();
            if let Some(g) = &self.gl {
                g.window.set_title(&format!("Fliperama — {}", self.session.as_ref().unwrap().det.title()));
            }
        }
        Ok(())
    }

    /// Mantém a apresentação sincronizada mesmo com taxas não múltiplas.
    fn update_pacing(&mut self) {
        let Some(s) = &self.session else { return };
        let fps = s.rt.fps() as f32;
        let hz = self.refresh_hz.max(30.0);
        let swap = presentation_interval(self.config.vsync, hz, fps);
        self.set_swap(swap);
        log::info!("ritmo: tela {hz:.2} Hz, núcleo {fps:.3} fps -> swap interval {swap}");
    }

    pub fn end_session(&mut self) {
        self.fast_forward_held = false;
        let read_only = self.config.read_only;
        if let Some(s) = self.session.take().filter(|_| !read_only) {
            let secs = s.started.elapsed().as_secs();
            let title = s.det.title();
            let sys = s.det.system.info().id.to_string();
            let src = s.det.source.clone();
            // captura da última tela para "Continuar jogando" — só se tiver
            // imagem (tela preta/uniforme mantém a captura anterior ou a capa)
            if let Some((w, h, px)) = unsafe { s.rt.video.capture(640) } {
                if has_content(&px, w, h) {
                    let path = paths::thumb_path(&sys, &title);
                    crate::ui::overlay::save_png(&path, w, h, px);
                    if let Some(u) = &mut self.ui {
                        u.images.cache.remove(&path);
                    }
                }
            }
            drop(s);
            self.config.add_recent(src, &sys, &title, secs);
            self.config.save();
        }
        self.set_swap(1);
        if let Some(g) = &self.gl {
            g.window.set_title("Fliperama");
        }
    }

    // -----------------------------------------------------------------------
    // Testes de velocidade (janela oculta, sem som)
    // -----------------------------------------------------------------------

    fn run_bench(&mut self, roms: Vec<PathBuf>, opts: BenchOpts) {
        let mut results = Vec::new();
        println!("{:<11} {:<16} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9} {:>7}  {}", "sistema", "núcleo", "detec", "núcleo", "bios", "carga", "1º quadro", "imagem", "veloc", "arquivo");
        for rom in roms {
            let r = self.bench_one(&rom, opts);
            match &r {
                Ok(b) => println!(
                    "{:<11} {:<16} {:>6.1}ms {:>6.1}ms {:>6.1}ms {:>6.0}ms {:>7.0}ms {:>7.0}ms {:>6.0}%  {}",
                    b.system, b.core, b.t.detect_ms, b.t.core_ms, b.t.bios_ms, b.t.load_ms, b.first_frame_ms, b.content_ms, b.speed_pct, rom.display()
                ),
                Err(e) => println!("ERRO {}: {e:#}", rom.display()),
            }
            results.push((rom, r));
        }
        // relatório JSON simples
        let mut out = String::from("[\n");
        for (i, (rom, r)) in results.iter().enumerate() {
            let line = match r {
                Ok(b) => format!(
                    "  {{\"arquivo\":{:?},\"sistema\":\"{}\",\"nucleo\":\"{}\",\"detect_ms\":{:.2},\"core_ms\":{:.2},\"bios_ms\":{:.2},\"load_ms\":{:.1},\"lib_ms\":{:.1},\"init_ms\":{:.1},\"content_ms\":{:.1},\"load_game_ms\":{:.1},\"hw_ms\":{:.1},\"primeiro_quadro_ms\":{:.1},\"imagem_ms\":{:.1},\"quadros_ate_imagem\":{},\"velocidade_pct\":{:.0}}}",
                    rom.display().to_string(), b.system, b.core, b.t.detect_ms, b.t.core_ms, b.t.bios_ms, b.t.load_ms, b.rt.lib_ms, b.rt.init_ms, b.rt.content_ms, b.rt.load_game_ms, b.rt.hw_ms, b.first_frame_ms, b.content_ms, b.content_frames, b.speed_pct
                ),
                Err(e) => format!("  {{\"arquivo\":{:?},\"erro\":{:?}}}", rom.display().to_string(), format!("{e:#}")),
            };
            out.push_str(&line);
            out.push_str(if i + 1 < results.len() { ",\n" } else { "\n" });
        }
        out.push_str("]\n");
        let p = paths::cache_dir().join("bench.json");
        let _ = std::fs::write(&p, out);
        println!("relatório: {}", p.display());
    }

    fn bench_one(&mut self, rom: &std::path::Path, opts: BenchOpts) -> Result<BenchResult> {
        self.launch(rom)?;
        let t = self.last_launch.clone();
        let s = self.session.as_mut().unwrap();
        let t0 = s.started;
        let fps = s.rt.fps();
        let run_start = Instant::now();
        let mut content_frame = None;
        let mut frames = 0u64;
        while run_start.elapsed().as_secs_f64() < opts.max_seconds {
            s.rt.run_frame();
            frames += 1;
            if s.rt.first_frame.is_some() && content_frame.is_none() && frames % 4 == 0 {
                if let Some((w, h, px)) = unsafe { s.rt.video.capture(96) } {
                    if has_content(&px, w, h) {
                        content_frame = Some((frames, Instant::now()));
                    }
                }
            }
            if let Some((cf, _)) = content_frame {
                if frames >= cf + 30 {
                    break;
                }
            }
        }
        let run_secs = run_start.elapsed().as_secs_f64();
        let speed = frames as f64 / run_secs / fps * 100.0;
        let first_ms = s.rt.first_frame.map(|f| ms(f - t0)).unwrap_or(f64::NAN);
        // "imagem" em tempo real: carga + quadros até a imagem / fps (ritmo real)
        let load_ms = ms(run_start - t0);
        let (content_ms, cframes) = match content_frame {
            Some((cf, _)) => (load_ms + cf as f64 / fps * 1000.0, cf),
            None => (f64::NAN, 0),
        };
        let res = BenchResult {
            system: s.det.system.info().id.to_string(),
            core: s.det.core.to_string(),
            t,
            rt: s.rt.times.clone(),
            first_frame_ms: first_ms,
            content_ms,
            content_frames: cframes,
            speed_pct: speed,
        };
        self.session = None;
        Ok(res)
    }

    // -----------------------------------------------------------------------
    // Quadro (jogo + interface)
    // -----------------------------------------------------------------------

    fn frame(&mut self) {
        if self.input.poll() {
            self.mouse_active = false;
        }
        let mut navs = self.input.drain_nav();
        let take_shot = self.step_script(&mut navs);
        let Some(gls) = &self.gl else { return };
        let size = gls.window.inner_size();
        let (vw, vh) = match &self.shot {
            Some(sh) => (sh.w, sh.h),
            None => (size.width.max(1), size.height.max(1)),
        };
        let target = self.shot.as_ref().map(|s| s.fbo);
        if let Some(s) = &mut self.session {
            s.rt.video.target_fbo = target;
        }

        let want_cursor = self.session.is_none() && self.mouse_active;
        if want_cursor != self.cursor_shown {
            gls.window.set_cursor_visible(want_cursor);
            self.cursor_shown = want_cursor;
        }

        // Emulação
        let mut overlay_open = self.ui.as_ref().map(|u| u.overlay_open()).unwrap_or(false);
        if let Some(s) = &mut self.session {
            if navs.contains(&Nav::Menu) && !overlay_open {
                if let Some(ui) = &mut self.ui {
                    ui.open_overlay(s);
                    overlay_open = true;
                }
                s.rt.audio.clear();
            }
            let paused = overlay_open || s.paused;
            if paused {
                self.fast_forward_held = false;
            }
            s.rt.set_frontend_paused(paused);
            s.rt.set_fast_forward(self.fast_forward_held);
            if !paused {
                for p in 0..crate::input::MAX_PORTS {
                    s.rt.pads[p] = self.input.pad(p, &s.remap, &s.stick_remap);
                }
                if let Some(sh) = &self.shot {
                    s.rt.pads[0].buttons |= sh.pad_buttons;
                }
                for _ in 0..s.rt.frames_per_update() {
                    s.rt.run_frame();
                    if s.rt.shutdown {
                        self.quit_game_requested();
                        return;
                    }
                }
                if s.last_sram.elapsed() > Duration::from_secs(5) {
                    s.rt.save_sram();
                    s.last_sram = Instant::now();
                }
                let fc = &mut s.fps_counter;
                fc.1 += 1;
                if fc.0.elapsed() >= Duration::from_secs(1) {
                    fc.2 = fc.1 as f64 / fc.0.elapsed().as_secs_f64();
                    fc.0 = Instant::now();
                    fc.1 = 0;
                }
            }
            if s.rt.geometry_changed {
                s.rt.geometry_changed = false;
            }
            unsafe { s.rt.video.draw(vw, vh) };
            // O quadro apresentado já inclui filtro e enquadramento. A interface vem depois.
            if let Some(resolution) = s.pending_capture.take() {
                let message = Self::save_screenshot(s, resolution);
                if let Some(ui) = &mut self.ui {
                    ui.toast(message);
                }
            }
        } else {
            unsafe {
                use glow::HasContext;
                gls.gl.bind_framebuffer(glow::FRAMEBUFFER, target);
                gls.gl.viewport(0, 0, vw as i32, vh as i32);
                gls.gl.clear_color(0.02, 0.02, 0.04, 1.0);
                gls.gl.clear(glow::COLOR_BUFFER_BIT);
            }
        }

        // Interface (egui): menu inicial, menu in-game, avisos
        let mut actions = Vec::new();
        if let (Some(eg), Some(g)) = (&mut self.egui, &self.gl) {
            let input = eg.state.take_egui_input(&g.window);
            let ui_state = &mut self.ui;
            let session = &mut self.session;
            let config = &mut self.config;
            let input_dev = &self.input;
            let mut out = eg.ctx.run_ui(input, |ctxui| {
                if let Some(u) = ui_state {
                    // Um erro numa tela não pode travar nem fechar o app:
                    // registra no log e volta ao Início.
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| u.frame(ctxui, session, config, input_dev, &navs)));
                    match r {
                        Ok(a) => actions = a,
                        Err(_) => {
                            u.recover();
                            u.toast(crate::i18n::tr("Algo deu errado nesta tela; voltei ao início"));
                        }
                    }
                }
            });
            if !want_cursor {
                out.platform_output.cursor_icon = egui::CursorIcon::None;
            }
            eg.state.handle_platform_output(&g.window, out.platform_output);
            let prims = eg.ctx.tessellate(out.shapes, out.pixels_per_point);
            let mut td = out.textures_delta;
            unsafe {
                use glow::HasContext;
                g.gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            }
            eg.painter.paint_and_update_textures([vw, vh], out.pixels_per_point, &prims, &mut td);
        }
        match take_shot {
            Some(ShotCapture::Composed(name)) => self.save_shot(&name),
            Some(ShotCapture::Raw(name)) => self.save_raw_shot(&name),
            Some(ShotCapture::Native(name)) => self.save_native_shot(&name),
            None => {}
        }
        if let Some(g) = &self.gl {
            let _ = g.ctx.surface.swap_buffers(&g.ctx.main);
        }
        for a in actions {
            self.handle_action(a);
        }
        // O driver pode apresentar mais cedo que o intervalo de VSync solicitado.
        // A emulação segue o relógio do núcleo em qualquer taxa de atualização.
        if let Some(s) = &mut self.session {
            if overlay_open || s.paused {
                s.deadline = Instant::now();
            } else if self.shot.is_none() {
                let frame = Duration::from_secs_f64(1.0 / s.rt.fps());
                let now = Instant::now();
                let next = s.deadline + frame;
                s.deadline = if next + frame < now { now } else { next };
                sleep_until(s.deadline);
            }
        }
    }

    /// Avança o roteiro de captura do modo --shot.
    fn step_script(&mut self, navs: &mut Vec<Nav>) -> Option<ShotCapture> {
        let sh = self.shot.as_mut()?;
        navs.clear();
        // simula 60 fps para as animações terminarem como na tela real
        std::thread::sleep(Duration::from_millis(16));
        if sh.wait > 0 {
            sh.wait -= 1;
            return None;
        }
        sh.pad_buttons = 0;
        let Some(cmd) = sh.script.pop_front() else {
            self.quit = true;
            return None;
        };
        let (k, v) = cmd.split_once(':').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((cmd.clone(), String::new()));
        match k.as_str() {
            "wait" => sh.wait = v.parse().unwrap_or(10),
            "shot" => return Some(ShotCapture::Composed(v)),
            "raw" => return Some(ShotCapture::Raw(v)),
            "native" => return Some(ShotCapture::Native(v)),
            "pad" => {
                use crate::libretro::ffi::*;
                let button = match v.as_str() {
                    "Start" => JOYPAD_START,
                    "Select" => JOYPAD_SELECT,
                    "A" => JOYPAD_A,
                    "B" => JOYPAD_B,
                    "X" => JOYPAD_X,
                    "Y" => JOYPAD_Y,
                    "Up" => JOYPAD_UP,
                    "Down" => JOYPAD_DOWN,
                    "Left" => JOYPAD_LEFT,
                    "Right" => JOYPAD_RIGHT,
                    _ => return None,
                };
                sh.pad_buttons = 1 << button;
                sh.wait = 3;
            }
            "nav" => {
                let n = match v.as_str() {
                    "Up" => Nav::Up,
                    "Down" => Nav::Down,
                    "Left" => Nav::Left,
                    "Right" => Nav::Right,
                    "A" => Nav::Accept,
                    "B" => Nav::Back,
                    "X" => Nav::ActionX,
                    "Y" => Nav::ActionY,
                    "LB" => Nav::PageLeft,
                    "RB" => Nav::PageRight,
                    "Start" => Nav::Start,
                    "Select" => Nav::Select,
                    _ => Nav::Menu,
                };
                navs.push(n);
                sh.wait = 12;
            }
            "launch" => {
                sh.wait = 30;
                let p = PathBuf::from(v);
                if let Err(e) = self.launch(&p) {
                    log::error!("{e:#}");
                } else if let (Some(u), Some(s)) = (&mut self.ui, &self.session) {
                    u.on_game_started(s.det.system);
                }
            }
            "run" => {
                if let Some(s) = &mut self.session {
                    for _ in 0..v.parse::<u32>().unwrap_or(60) {
                        s.rt.run_frame();
                    }
                }
            }
            "fps" => self.config.show_fps = true,
            "waitscan" => {
                if self.ui.as_ref().map(|u| u.lib.scanning).unwrap_or(false) {
                    sh.script.push_front(cmd);
                    sh.wait = 5;
                }
            }
            _ => {}
        }
        None
    }

    fn save_shot(&self, name: &str) {
        let (Some(sh), Some(g)) = (&self.shot, &self.gl) else { return };
        unsafe {
            let Some(pixels) = crate::gfx::read_screen(&g.gl, Some(sh.fbo), sh.w, sh.h) else { return };
            let path = sh.dir.join(format!("{name}.png"));
            crate::ui::overlay::save_png(&path, sh.w, sh.h, pixels);
            if let Some(s) = &self.session {
                let video = &s.rt.video;
                println!("captura: {} (quadro do núcleo: {}x{})", path.display(), video.frame_w, video.frame_h);
            } else {
                println!("captura: {}", path.display());
            }
        }
    }

    fn save_raw_shot(&self, name: &str) {
        let (Some(sh), Some(session)) = (&self.shot, &self.session) else { return };
        let Some((width, height, pixels)) = (unsafe { session.rt.video.capture_native() }) else {
            log::warn!("captura sem filtro indisponível: {name}");
            return;
        };
        let path = sh.dir.join(format!("{name}.png"));
        crate::ui::overlay::save_png(&path, width, height, pixels);
        println!("captura sem filtro: {} ({width}x{height})", path.display());
    }

    fn save_native_shot(&self, name: &str) {
        let (Some(sh), Some(session)) = (&self.shot, &self.session) else { return };
        match capture::save(session, &sh.dir, name, Resolution::Native) {
            Ok(path) => println!("captura nativa: {}", path.display()),
            Err(error) => log::warn!("falha na captura nativa: {error:#}"),
        }
    }

    fn quit_game_requested(&mut self) {
        self.end_session();
        if matches!(self.mode, Mode::Play(_)) && self.ui.as_ref().map(|u| u.started_direct()).unwrap_or(true) {
            // aberto direto por arquivo: volta ao menu inicial
        }
        if let Some(u) = &mut self.ui {
            u.on_game_closed();
        }
    }

    fn handle_action(&mut self, a: ui::Action) {
        match a {
            ui::Action::Launch(p) => {
                if let Err(e) = self.launch(&p) {
                    log::error!("falha ao abrir {}: {e:#}", p.display());
                    if let Some(u) = &mut self.ui {
                        u.toast(crate::i18n::text("Não foi possível abrir: {}", &[&format_args!("{e:#}")]));
                    }
                } else if let (Some(u), Some(s)) = (&mut self.ui, &self.session) {
                    u.on_game_started(s.det.system);
                }
            }
            ui::Action::CloseGame => self.quit_game_requested(),
            ui::Action::CaptureScreen => {
                if let Some(session) = &mut self.session {
                    session.pending_capture = Some(self.config.capture_resolution);
                }
            }
            ui::Action::OpenCoreConfig => {
                if let Some(s) = &self.session {
                    if let Err(error) = open_native_core_config(&s.det) {
                        log::warn!("falha ao abrir a configuração do núcleo: {error}");
                        if let Some(u) = &mut self.ui {
                            u.toast(crate::i18n::tr("Arquivo de configuração indisponível"));
                        }
                    }
                }
            }
            ui::Action::XboxManage(game, update, reply) => {
                match self.assets.core_path("xbox360").and_then(|core| crate::xbox_content::helper(&core)) {
                    Ok(helper) => {
                        std::thread::spawn(move || {
                            let result = crate::xbox_content::request(&helper, &game, update.as_deref());
                            let _ = reply.send(result);
                        });
                    }
                    Err(error) => { let _ = reply.send(Err(error)); }
                }
            }
            ui::Action::Quit => self.quit = true,
            ui::Action::SaveConfig => self.config.save(),
            ui::Action::ToggleFullscreen => {
                if self.shot.is_some() {
                    self.config.fullscreen = !self.config.fullscreen;
                } else if let Some(g) = &self.gl {
                    let fs = g.window.fullscreen().is_some();
                    g.window.set_fullscreen(if fs { None } else { Some(Fullscreen::Borderless(None)) });
                    self.config.fullscreen = !fs;
                    self.config.save();
                }
            }
            ui::Action::Repace => self.update_pacing(),
        }
    }
}

fn presentation_interval(vsync: bool, hz: f32, fps: f32) -> u32 {
    if !vsync {
        return 0;
    }
    let k = (hz / fps).round().max(1.0);
    if ((hz / k) - fps).abs() / fps < 0.02 { k as u32 } else { 1 }
}

#[test]
fn vsync_keeps_non_multiple_refresh_rates_synchronized() {
    assert!(crate::config::Config::default().vsync);
    assert_eq!(presentation_interval(true, 120., 60.), 2);
    assert_eq!(presentation_interval(true, 144., 60.), 1);
    assert_eq!(presentation_interval(true, 60., 50.), 1);
    assert_eq!(presentation_interval(false, 60., 60.), 0);
}

pub struct BenchResult {
    system: String,
    core: String,
    t: LaunchTimes,
    rt: crate::libretro::LoadTimes,
    first_frame_ms: f64,
    content_ms: f64,
    content_frames: u64,
    speed_pct: f64,
}

/// Pasta de saves para o núcleo. O dosbox_pure grava as alterações do disco
/// (`<jogo>.pure.zip`) — fica ao lado do jogo, onde já estão os saves antigos.
fn save_dir_for(det: &Detection) -> PathBuf {
    if det.core == "dosbox_pure" {
        let content = match &det.content {
            crate::detect::Content::File(p) => p.clone(),
            crate::detect::Content::Archived { archive, .. } => archive.clone(),
        };
        if let Some(dir) = content.parent() {
            let stem = content.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let pure = format!("{stem}.pure.zip");
            if !dir.join(&pure).exists() && dir.join("saves").join(&pure).exists() {
                return dir.join("saves");
            }
            return dir.to_path_buf();
        }
    }
    paths::saves_dir(det.system.storage_id())
}

fn open_native_core_config(det: &Detection) -> std::io::Result<()> {
    let root = save_dir_for(det);
    let path = match det.core {
        "xbox" => {
            let dir = root.join("xbox");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join("xbased.ini");
            std::fs::OpenOptions::new().append(true).create(true).open(&path)?;
            path
        }
        "xbox360" => {
            let path = root.join("xbox360").join("xenia-edge.config.toml");
            std::fs::metadata(&path)?;
            path
        }
        _ => return Ok(()),
    };
    std::process::Command::new("notepad.exe").arg(path).spawn()?;
    Ok(())
}

/// O quadro tem conteúdo visível (não é tela preta/uniforme)?
fn has_content(px: &[u8], w: u32, h: u32) -> bool {
    let mut lo = 255u8;
    let mut hi = 0u8;
    let mut lit = 0usize;
    for p in px.chunks_exact(4) {
        let l = ((p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 10) as u8;
        lo = lo.min(l);
        hi = hi.max(l);
        if l > 40 {
            lit += 1;
        }
    }
    let total = (w * h) as usize;
    hi.saturating_sub(lo) > 40 && lit * 200 > total
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn sleep_until(t: Instant) {
    loop {
        let now = Instant::now();
        if now >= t {
            break;
        }
        let rem = t - now;
        if rem > Duration::from_micros(2500) {
            std::thread::sleep(rem - Duration::from_micros(2000));
        } else {
            std::hint::spin_loop();
        }
    }
}

fn load_icon() -> Option<winit::window::Icon> {
    let bytes = include_bytes!("../assets/icon.ico");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gl.is_some() {
            return;
        }
        if let Err(e) = self.create_window(el) {
            log::error!("{e:#}");
            eprintln!("{e:#}");
            el.exit();
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Launcher) {
            Mode::Bench(roms, opts) => {
                self.mode = Mode::Bench(Vec::new(), opts);
                self.run_bench(roms, opts);
                self.bench_done = true;
                el.exit();
            }
            Mode::Play(p) => {
                self.mode = Mode::Play(p.clone());
                let mut u = ui::Ui::new(&self.config, true);
                let title = crate::detect::clean_title(&p);
                let color = crate::detect::detect(&p).map(|d| crate::ui::widgets::rgb(d.system.info().color)).unwrap_or(crate::ui::theme::ACCENT);
                u.request_launch(p, title, color);
                self.ui = Some(u);
            }
            Mode::Launcher => {
                self.ui = Some(ui::Ui::new(&self.config, false));
            }
            Mode::PixelAaCheck(refs, out) => {
                if let Some(g) = &self.gl {
                    match crate::pixel_aa::check::run(&g.gl, &refs, &out) {
                        Ok(ok) => PIXEL_AA_CHECK_OK.store(ok, std::sync::atomic::Ordering::SeqCst),
                        Err(e) => eprintln!("ERRO: {e}"),
                    }
                }
                self.bench_done = true;
                el.exit();
                return;
            }
            Mode::Shot(dir, script) => {
                let _ = std::fs::create_dir_all(&dir);
                let (w, h) = (1920u32, 1080u32);
                if let Some(g) = &self.gl {
                    unsafe {
                        use glow::HasContext;
                        let tex = g.gl.create_texture().unwrap();
                        g.gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                        g.gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                        let fbo = g.gl.create_framebuffer().unwrap();
                        g.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                        g.gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
                        g.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                        self.shot = Some(ShotState { dir: dir.clone(), script: script.into_iter().collect(), wait: 20, pad_buttons: 0, fbo, w, h });
                    }
                }
                self.mode = Mode::Shot(dir, Vec::new());
                self.ui = Some(ui::Ui::new(&self.config, false));
            }
        }
        el.set_control_flow(ControlFlow::Poll);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let (Some(eg), Some(g)) = (&mut self.egui, &self.gl) {
            let _ = eg.state.on_window_event(&g.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => {
                self.end_session();
                el.exit();
            }
            WindowEvent::Resized(sz) => {
                if let Some(g) = &self.gl {
                    if let (Some(w), Some(h)) = (NonZeroU32::new(sz.width), NonZeroU32::new(sz.height)) {
                        g.ctx.surface.resize(&g.ctx.main, w, h);
                    }
                }
            }
            WindowEvent::Focused(false) => {
                self.fast_forward_held = false;
                self.print_screen_held = false;
            }
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if event.physical_key == KeyCode::PrintScreen || event.logical_key == NamedKey::PrintScreen {
                    // O Windows pode entregar apenas a soltura de Print Screen.
                    let already_captured = self.print_screen_held;
                    self.print_screen_held = pressed;
                    if !is_synthetic && !event.repeat && !already_captured {
                        self.handle_action(ui::Action::CaptureScreen);
                    }
                } else if let PhysicalKey::Code(code) = event.physical_key {
                    if !pressed || (!event.repeat && !(is_synthetic && matches!(code, KeyCode::Space | KeyCode::F8))) {
                        self.handle_key(code, pressed);
                    }
                }
            }
            WindowEvent::DroppedFile(p) => {
                self.end_session();
                if let Some(u) = &mut self.ui {
                    let title = crate::detect::clean_title(&p);
                    u.request_launch(p, title, crate::ui::theme::ACCENT);
                } else {
                    self.handle_action(ui::Action::Launch(p));
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => {
                self.mouse_active = true;
            }
            WindowEvent::RedrawRequested => {}
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event {
            if x != 0.0 || y != 0.0 {
                self.mouse_active = true;
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.bench_done {
            return;
        }
        self.frame();
        if self.quit {
            self.end_session();
            el.exit();
        }
    }
}

pub fn run(mode: Mode) -> Result<()> {
    let el = EventLoop::new()?;
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(mode);
    el.run_app(&mut app)?;
    if let Some(eg) = &mut app.egui {
        eg.painter.destroy();
    }
    app.config.save();
    Ok(())
}
