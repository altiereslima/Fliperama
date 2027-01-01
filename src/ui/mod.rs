//! Interface "de sofá": tela cheia, navegação 100% pelo controle.
//!
//! Telas: Início (sistemas + continuar jogando + atalhos), Jogos de um sistema,
//! Explorador de arquivos, Pastas de jogos, Configurações e o menu durante o jogo.

use crate::i18n::{text as localized, tr};
pub mod browser;
mod catalog;
pub mod library;
mod letters;
pub mod overlay;
pub mod pad;
pub mod settings;
pub mod theme;
pub mod sprites;
pub mod widgets;
mod xbox;
mod edge;

use crate::app::Session;
use crate::config::Config;
use crate::input::{Input, Nav};
use crate::systems::{System, SYSTEMS};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect};
use library::{Images, Library};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use theme::*;
use widgets::*;

pub enum Action {
    Launch(PathBuf),
    CloseGame,
    CaptureScreen,
    Quit,
    SaveConfig,
    ToggleFullscreen,
    Repace,
    OpenCoreConfig,
    XboxManage(PathBuf, Option<PathBuf>, crate::xbox_content::Reply),
}

// Ícones (Segoe Fluent Icons)
pub const IC_FOLDER: &str = "\u{E8B7}";
pub const IC_DRIVE: &str = "\u{EDA2}";
pub const IC_GAME: &str = "\u{E7FC}";
pub const IC_BACK: &str = "\u{E72B}";
pub const IC_SETTINGS: &str = "\u{E713}";
pub const IC_OPEN: &str = "\u{E8E5}";
pub const IC_POWER: &str = "\u{E7E8}";
pub const IC_ADD: &str = "\u{E710}";
pub const IC_DELETE: &str = "\u{E74D}";
pub const IC_PLAY: &str = "\u{E768}";
pub const IC_STAR: &str = "\u{E735}";
pub const IC_SAVE: &str = "\u{E74E}";
pub const IC_LOAD: &str = "\u{E896}";
pub const IC_CAMERA: &str = "\u{E722}";
pub const IC_TUNE: &str = "\u{E9E9}";
pub const IC_TV: &str = "\u{E7F4}";
pub const IC_RESET: &str = "\u{E72C}";
pub const IC_DISC: &str = "\u{E958}";
pub const IC_EXIT: &str = "\u{E89F}";
pub const IC_VOLUME: &str = "\u{E767}";
pub const IC_SYNC: &str = "\u{E895}";
pub const IC_INFO: &str = "\u{E946}";
pub const IC_LIBRARY: &str = "\u{E8F1}";
pub const IC_RESUME: &str = "\u{E81C}";

pub struct Toast {
    text: String,
    born: Instant,
    ttl: Duration,
}

const ACHIEVEMENT_SECS: f32 = 6.0;

/// Conquista na tela; o relógio só começa quando ela aparece, uma por vez.
struct AchievementNotice {
    title: String,
    name: String,
    text: String,
    icon: Option<egui::TextureHandle>,
    born: Option<Instant>,
}

impl AchievementNotice {
    fn new(ctx: &egui::Context, a: crate::libretro::Achievement) -> Self {
        let icon = image::load_from_memory(&a.icon).ok().map(|img| {
            let img = img.into_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            ctx.load_texture("conquista", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
        });
        let title = if a.award {
            tr("Prêmio de avatar desbloqueado").into()
        } else {
            localized("Conquista desbloqueada · {} G", &[&a.gamerscore])
        };
        Self { title, name: a.name, text: a.text, icon, born: None }
    }

    fn draw(&self, p: &egui::Painter, m: &Metrics, age: f32) {
        let a = (age / 0.25).min((ACHIEVEMENT_SECS - age) / 0.4).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - a).powi(3);
        let rect = Rect::from_center_size(
            pos2(m.screen.center().x, m.screen.bottom() - m.px(128.0) + (1.0 - ease) * m.px(40.0)),
            vec2(m.px(720.0), m.px(136.0)),
        );
        let radius = CornerRadius::from(m.px(26.0));
        shadow(p, rect, m.px(26.0), m.px(26.0), 0.6 * a);
        p.rect_filled(rect, radius, with_alpha(Color32::from_rgb(16, 18, 28), 0.96 * a));
        p.rect_stroke(rect, radius, egui::Stroke::new(m.px(1.5), with_alpha(ACCENT, 0.7 * a)), egui::StrokeKind::Inside);
        let side = m.px(96.0);
        let art = Rect::from_min_size(rect.left_top() + vec2(m.px(20.0), m.px(20.0)), vec2(side, side));
        match &self.icon {
            Some(icon) => image_rounded(p, icon, art, m.px(16.0), Color32::from_white_alpha((255.0 * a) as u8)),
            None => {
                p.rect_filled(art, CornerRadius::from(m.px(16.0)), with_alpha(ACCENT, 0.2 * a));
                p.text(art.center(), Align2::CENTER_CENTER, IC_STAR, icons(m.px(46.0)), with_alpha(ACCENT, a));
            }
        }
        let x = art.right() + m.px(24.0);
        let width = rect.right() - m.px(26.0) - x;
        // sem descrição, as duas linhas ficam centralizadas na altura
        let top = rect.top() + m.px(if self.text.is_empty() { 36.0 } else { 20.0 });
        text_fit(p, pos2(x, top), Align2::LEFT_TOP, &self.title, bold(m.px(19.0)), with_alpha(ACCENT, a), width);
        text_fit(p, pos2(x, top + m.px(27.0)), Align2::LEFT_TOP, &self.name, bold(m.px(28.0)), with_alpha(TEXT, a), width);
        if !self.text.is_empty() {
            text_fit(p, pos2(x, top + m.px(66.0)), Align2::LEFT_TOP, &self.text, regular(m.px(20.0)), with_alpha(MUTED, a), width);
        }
    }
}

pub struct Confirm {
    pub text: String,
    pub yes: ConfirmAction,
    pub sel: usize, // 0 = Sim, 1 = Não
}

pub enum ConfirmAction {
    Quit,
    CloseGame,
}

pub struct GamesState {
    pub sys: System,
    pub sel: usize,
    pub scroll: f32,
    art: usize,
    letters: Option<letters::Picker>,
}

pub enum Screen {
    Home,
    Games(GamesState),
    Browser(browser::BrowserState),
    Folders(settings::FoldersState),
    Settings(settings::SettingsState),
    Catalog(catalog::State),
    XboxContent(xbox::State),
}

const SYSTEMS_ROW: usize = 0;
const RECENTS_ROW: usize = 1;
const SHORTCUTS_ROW: usize = 2;

#[derive(Default)]
struct HomeState {
    row: usize,
    col: [usize; 3],
}

impl HomeState {
    fn focus_systems(&mut self) {
        self.row = SYSTEMS_ROW;
        self.col[RECENTS_ROW] = 0;
    }

    fn step(&mut self, nav: Nav, lengths: &[usize; 3]) {
        for _ in 0..lengths.len() {
            self.row = nav.step_in_list(self.row, lengths.len());
            if lengths[self.row] > 0 {
                break;
            }
        }
    }
}

pub struct Ui {
    direct: bool,
    pub lib: Library,
    pub images: Images,
    stack: Vec<Screen>,
    pub overlay: Option<overlay::Overlay>,
    toasts: Vec<Toast>,
    achievements: std::collections::VecDeque<AchievementNotice>,
    pending_launch: Option<(PathBuf, String, Color32, u32, Option<System>)>,
    confirm: Option<Confirm>,
    home: HomeState,
    tint: (Color32, Color32),
    t0: Instant,
    scanned_once: bool,
    scrape: Option<catalog::Active>,
    scrape_result: Option<(catalog::Scope, crate::scrape::Progress)>,
    sprites: Option<sprites::Sprites>,
    /// Selo "que sistema é este" mostrado por 2 s ao abrir um jogo.
    badge: Option<(System, Instant)>,
}

/// Sistemas exibidos no Início: os principais sempre, os demais se tiverem jogos.
fn system_step(nav: Nav, index: usize, len: usize) -> usize {
    let direction = if nav == Nav::Left { Nav::Up } else { Nav::Down };
    direction.step_in_list(index, len)
}

#[test]
fn systems_wrap_in_both_directions() {
    assert_eq!(system_step(Nav::Left, 0, 17), 16);
    assert_eq!(system_step(Nav::Right, 16, 17), 0);
    assert_eq!(system_step(Nav::Left, 0, 1), 0);
    assert_eq!(system_step(Nav::Right, 0, 0), 0);
}

fn home_systems(lib: &Library) -> Vec<System> {
    SYSTEMS.iter().filter(|s| s.primary || lib.count(s.sys) > 0).map(|s| s.sys).collect()
}

fn abbrev(s: System) -> &'static str {
    use System::*;
    match s {
        Nes => "NES",
        MasterSystem => "SMS",
        MegaDrive => "MD",
        Snes => "SNES",
        GameBoy => "GB",
        GameBoyColor => "GBC",
        GameBoyAdvance => "GBA",
        Sega32x => "32X",
        SegaCd => "CD",
        NeoGeo => "NEO",
        NeoGeoCd => "NGCD",
        Jaguar => "JAG",
        Panasonic3do => "3DO",
        Playstation => "PS",
        Saturn => "SAT",
        N64 => "64",
        Dreamcast => "DC",
        Playstation2 => "PS2",
        Psp => "PSP",
        NeoGeoPocket => "NGP",
        NeoGeoPocketColor => "NGPC",
        PhilipsCdI => "CD-i",
        GameCube => "GC",
        Amiga => "AMIGA",
        Msx => "MSX",
        Msx2 => "MSX2",
        GameGear => "GG",
        Dos => "DOS",
        Arcade => "ARC",
        Xbox => "XBOX",
        Xbox360 => "360",
        PcEngine => "PCE",
        PcEngineCd => "PCE CD",
        Atari2600 => "2600",
        Zeebo => "Zeebo",
    }
}

pub fn local_clock() -> String {
    #[cfg(windows)]
    unsafe {
        let mut st = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        let st: windows_sys::Win32::Foundation::SYSTEMTIME = st;
        return format!("{:02}:{:02}", st.wHour, st.wMinute);
    }
    #[allow(unreachable_code)]
    String::new()
}

pub fn ago(secs: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let d = now.saturating_sub(secs);
    match d {
        0..=59 => tr("agora mesmo").into(),
        60..=3599 => localized("há {} min", &[&(d / 60)]),
        3600..=86399 => localized("há {} h", &[&(d / 3600)]),
        86400..=172799 => tr("ontem").into(),
        _ => localized("há {} dias", &[&(d / 86400)]),
    }
}

impl Ui {
    pub fn new(cfg: &Config, direct: bool) -> Ui {
        let mut lib = Library::new();
        lib.rescan(cfg);
        Ui {
            direct,
            lib,
            images: Images::new(),
            stack: vec![Screen::Home],
            overlay: None,
            toasts: Vec::new(),
            achievements: Default::default(),
            pending_launch: None,
            confirm: None,
            home: HomeState::default(),
            tint: (ACCENT2, ACCENT),
            t0: Instant::now(),
            scanned_once: false,
            scrape: None,
            scrape_result: None,
            sprites: None,
            badge: None,
        }
    }

    /// Depois de um erro numa tela: volta ao Início (ou ao jogo, sem menu).
    pub fn recover(&mut self) {
        self.overlay = None;
        self.confirm = None;
        self.pending_launch = None;
        self.stack = vec![Screen::Home];
        self.home = HomeState::default();
    }

    pub fn overlay_open(&self) -> bool {
        self.overlay.is_some()
    }

    pub fn open_overlay(&mut self, s: &mut Session) {
        self.overlay = Some(overlay::Overlay::new(s));
    }

    pub fn started_direct(&self) -> bool {
        self.direct
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        self.toasts.push(Toast { text: s.into(), born: Instant::now(), ttl: Duration::from_millis(3200) });
    }

    pub fn on_game_started(&mut self, sys: System) {
        self.badge = Some((sys, Instant::now()));
        self.overlay = None;
        self.pending_launch = None;
    }

    pub fn on_game_closed(&mut self) {
        self.overlay = None;
        self.home.focus_systems();
        // volta para onde estava; se abriu direto por arquivo, cai no Início
        if self.stack.is_empty() {
            self.stack.push(Screen::Home);
        }
    }

    pub fn rescan(&mut self, cfg: &Config) {
        self.lib.rescan(cfg);
    }

    /// Pede para abrir um jogo (mostra "Abrindo…" por um quadro antes).
    pub fn request_launch(&mut self, path: PathBuf, title: String, color: Color32) {
        let sys = crate::detect::detect(&path).ok().map(|d| d.system);
        let color = sys.map(|s| rgb(s.info().color)).unwrap_or(color);
        self.pending_launch = Some((path, title, color, 0, sys));
    }

    pub fn frame(&mut self, ui: &mut egui::Ui, session: &mut Option<Session>, cfg: &mut Config, input: &Input, navs: &[Nav]) -> Vec<Action> {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let m = Metrics::new(screen);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("fundo")));
        let fg = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("frente")));
        let mut out = Vec::new();
        widgets::KEYBOARD.store(input.last_keyboard, std::sync::atomic::Ordering::Relaxed);
        // Fora do jogo, Esc (menu) funciona como voltar.
        let nav_fix: Vec<Nav>;
        let navs: &[Nav] = if session.is_none() {
            nav_fix = navs.iter().map(|n| if *n == Nav::Menu { Nav::Back } else { *n }).collect();
            &nav_fix
        } else {
            navs
        };
        let scanned = self.lib.poll();
        let mut catalog_changed = false;
        if scanned {
            self.scanned_once = true;
        }
        if let Some(search) = &mut self.scrape {
            search.job.poll();
            let progress = search.job.progress;
            if progress.done {
                if progress.updated > 0 {
                    if let catalog::Scope::Game(system, path) = &search.scope {
                        if !self.lib.scanning {
                            self.lib.refresh_catalog_game(*system, path);
                            catalog_changed = true;
                        } else {
                            self.lib.rescan(cfg);
                        }
                    } else {
                        self.lib.rescan(cfg);
                    }
                }
                self.scrape_result = Some((search.scope.clone(), progress));
                self.scrape = None;
                let message = if progress.cancelled {
                    crate::i18n::text("Busca cancelada. Jogos atualizados: {}", &[&progress.updated])
                } else if progress.errors > 0 {
                    crate::i18n::text("Jogos atualizados: {}. Falhas de busca: {}", &[&progress.updated, &progress.errors])
                } else {
                    crate::i18n::text("Busca concluída. Jogos atualizados: {}", &[&progress.updated])
                };
                self.toast(message);
            }
        }
        self.images.poll(&ctx);

        // mensagens do núcleo viram avisos
        if let Some(s) = session.as_mut() {
            let now = Instant::now();
            for msg in s.rt.messages.drain(..) {
                if !msg.text.trim().is_empty() {
                    self.toasts.push(Toast { text: crate::i18n::core_message(&msg.text), born: now, ttl: msg.until.saturating_duration_since(now).max(Duration::from_millis(1500)) });
                }
            }
        }

        // conquistas do Xbox 360, uma de cada vez
        match session.as_ref() {
            Some(s) => while let Some(a) = s.rt.next_achievement() {
                self.achievements.push_back(AchievementNotice::new(&ctx, a));
            },
            None => self.achievements.clear(),
        }

        // Abrindo… (um quadro de carregamento antes da carga pesada)
        if self.sprites.is_none() {
            self.sprites = sprites::Sprites::load(&ctx, cfg.zeebo_icon_sheet.as_deref());
        }
        if let Some((path, title, color, frames, sys)) = self.pending_launch.as_mut() {
            *frames += 1;
            let f = *frames;
            draw_loading(&fg, &m, title, *color, *sys, self.sprites.as_ref(), self.t0.elapsed().as_secs_f64());
            if f >= 2 {
                out.push(Action::Launch(path.clone()));
            }
            ctx.request_repaint();
            return out;
        }

        if let Some(s) = session.as_mut() {
            // Em jogo: só o menu (overlay), FPS e avisos.
            if self.overlay.is_some() {
                let mut ov = self.overlay.take().unwrap();
                let (close, acts) = ov.frame(&fg, &m, s, cfg, &mut self.images, input, navs, &mut self.toasts, self.t0.elapsed().as_secs_f64());
                out.extend(acts);
                if !close {
                    self.overlay = Some(ov);
                }
            }
            if let Some((sys, born)) = self.badge {
                let age = born.elapsed().as_secs_f32();
                if age < BADGE_SECS {
                    draw_badge(&fg, &m, sys, self.sprites.as_ref(), age);
                    ctx.request_repaint();
                } else {
                    self.badge = None;
                }
            }
            if self.overlay.is_none() && cfg.show_shader_notice && s.rt.shader_busy() {
                let notice = tr("Aguarde, carregando.");
                let font = bold(m.px(24.0));
                let size = fg.layout_no_wrap(notice.into(), font.clone(), TEXT).size();
                let rect = Rect::from_min_size(
                    pos2(screen.left() + m.px(40.0), screen.bottom() - m.px(98.0)),
                    size + vec2(m.px(88.0), m.px(32.0)),
                );
                glass(&fg, &m, rect);
                let center = rect.left_center() + vec2(m.px(31.0), 0.0);
                let phase = self.t0.elapsed().as_secs_f32() * 4.5;
                for i in 0..10 {
                    let a = phase + i as f32 * std::f32::consts::TAU / 10.0;
                    fg.circle_filled(center + vec2(a.cos(), a.sin()) * m.px(10.0), m.px(2.8), with_alpha(ACCENT, 0.1 + i as f32 * 0.1));
                }
                fg.text(center + vec2(m.px(26.0), 0.0), Align2::LEFT_CENTER, notice, font, TEXT);
                ctx.request_repaint();
            }
            if let Some(notice) = self.achievements.front_mut() {
                let age = notice.born.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
                if age < ACHIEVEMENT_SECS {
                    notice.draw(&fg, &m, age);
                } else {
                    self.achievements.pop_front();
                }
                ctx.request_repaint();
            }
            let status = if cfg.show_fps {
                let fps = s.fps_counter.2;
                Some(if s.rt.fast_forward { format!("2× · {fps:.0} fps") } else { format!("{fps:.0} fps") })
            } else {
                s.rt.fast_forward.then(|| "2×".to_owned())
            };
            if let Some(status) = status {
                fg.text(pos2(screen.right() - m.px(24.0), screen.top() + m.px(18.0)), Align2::RIGHT_TOP, status, bold(m.px(22.0)), Color32::from_rgb(120, 255, 160));
            }
            self.draw_toasts(&fg, &m);
            return out;
        }

        // ---- Fora de jogo: telas do menu ----
        let t = self.t0.elapsed().as_secs_f64();
        let (ta, tb) = self.tint;
        let ka = ctx.animate_value_with_time(egui::Id::new("tint_r"), 0.0, 0.0);
        let _ = ka;
        background(&painter, &m, ta, tb, t);
        if cfg.retro_ui {
            if let Some(sp) = &self.sprites {
                sprites::mosaic(&painter, m.screen, sp, m.u, t, 0.075);
            }
            sprites::scanlines(&painter, m.screen, m.u, 0.16);
        }
        top_bar(&painter, &m, input, self.sprites.as_ref());

        if let Some(c) = &mut self.confirm {
            let mut done = None;
            for n in navs {
                match n {
                    Nav::Left | Nav::Right => c.sel ^= 1,
                    Nav::Accept => done = Some(c.sel == 0),
                    Nav::Back => done = Some(false),
                    _ => {}
                }
            }
            draw_confirm(&fg, &m, c);
            if let Some(yes) = done {
                if yes {
                    match c.yes {
                        ConfirmAction::Quit => out.push(Action::Quit),
                        ConfirmAction::CloseGame => out.push(Action::CloseGame),
                    }
                }
                self.confirm = None;
            }
            self.draw_toasts(&fg, &m);
            return out;
        }

        let mut scr = self.stack.pop().unwrap_or(Screen::Home);
        let mut keep = true;
        let mut push: Option<Screen> = None;
        match &mut scr {
            Screen::Home => self.home(&painter, &m, cfg, navs, &mut push, &mut out, &ctx),
            Screen::Games(g) => {
                keep = self.games(&painter, &m, g, cfg, navs, &mut push, &mut out, &ctx);
            }
            Screen::Browser(b) => {
                let r = b.frame(&painter, &m, cfg, navs, &ctx);
                match r {
                    browser::BrowserResult::None => {}
                    browser::BrowserResult::Close => keep = false,
                    browser::BrowserResult::Open(p) => {
                        let title = crate::detect::clean_title(&p);
                        let color = crate::detect::detect(&p).map(|d| rgb(d.system.info().color)).unwrap_or(ACCENT);
                        cfg.last_browse = p.parent().map(|d| d.to_path_buf());
                        out.push(Action::SaveConfig);
                        self.request_launch(p, title, color);
                    }
                    browser::BrowserResult::Picked(target, dir) => {
                        settings::apply_pick(cfg, &target, dir);
                        out.push(Action::SaveConfig);
                        self.lib.rescan(cfg);
                        self.toast(tr("Pasta adicionada"));
                        keep = false;
                    }
                }
            }
            Screen::Folders(f) => {
                let r = f.frame(&painter, &m, cfg, &self.lib, navs);
                match r {
                    settings::FoldersResult::None => {}
                    settings::FoldersResult::Close => keep = false,
                    settings::FoldersResult::Browse(target) => push = Some(Screen::Browser(browser::BrowserState::pick(target, cfg))),
                    settings::FoldersResult::Changed => {
                        out.push(Action::SaveConfig);
                        self.lib.rescan(cfg);
                    }
                }
            }
            Screen::Settings(s) => {
                let r = s.frame(&painter, &m, cfg, navs);
                match r {
                    settings::SettingsResult::None => {}
                    settings::SettingsResult::Close => keep = false,
                    settings::SettingsResult::Changed => out.push(Action::SaveConfig),
                    settings::SettingsResult::Fullscreen => out.push(Action::ToggleFullscreen),
                    settings::SettingsResult::Rescan => {
                        self.lib.rescan(cfg);
                        self.toast(tr("Procurando jogos nas pastas…"));
                    }
                    settings::SettingsResult::Folders => push = Some(Screen::Folders(settings::FoldersState::new())),
                    settings::SettingsResult::Scrape => {
                        push = Some(Screen::Catalog(catalog::State::new(catalog::Scope::Library)));
                    }
                }
            }
            Screen::Catalog(state) => {
                match state.frame(&painter, &m, &self.lib, scanned || catalog_changed, navs, self.scrape.as_ref(), self.scrape_result.as_ref()) {
                    catalog::Outcome::None => {}
                    catalog::Outcome::Back => keep = false,
                    catalog::Outcome::Cancel => {
                        if let Some(search) = &self.scrape {
                            search.job.cancel();
                            self.toast(tr("Cancelando busca…"));
                        }
                    }
                    catalog::Outcome::Start(items) => {
                        let targets = state.scope.targets(&self.lib, items);
                        if !targets.is_empty() {
                            match crate::scrape::Job::start(targets) {
                                Ok(job) => self.scrape = Some(catalog::Active { scope: state.scope.clone(), job }),
                                Err(error) => {
                                    log::warn!("catálogo: {error}");
                                    self.toast(tr("Não foi possível iniciar a busca."));
                                }
                            }
                        }
                    }
                }
            }
            Screen::XboxContent(state) => keep = state.frame(&painter, &m, cfg, navs, &mut out),
        }
        if keep {
            self.stack.push(scr);
        }
        if let Some(p) = push {
            self.stack.push(p);
        }
        if self.stack.is_empty() {
            self.stack.push(Screen::Home);
        }
        self.draw_toasts(&fg, &m);
        ctx.request_repaint();
        out
    }

    fn set_tint(&mut self, ctx: &egui::Context, a: Color32, b: Color32) {
        // transição suave da cor de fundo
        let k = ctx.animate_value_with_time(egui::Id::new("tint_k"), 1.0, 0.0);
        let _ = k;
        self.tint.0 = lerp_color(self.tint.0, a, 0.08);
        self.tint.1 = lerp_color(self.tint.1, b, 0.08);
    }

    // -----------------------------------------------------------------------
    // Início
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn home(&mut self, p: &egui::Painter, m: &Metrics, cfg: &mut Config, navs: &[Nav], push: &mut Option<Screen>, out: &mut Vec<Action>, ctx: &egui::Context) {
        let recents: Vec<crate::config::Recent> = cfg.recents.iter().filter(|r| r.path.exists()).take(12).cloned().collect();
        let systems = home_systems(&self.lib);
        let actions: [(&str, &str); 4] = [(IC_OPEN, tr("Abrir jogo")), (IC_LIBRARY, tr("Pastas de jogos")), (IC_SETTINGS, tr("Configurações")), (IC_POWER, tr("Sair"))];
        let rows_len = [systems.len(), recents.len(), actions.len()];
        let h = &mut self.home;
        let mut wrapped = false;
        if rows_len[h.row] == 0 {
            h.focus_systems();
        }
        for n in navs {
            match n {
                Nav::Up | Nav::Down => h.step(*n, &rows_len),
                Nav::Left | Nav::Right if h.row == SYSTEMS_ROW => {
                    let col = &mut h.col[SYSTEMS_ROW];
                    let next = system_step(*n, *col, systems.len());
                    wrapped |= col.abs_diff(next) > 1;
                    *col = next;
                }
                Nav::Left => h.col[h.row] = h.col[h.row].saturating_sub(1),
                Nav::Right => h.col[h.row] = (h.col[h.row] + 1).min(rows_len[h.row].saturating_sub(1)),
                Nav::PageLeft => h.col[h.row] = h.col[h.row].saturating_sub(5),
                Nav::PageRight => h.col[h.row] = (h.col[h.row] + 5).min(rows_len[h.row].saturating_sub(1)),
                Nav::ActionY => *push = Some(Screen::Browser(browser::BrowserState::open_game(cfg))),
                Nav::Start => *push = Some(Screen::Settings(settings::SettingsState::new())),
                Nav::Select if h.row == SYSTEMS_ROW => {
                    if let Some(&system) = systems.get(h.col[SYSTEMS_ROW]) {
                        *push = Some(Screen::Catalog(catalog::State::new(catalog::Scope::System(system))));
                    }
                }
                Nav::Back => self.confirm = Some(Confirm { text: tr("Sair do Fliperama?").into(), yes: ConfirmAction::Quit, sel: 1 }),
                Nav::Accept => match h.row {
                    SYSTEMS_ROW => {
                        if let Some(s) = systems.get(h.col[SYSTEMS_ROW]) {
                            *push = Some(Screen::Games(GamesState { sys: *s, sel: 0, scroll: 0.0, art: 0, letters: None }));
                        }
                    }
                    RECENTS_ROW => {
                        if let Some(r) = recents.get(h.col[RECENTS_ROW]) {
                            let color = System::from_id(&r.system).map(|s| rgb(s.info().color)).unwrap_or(ACCENT);
                            self.pending_launch = Some((r.path.clone(), r.title.clone(), color, 0, System::from_id(&r.system)));
                        }
                    }
                    _ => match h.col[SHORTCUTS_ROW] {
                        0 => *push = Some(Screen::Browser(browser::BrowserState::open_game(cfg))),
                        1 => *push = Some(Screen::Folders(settings::FoldersState::new())),
                        2 => *push = Some(Screen::Settings(settings::SettingsState::new())),
                        _ => self.confirm = Some(Confirm { text: tr("Sair do Fliperama?").into(), yes: ConfirmAction::Quit, sel: 1 }),
                    },
                },
                _ => {}
            }
        }
        let h = &mut self.home;
        for r in 0..3 {
            h.col[r] = h.col[r].min(rows_len[r].saturating_sub(1));
        }
        let (row, col) = (h.row, h.col);
        // cor de fundo segue o foco
        let (ta, tb) = match row {
            SYSTEMS_ROW => systems.get(col[SYSTEMS_ROW]).map(|s| (rgb(s.info().color), rgb(s.info().color2))).unwrap_or((ACCENT2, ACCENT)),
            RECENTS_ROW => recents.get(col[RECENTS_ROW]).and_then(|r| System::from_id(&r.system)).map(|s| (rgb(s.info().color), rgb(s.info().color2))).unwrap_or((ACCENT2, ACCENT)),
            _ => (ACCENT2, ACCENT),
        };
        self.set_tint(ctx, ta, tb);

        let left = m.screen.left() + m.px(80.0);
        let width = m.screen.width() - m.px(160.0);
        let mut y = m.screen.top() + m.px(150.0);
        // rolagem vertical: mantém a linha em foco visível
        let row_heights = [m.px(390.0), if recents.is_empty() { 0.0 } else { m.px(296.0) }, m.px(118.0)];
        let focus_top: f32 = row_heights[..row].iter().sum();
        let avail = m.screen.height() - m.px(260.0);
        let target_v = (focus_top + row_heights[row] - avail).max(0.0);
        let vs = ctx.animate_value_with_time(egui::Id::new("home_v"), target_v, 0.22);
        y -= vs;

        // --- Sistemas ---
        p.text(pos2(left, y), Align2::LEFT_TOP, tr("Sistemas"), bold(m.px(30.0)), TEXT);
        if self.lib.scanning {
            p.text(pos2(left + m.px(150.0), y + m.px(8.0)), Align2::LEFT_TOP, tr("procurando jogos…"), regular(m.px(20.0)), MUTED);
        }
        let cy = y + m.px(58.0);
        let (cw, ch) = (m.px(250.0), m.px(290.0));
        let gap = m.px(30.0);
        let target = scroll_target(col[SYSTEMS_ROW], cw + gap, width, systems.len());
        let sx = ctx.animate_value_with_time(egui::Id::new("home_systems"), target, if wrapped { 0.0 } else { 0.25 });
        let clip = Rect::from_min_max(pos2(m.screen.left(), cy - m.px(40.0)), pos2(m.screen.right(), cy + ch + m.px(60.0)));
        let pc = p.with_clip_rect(clip);
        for (i, s) in systems.iter().enumerate() {
            let x = left + i as f32 * (cw + gap) - sx;
            if x > m.screen.right() || x + cw < m.screen.left() {
                continue;
            }
            let info = s.info();
            let foc = ctx.animate_bool_with_time(egui::Id::new(("sys", i)), row == SYSTEMS_ROW && col[SYSTEMS_ROW] == i, 0.15);
            let rect = Rect::from_min_size(pos2(x, cy), vec2(cw, ch));
            let rr = card(&pc, m, rect, rgb(info.color2), foc);
            // degradê na cor do console, com os MESMOS cantos arredondados do cartão
            let inner = pc.with_clip_rect(rr.intersect(clip));
            let rad = m.px(18.0);
            rounded_vgradient(&inner, rr, [rad; 4], rgb(info.color), rgb(info.color2));
            // brilho suave no topo (também arredondado)
            let sheen = Rect::from_min_max(rr.min, pos2(rr.right(), rr.top() + rr.height() * 0.5));
            rounded_vgradient(&inner, sheen, [rad, rad, 0.0, 0.0], Color32::from_white_alpha(22), Color32::TRANSPARENT);
            // console em pixel art (escala inteira, nítido), com sombra de pixel
            if let Some(sp) = &self.sprites {
                let sz = sprites::snap(rr.width() * 0.52);
                let unit = (sz / 32.0).max(1.0);
                // em foco, o console "flutua" de leve (animação em degraus de pixel)
                let bob = if foc > 0.5 { ((self.t0.elapsed().as_secs_f64() * 4.0).sin().abs() as f32 * 2.0).round() * unit } else { 0.0 };
                let ir = Rect::from_center_size(pos2(rr.center().x, rr.top() + rr.height() * 0.42 - bob), vec2(sz, sz));
                // halo suave atrás do ícone
                glow(&inner, ir.center(), (sz * 0.75, sz * 0.6), Color32::from_white_alpha(26));
                sp.draw(&inner, ir.translate(vec2(unit * 2.0, unit * 2.0 + bob)), sprites::system_icon(*s), Color32::from_black_alpha(95));
                sp.draw(&inner, ir, sprites::system_icon(*s), Color32::WHITE);
            } else {
                inner.text(pos2(rr.right() - m.px(18.0), rr.top() + rr.height() * 0.44), Align2::RIGHT_CENTER, abbrev(*s), bold(m.px(80.0)), Color32::from_white_alpha(24));
            }
            inner.rect_stroke(rr, CornerRadius::from(rad), egui::Stroke::new(m.px(1.0), Color32::from_white_alpha(34)), egui::StrokeKind::Inside);
            // contagem: só aparece quando já se sabe quantos jogos há
            let n = self.lib.count(*s);
            let known = self.scanned_once || !self.lib.scanning || n > 0;
            if known {
                let count = localized(if n == 1 { "{} jogo" } else { "{} jogos" }, &[&n]);
                let pill = inner.layout_no_wrap(count, bold(m.px(16.0)), Color32::WHITE);
                let pr = Rect::from_min_size(pos2(rr.left() + m.px(16.0), rr.top() + m.px(16.0)), pill.size() + vec2(m.px(22.0), m.px(12.0)));
                inner.rect_filled(pr, CornerRadius::from(pr.height() / 2.0), Color32::from_black_alpha(80));
                inner.galley(pr.center() - pill.size() / 2.0, pill, Color32::WHITE);
            }
            text_fit(&inner, pos2(rr.left() + m.px(20.0), rr.bottom() - m.px(58.0)), Align2::LEFT_CENTER, info.name, bold(m.px(28.0)), Color32::WHITE, rr.width() - m.px(36.0));
            inner.text(pos2(rr.left() + m.px(20.0), rr.bottom() - m.px(26.0)), Align2::LEFT_CENTER, format!("{} · {}", tr(info.maker), info.year), regular(m.px(18.0)), Color32::from_white_alpha(190));
        }
        y += row_heights[SYSTEMS_ROW];

        // --- Continuar jogando ---
        if !recents.is_empty() {
            p.text(pos2(left, y), Align2::LEFT_TOP, tr("Continuar jogando"), bold(m.px(30.0)), TEXT);
            let cy = y + m.px(58.0);
            let (cw, ch) = (m.px(328.0), m.px(184.5));
            let gap = m.px(30.0);
            let target = scroll_target(col[RECENTS_ROW], cw + gap, width + gap, recents.len());
            let sx = ctx.animate_value_with_time(egui::Id::new("home_recents"), target, 0.25);
            let clip = Rect::from_min_max(pos2(m.screen.left(), cy - m.px(40.0)), pos2(m.screen.right(), cy + ch + m.px(70.0)));
            let pc = p.with_clip_rect(clip);
            for (i, r) in recents.iter().enumerate() {
                let x = left + i as f32 * (cw + gap) - sx;
                if x > m.screen.right() || x + cw < m.screen.left() {
                    continue;
                }
                let foc = ctx.animate_bool_with_time(egui::Id::new(("rec", i)), row == RECENTS_ROW && col[RECENTS_ROW] == i, 0.15);
                let rect = Rect::from_min_size(pos2(x, cy), vec2(cw, ch));
                let sys = System::from_id(&r.system);
                let base = sys.map(|s| rgb(s.info().color2)).unwrap_or(PANEL);
                let rr = card(&pc, m, rect, base, foc);
                let thumb = crate::paths::thumb_path(&r.system, &r.title);
                let img = if thumb.exists() { Some(thumb) } else { self.lib.find(&r.path).and_then(|g| g.image.clone()) };
                let tex = img.as_ref().and_then(|ip| self.images.get(ip));
                if let Some(tex) = tex {
                    image_rounded(&pc, &tex, rr, m.px(18.0), Color32::WHITE);
                } else if let Some(s) = sys {
                    // sem captura nem capa: degradê do sistema + console em pixel art
                    let info = s.info();
                    rounded_vgradient(&pc, rr, [m.px(18.0); 4], rgb(info.color), rgb(info.color2));
                    if let Some(sp) = &self.sprites {
                        let sz = sprites::snap(rr.height() * 0.5);
                        let ir = Rect::from_center_size(pos2(rr.center().x, rr.top() + rr.height() * 0.40), vec2(sz, sz));
                        sp.draw_shadowed(&pc, ir, sprites::system_icon(s), (sz / 16.0).round());
                    }
                }
                // degradê para legibilidade
                let shade = Rect::from_min_max(pos2(rr.left(), rr.bottom() - rr.height() * 0.55), rr.max);
                rounded_vgradient(&pc, shade, [0.0, 0.0, m.px(18.0), m.px(18.0)], Color32::TRANSPARENT, Color32::from_black_alpha(215));
                text_fit(&pc, pos2(rr.left() + m.px(20.0), rr.bottom() - m.px(52.0)), Align2::LEFT_CENTER, &r.title, bold(m.px(23.0)), Color32::WHITE, rr.width() - m.px(40.0));
                let sub = format!("{} · {}", sys.map(|s| s.info().name).unwrap_or(""), ago(r.when));
                pc.text(pos2(rr.left() + m.px(20.0), rr.bottom() - m.px(22.0)), Align2::LEFT_CENTER, sub, regular(m.px(18.0)), Color32::from_white_alpha(200));
            }
            y += row_heights[RECENTS_ROW];
        }

        // --- Atalhos ---
        let mut x = left;
        for (i, (ic, label)) in actions.iter().enumerate() {
            let foc = ctx.animate_bool_with_time(egui::Id::new(("act", i)), row == SHORTCUTS_ROW && col[SHORTCUTS_ROW] == i, 0.15);
            let g = p.layout_no_wrap(label.to_string(), bold(m.px(24.0)), TEXT);
            let w = g.size().x + m.px(100.0);
            let rect = Rect::from_min_size(pos2(x, y + m.px(10.0)), vec2(w, m.px(76.0)));
            let rr = card(p, m, rect, Color32::from_rgb(26, 28, 40), foc);
            p.text(pos2(rr.left() + m.px(28.0), rr.center().y), Align2::LEFT_CENTER, *ic, icons(m.px(26.0)), if foc > 0.5 { ACCENT } else { MUTED });
            p.galley(pos2(rr.left() + m.px(70.0), rr.center().y - g.size().y / 2.0), g, TEXT);
            x += w + m.px(26.0);
        }

        let mut actions = vec![("A", tr("Abrir")), ("Y", tr("Abrir jogo")), ("START", tr("Configurações")), ("B", tr("Sair"))];
        if row == SYSTEMS_ROW { actions.insert(1, ("SELECT", tr("Capas do sistema"))); }
        hints(p, m, &actions);
        let _ = out;
    }

    // -----------------------------------------------------------------------
    // Lista de jogos de um sistema
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn games(&mut self, p: &egui::Painter, m: &Metrics, g: &mut GamesState, cfg: &mut Config, navs: &[Nav], push: &mut Option<Screen>, out: &mut Vec<Action>, ctx: &egui::Context) -> bool {
        let info = g.sys.info();
        self.set_tint(ctx, rgb(info.color), rgb(info.color2));
        let games: Vec<library::Game> = self.lib.games(g.sys).to_vec();
        let n = games.len();
        // a biblioteca pode ter encolhido desde o último quadro (nova busca)
        g.sel = g.sel.min(n.saturating_sub(1));
        if n == 0 { g.letters = None; }
        let previous_selection = g.sel;
        let mut keep = true;
        let mut wrapped = false;
        for nav in navs {
            if let Some(picker) = &mut g.letters {
                match picker.input(*nav, &games) {
                    letters::Outcome::Stay => continue,
                    letters::Outcome::Close => {}
                    letters::Outcome::Artwork => g.art = g.art.wrapping_add(1),
                    letters::Outcome::Jump(index) => {
                        g.sel = index;
                        wrapped = true;
                    }
                }
                g.letters = None;
                break;
            }
            match nav {
                Nav::Up | Nav::Down => {
                    let next = nav.step_in_list(g.sel, n);
                    wrapped |= g.sel.abs_diff(next) > 1;
                    g.sel = next;
                }
                Nav::PageLeft | Nav::PageRight => {
                    g.sel = library::jump_group(&games, g.sel, *nav == Nav::PageRight);
                }
                Nav::Left => g.sel = g.sel.saturating_sub(10),
                Nav::Right => g.sel = (g.sel + 10).min(n.saturating_sub(1)),
                Nav::Start if n > 0 => g.letters = Some(letters::Picker::new(&games, g.sel)),
                Nav::Select => {
                    if let Some(gm) = games.get(g.sel) {
                        *push = Some(Screen::Catalog(catalog::State::new(catalog::Scope::Game(g.sys, gm.path.clone()))));
                    }
                }
                Nav::ActionX => {
                    if let Some(gm) = games.get(g.sel) {
                        cfg.toggle_favorite(gm.path.clone());
                        out.push(Action::SaveConfig);
                        self.toast(if cfg.is_favorite(&gm.path) { tr("Adicionado aos favoritos") } else { tr("Removido dos favoritos") });
                    }
                }
                Nav::Accept => {
                    if let Some(gm) = games.get(g.sel) {
                        self.pending_launch = Some((gm.path.clone(), gm.name.clone(), rgb(info.color), 0, Some(g.sys)));
                    } else {
                        *push = Some(Screen::Folders(settings::FoldersState::for_system(g.sys)));
                    }
                }
                Nav::ActionY if g.sys == System::Xbox360 && n > 0 => {
                    let game = &games[g.sel];
                    *push = Some(Screen::XboxContent(xbox::State::new(game.path.clone(), game.name.clone())));
                }
                Nav::ActionY => *push = Some(Screen::Browser(browser::BrowserState::open_game(cfg))),
                Nav::Back => keep = false,
                _ => {}
            }
        }
        if g.sel != previous_selection { g.art = 0; }
        let left = m.screen.left() + m.px(80.0);
        let top = m.screen.top() + m.px(118.0);
        // ícone do console à esquerda, centralizado no bloco título + subtítulo
        let icon_sz = sprites::snap(m.px(96.0));
        let mut tx = left;
        if let Some(sp) = &self.sprites {
            let block_mid = top + m.px(48.0);
            let r = Rect::from_min_size(pos2(left - m.px(6.0), block_mid - icon_sz / 2.0), vec2(icon_sz, icon_sz));
            sp.draw_shadowed(p, r, sprites::system_icon(g.sys), (icon_sz / 16.0).round());
            tx += icon_sz + m.px(20.0);
        }
        p.text(pos2(tx, top), Align2::LEFT_TOP, info.name, bold(m.px(52.0)), TEXT);
        let sub = localized(if n == 1 { "{} jogo" } else { "{} jogos" }, &[&n]);
        p.text(pos2(tx, top + m.px(66.0)), Align2::LEFT_TOP, format!("{} · {} · {}", tr(info.maker), info.year, sub), regular(m.px(22.0)), MUTED);

        if n == 0 {
            let r = Rect::from_min_size(pos2(left, top + m.px(150.0)), vec2(m.px(900.0), m.px(260.0)));
            glass(p, m, r);
            p.text(pos2(r.left() + m.px(40.0), r.top() + m.px(50.0)), Align2::LEFT_TOP, if self.lib.scanning { tr("Procurando jogos…") } else { tr("Nenhum jogo encontrado") }, bold(m.px(34.0)), TEXT);
            text_wrap(p, pos2(r.left() + m.px(40.0), r.top() + m.px(110.0)), tr("Adicione a pasta onde ficam os jogos deste sistema. Também dá para abrir qualquer arquivo pelo explorador."), regular(m.px(23.0)), MUTED, r.width() - m.px(80.0), 3);
            hints(p, m, &[("A", tr("Adicionar pasta")), ("Y", tr("Abrir jogo")), ("B", tr("Voltar"))]);
            return keep;
        }
        g.sel = g.sel.min(n - 1);
        // lista
        let list = Rect::from_min_max(pos2(left - m.px(10.0), top + m.px(130.0)), pos2(left + m.px(820.0), m.screen.bottom() - m.px(100.0)));
        let row_h = m.px(62.0);
        let visible = (list.height() / row_h).floor().max(1.0);
        let target = (g.sel as f32 - (visible / 2.0 - 0.5)).clamp(0.0, (n as f32 - visible).max(0.0)) * row_h;
        g.scroll = ctx.animate_value_with_time(egui::Id::new(("gl_scroll", info.id)), target, if wrapped { 0.0 } else { 0.18 });
        let pl = p.with_clip_rect(list.expand2(vec2(m.px(20.0), 0.0)));
        let first = (g.scroll / row_h).floor() as usize;
        for i in first..(first + visible as usize + 2).min(n) {
            let y = list.top() + i as f32 * row_h - g.scroll;
            let r = Rect::from_min_size(pos2(list.left(), y), vec2(list.width(), row_h - m.px(6.0)));
            let foc = ctx.animate_bool_with_time(egui::Id::new(("gl", info.id, i)), i == g.sel, 0.12);
            let gm = &games[i];
            let fav = cfg.is_favorite(&gm.path);
            let val = if gm.year.is_empty() { None } else { Some(gm.year.as_str()) };
            list_row(&pl, m, r, &gm.name, val, foc, if fav { Some(IC_STAR) } else { None });
        }
        // barra de rolagem
        if n as f32 > visible {
            let track = Rect::from_min_max(pos2(list.right() + m.px(18.0), list.top()), pos2(list.right() + m.px(22.0), list.bottom()));
            p.rect_filled(track, CornerRadius::from(m.px(2.0)), Color32::from_white_alpha(20));
            let hh = (visible / n as f32 * track.height()).max(m.px(30.0));
            let yy = track.top() + (g.scroll / (n as f32 * row_h - visible * row_h).max(1.0)) * (track.height() - hh);
            p.rect_filled(Rect::from_min_size(pos2(track.left(), yy), vec2(track.width(), hh)), CornerRadius::from(m.px(2.0)), with_alpha(Color32::WHITE, 0.5));
        }
        // painel de detalhes
        let gm = &games[g.sel];
        let panel = Rect::from_min_max(pos2(left + m.px(880.0), top + m.px(20.0)), pos2(m.screen.right() - m.px(80.0), m.screen.bottom() - m.px(100.0)));
        let img_r = Rect::from_min_size(panel.min, vec2(panel.width(), panel.height() * 0.55));
        let images = std::iter::once(gm.image.as_ref()).chain(gm.artwork.iter().map(Option::as_ref));
        let gallery: Vec<_> = images.zip(crate::scrape::ARTWORKS)
            .filter_map(|(image, (_, _, label))| image.map(|path| (path, label)))
            .collect();
        let artwork = (0..gallery.len()).find_map(|offset| {
            let (path, label) = gallery[(g.art % gallery.len() + offset) % gallery.len()];
            self.images.get(path).map(|texture| (texture, label))
        });
        if let Some((tex, label)) = artwork {
            let [w, h] = tex.size();
            let s = (img_r.width() / w as f32).min(img_r.height() / h as f32);
            let dst = Rect::from_center_size(img_r.center(), vec2(w as f32 * s, h as f32 * s));
            shadow(p, dst, m.px(16.0), m.px(26.0), 0.6);
            image_rounded(p, &tex, dst, m.px(16.0), Color32::WHITE);
            if gallery.len() > 1 {
                p.text(img_r.center_bottom(), Align2::CENTER_TOP, crate::i18n::tr(label), regular(m.px(16.0)), MUTED);
            }
        } else {
            let r = Rect::from_center_size(img_r.center(), vec2(img_r.height() * 1.2, img_r.height() * 0.8));
            let rr = card(p, m, r, rgb(info.color2), 0.0);
            rounded_vgradient(p, rr, [m.px(18.0); 4], rgb(info.color), rgb(info.color2));
            if let Some(sp) = &self.sprites {
                let sz = sprites::snap(rr.height() * 0.62);
                let ir = Rect::from_center_size(rr.center(), vec2(sz, sz));
                sp.draw_shadowed(p, ir, sprites::system_icon(g.sys), (sz / 16.0).round());
            } else {
                p.text(rr.center(), Align2::CENTER_CENTER, abbrev(g.sys), bold(m.px(110.0)), Color32::from_white_alpha(60));
            }
            p.rect_stroke(rr, CornerRadius::from(m.px(18.0)), egui::Stroke::new(m.px(1.0), Color32::from_white_alpha(34)), egui::StrokeKind::Inside);
        }
        let mut y = img_r.bottom() + m.px(30.0);
        let tg = p.layout(gm.name.clone(), bold(m.px(36.0)), TEXT, panel.width());
        let th = tg.size().y.min(m.px(96.0));
        p.with_clip_rect(Rect::from_min_size(pos2(panel.left(), y), vec2(panel.width(), th + m.px(4.0)))).galley(pos2(panel.left(), y), tg, TEXT);
        y += th + m.px(12.0);
        let mut meta: Vec<String> = Vec::new();
        for s in [&gm.year, &gm.developer, &gm.genre] {
            if !s.is_empty() {
                meta.push(library::pretty_case(s));
            }
        }
        if !gm.players.is_empty() {
            let template = if gm.players == "1" { "{} jogador" } else { "{} jogadores" };
            meta.push(localized(template, &[&gm.players]));
        }
        if !meta.is_empty() {
            text_fit(p, pos2(panel.left(), y), Align2::LEFT_TOP, &meta.join("  ·  "), regular(m.px(21.0)), ACCENT, panel.width());
            y += m.px(40.0);
        }
        if !gm.desc.is_empty() {
            let lines = ((panel.bottom() - y) / m.px(30.0)).floor().max(1.0) as usize;
            text_wrap(p, pos2(panel.left(), y), &library::pretty_desc(&gm.desc), regular(m.px(21.0)), Color32::from_rgb(196, 200, 214), panel.width(), lines);
        } else {
            text_fit(p, pos2(panel.left(), y), Align2::LEFT_TOP, info.name, regular(m.px(21.0)), MUTED, panel.width());
        }
        let mut actions = vec![("A", tr("Jogar")), ("X", tr("Favorito")), ("SELECT", tr("Capas e informações")), ("LB", tr("Letra anterior")), ("RB", tr("Próxima letra")), ("B", tr("Voltar"))];
        if g.sys == System::Xbox360 { actions.insert(3, ("Y", tr("Patches e atualizações"))); }
        actions.insert(2, ("START", tr("Ir para letra")));
        if let Some(picker) = &g.letters {
            picker.draw(p, m, &games, gallery.len() > 1);
        } else {
            hints(p, m, &actions);
        }
        keep
    }

    fn draw_toasts(&mut self, p: &egui::Painter, m: &Metrics) {
        let now = Instant::now();
        self.toasts.retain(|t| now.duration_since(t.born) < t.ttl);
        let mut y = m.screen.bottom() - m.px(if self.achievements.is_empty() { 120.0 } else { 250.0 });
        for t in self.toasts.iter().rev().take(4) {
            let age = now.duration_since(t.born).as_secs_f32();
            let left = (t.ttl.as_secs_f32() - age).max(0.0);
            let a = (age / 0.18).min(1.0).min(left / 0.3).clamp(0.0, 1.0);
            let g = p.layout_no_wrap(t.text.clone(), bold(m.px(23.0)), with_alpha(Color32::WHITE, a));
            let r = Rect::from_center_size(pos2(m.screen.center().x, y - (1.0 - a) * m.px(12.0)), g.size() + vec2(m.px(48.0), m.px(26.0)));
            shadow(p, r, r.height() / 2.0, m.px(14.0), 0.5 * a);
            p.rect_filled(r, CornerRadius::from(r.height() / 2.0), with_alpha(Color32::from_rgb(28, 30, 44), 0.95 * a));
            p.rect_stroke(r, CornerRadius::from(r.height() / 2.0), egui::Stroke::new(m.px(1.5), with_alpha(ACCENT, 0.6 * a)), egui::StrokeKind::Inside);
            p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
            y -= r.height() + m.px(12.0);
        }
    }
}

/// Deslocamento horizontal para manter o item `i` visível com folga.
fn scroll_target(i: usize, step: f32, width: f32, n: usize) -> f32 {
    let total = n as f32 * step;
    if total <= width {
        return 0.0;
    }
    // mantém o item em foco perto do centro (estilo carrossel)
    let x = i as f32 * step;
    let max = total - width;
    (x - (width - step) * 0.5).clamp(0.0, max.max(0.0))
}

fn top_bar(p: &egui::Painter, m: &Metrics, input: &Input, sp: Option<&sprites::Sprites>) {
    let y = m.screen.top() + m.px(64.0);
    let mut x = m.screen.left() + m.px(80.0);
    if let Some(sp) = sp {
        // gabinete de fliperama ao lado da marca
        let sz = sprites::snap(m.px(64.0));
        sp.draw_shadowed(p, Rect::from_min_size(pos2(x - m.px(4.0), y - sz / 2.0), vec2(sz, sz)), sprites::ARCADE_CABINET, (sz / 16.0).round());
        x += sz + m.px(10.0);
    }
    // marca
    let r = p.text(pos2(x, y), Align2::LEFT_CENTER, "FLIPERAMA", bold(m.px(34.0)), TEXT);
    hgradient(p, Rect::from_min_size(pos2(r.left(), r.bottom() + m.px(4.0)), vec2(r.width() * 0.42, m.px(4.0))), ACCENT, ACCENT2);
    // relógio + controles
    let rx = m.screen.right() - m.px(80.0);
    let cr = p.text(pos2(rx, y), Align2::RIGHT_CENTER, local_clock(), bold(m.px(30.0)), TEXT);
    let pads = input.connected_names().len();
    let label = if pads == 0 {
        tr("sem controle").into()
    } else {
        localized(if pads == 1 { "{} controle" } else { "{} controles" }, &[&pads])
    };
    let lr = p.text(pos2(cr.left() - m.px(36.0), y), Align2::RIGHT_CENTER, label, regular(m.px(20.0)), MUTED);
    p.text(pos2(lr.left() - m.px(12.0), y), Align2::RIGHT_CENTER, IC_GAME, icons(m.px(24.0)), if pads > 0 { Color32::from_rgb(120, 230, 150) } else { MUTED });
}

const BADGE_SECS: f32 = 2.0;

/// Selo no canto superior esquerdo: ícone e nome do sistema, entra deslizando
/// e some sozinho.
fn draw_badge(p: &egui::Painter, m: &Metrics, sys: System, sp: Option<&sprites::Sprites>, age: f32) {
    let a = (age / 0.25).min((BADGE_SECS - age) / 0.4).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - a).powi(3);
    let info = sys.info();
    let h = m.px(128.0);
    let icon = sprites::snap(m.px(96.0));
    let name = p.layout_no_wrap(info.name.to_string(), bold(m.px(34.0)), Color32::WHITE);
    let sub = format!("{} · {}", tr(info.maker), info.year);
    let subg = p.layout_no_wrap(sub.clone(), regular(m.px(20.0)), MUTED);
    let w = m.px(28.0) + icon + m.px(22.0) + name.size().x.max(subg.size().x) + m.px(34.0);
    let x = m.screen.left() + m.px(48.0) - (1.0 - ease) * m.px(40.0);
    let r = Rect::from_min_size(pos2(x, m.screen.top() + m.px(44.0)), vec2(w, h));
    shadow(p, r, m.px(22.0), m.px(18.0), 0.55 * a);
    p.rect_filled(r, CornerRadius::from(m.px(22.0)), with_alpha(Color32::from_rgb(16, 18, 28), 0.92 * a));
    p.rect_stroke(r, CornerRadius::from(m.px(22.0)), egui::Stroke::new(m.px(1.5), with_alpha(rgb(info.color), 0.8 * a)), egui::StrokeKind::Inside);
    // faixa com a cor do sistema à esquerda
    let bar = Rect::from_min_size(pos2(r.left() + m.px(10.0), r.top() + m.px(22.0)), vec2(m.px(5.0), h - m.px(44.0)));
    p.rect_filled(bar, CornerRadius::from(m.px(3.0)), with_alpha(rgb(info.color), a));
    let ir = Rect::from_center_size(pos2(r.left() + m.px(28.0) + icon / 2.0, r.center().y), vec2(icon, icon));
    match sp {
        Some(sp) => {
            sp.draw(p, ir.translate(vec2((icon / 16.0).round(), (icon / 16.0).round())), sprites::system_icon(sys), Color32::from_black_alpha((110.0 * a) as u8));
            sp.draw(p, ir, sprites::system_icon(sys), Color32::from_white_alpha((255.0 * a) as u8));
        }
        None => {
            p.text(ir.center(), Align2::CENTER_CENTER, abbrev(sys), bold(m.px(26.0)), with_alpha(Color32::WHITE, a));
        }
    }
    let tx = ir.right() + m.px(22.0);
    p.text(pos2(tx, r.center().y - m.px(4.0)), Align2::LEFT_BOTTOM, info.name, bold(m.px(34.0)), with_alpha(Color32::WHITE, a));
    p.text(pos2(tx, r.center().y + m.px(4.0)), Align2::LEFT_TOP, sub, regular(m.px(20.0)), with_alpha(MUTED, a));
}

fn draw_loading(p: &egui::Painter, m: &Metrics, title: &str, color: Color32, sys: Option<System>, sp: Option<&sprites::Sprites>, t: f64) {
    let r = m.screen;
    vgradient(p, r, Color32::from_rgb(8, 9, 14), Color32::from_rgb(2, 2, 4));
    glow(p, r.center(), (r.width() * 0.45, r.height() * 0.5), with_alpha(color, 0.35));
    if let (Some(sp), Some(s)) = (sp, sys) {
        // console em pixel art "pulando" acima do título
        let sz = sprites::snap(m.px(192.0));
        let unit = (sz / 32.0).max(1.0);
        let bob = ((t * 6.0).sin().abs() as f32 * 3.0).round() * unit;
        let ir = Rect::from_center_size(pos2(r.center().x, r.center().y - m.px(170.0) - bob), vec2(sz, sz));
        // sombra no "chão"
        p.add(egui::epaint::RectShape::filled(
            Rect::from_center_size(pos2(r.center().x, r.center().y - m.px(170.0) + sz / 2.0 + unit * 2.0), vec2(sz * 0.7 - bob * 2.0, unit * 3.0)),
            CornerRadius::from(unit * 1.5),
            Color32::from_black_alpha(120),
        ));
        sp.draw(p, ir, sprites::system_icon(s), Color32::WHITE);
    }
    sprites::scanlines(p, r, m.u, 0.18);
    p.text(pos2(r.center().x, r.center().y - m.px(20.0)), Align2::CENTER_BOTTOM, title, bold(m.px(44.0)), TEXT);
    p.text(pos2(r.center().x, r.center().y + m.px(10.0)), Align2::CENTER_TOP, tr("Abrindo…"), regular(m.px(24.0)), MUTED);
    // indicador giratório
    let c = pos2(r.center().x, r.center().y + m.px(110.0));
    for k in 0..10 {
        let a = (k as f64 / 10.0) * std::f64::consts::TAU + t * 5.0;
        let alpha = (k as f32 + 1.0) / 10.0;
        p.circle_filled(pos2(c.x + (a.cos() as f32) * m.px(22.0), c.y + (a.sin() as f32) * m.px(22.0)), m.px(4.0), with_alpha(Color32::WHITE, alpha));
    }
}

fn draw_confirm(p: &egui::Painter, m: &Metrics, c: &Confirm) {
    p.rect_filled(m.screen, CornerRadius::ZERO, Color32::from_black_alpha(150));
    let r = Rect::from_center_size(m.screen.center(), vec2(m.px(720.0), m.px(300.0)));
    glass(p, m, r);
    p.text(pos2(r.center().x, r.top() + m.px(80.0)), Align2::CENTER_CENTER, &c.text, bold(m.px(36.0)), TEXT);
    for (i, label) in [tr("Sim"), tr("Não")].iter().enumerate() {
        let br = Rect::from_center_size(pos2(r.center().x + if i == 0 { -m.px(130.0) } else { m.px(130.0) }, r.bottom() - m.px(80.0)), vec2(m.px(200.0), m.px(70.0)));
        let foc = if c.sel == i { 1.0 } else { 0.0 };
        let rr = card(p, m, br, if c.sel == i { Color32::from_rgb(50, 54, 74) } else { Color32::from_rgb(30, 32, 46) }, foc);
        p.text(rr.center(), Align2::CENTER_CENTER, *label, bold(m.px(26.0)), TEXT);
    }
}

#[cfg(test)]
mod home_tests {
    use super::*;

    #[test]
    fn systems_are_first_at_startup_and_after_playing() {
        let mut home = HomeState::default();
        assert_eq!(home.row, SYSTEMS_ROW);
        home.col[SYSTEMS_ROW] = 4;
        home.step(Nav::Down, &[6, 3, 4]);
        assert_eq!(home.row, RECENTS_ROW);
        home.col[RECENTS_ROW] = 2;
        home.focus_systems();
        assert_eq!(home.row, SYSTEMS_ROW);
        assert_eq!(home.col[SYSTEMS_ROW], 4);
        assert_eq!(home.col[RECENTS_ROW], 0);
    }

    #[test]
    fn home_wraps_and_skips_empty_history() {
        let mut home = HomeState::default();
        let lengths = [6, 0, 4];
        for nav in [Nav::Up, Nav::Down] {
            home.step(nav, &lengths);
            assert_eq!(home.row, SHORTCUTS_ROW);
            home.step(nav, &lengths);
            assert_eq!(home.row, SYSTEMS_ROW);
        }
    }
}
