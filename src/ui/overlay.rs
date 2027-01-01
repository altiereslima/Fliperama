//! Menu durante o jogo (botão Guide/Home, Select+Start ou Esc).

use crate::i18n::{text as localized, tr};
use super::library::Images;
use super::theme::*;
use super::widgets::*;
use super::*;
use crate::app::Session;
use crate::capture::Resolution;
use crate::config::Config;
use crate::gfx::{Filter, Framing, Scaling};
use crate::input::{Input, Nav, DEFAULT_REMAP, DEFAULT_STICK_REMAP, PHYS_COUNT, UNMAPPED};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SLOTS: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Main,
    Save,
    Load,
    Options,
    Controls,
    Framing,
    XboxContent,
}

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Resume,
    Save,
    Load,
    CaptureScreen,
    Filter,
    Scaling,
    Fullscreen,
    Framing,
    Controls,
    Options,
    XboxContent,
    Disc,
    Reset,
    Exit,
}

pub struct Overlay {
    page: Page,
    sel: usize,
    slot: usize,
    opt_sel: usize,
    opt_advanced: bool,
    ctl_sel: usize,
    ctl_keyboard: bool,
    /// Instante de início da captura de uma nova atribuição.
    ctl_capture: Option<Instant>,
    ctl_prev: u16,
    /// Os analógicos voltaram ao centro depois de começar a troca.
    ctl_stick_armed: bool,
    opened: Instant,
    confirm_exit: bool,
    xbox_content: Option<super::xbox::State>,
    edge: Option<super::edge::Menu>,
}

fn state_path(s: &Session, slot: usize) -> PathBuf {
    let title = crate::paths::safe_name(&s.det.title());
    crate::paths::states_dir(s.det.system.storage_id()).join(format!("{title}.state{}", slot + 1))
}

fn thumb_of(state: &PathBuf) -> PathBuf {
    let mut p = state.clone().into_os_string();
    p.push(".png");
    PathBuf::from(p)
}

pub fn save_png(path: &PathBuf, w: u32, h: u32, rgba: Vec<u8>) {
    if let Some(img) = image::RgbaImage::from_raw(w, h, rgba) {
        let _ = img.save(path);
    }
}

impl Overlay {
    pub fn new(_s: &mut Session) -> Overlay {
        Overlay { page: Page::Main, sel: 0, slot: 0, opt_sel: 0, opt_advanced: false, ctl_sel: 0, ctl_keyboard: false, ctl_capture: None, ctl_prev: 0, ctl_stick_armed: false, opened: Instant::now(), confirm_exit: false, xbox_content: None, edge: None }
    }

    /// Durante a troca: algum analógico foi empurrado (depois de voltar ao centro)?
    /// Retorna a direção física do analógico esquerdo (0–3) ou direito (4–7).
    fn stick_pick(&mut self, input: &Input) -> Option<usize> {
        let a = input.sticks();
        if a.iter().all(|v| v.abs() < 0.3) {
            self.ctl_stick_armed = true;
            return None;
        }
        if !self.ctl_stick_armed {
            return None;
        }
        for (right, x, y) in [(false, a[0], a[1]), (true, a[2], a[3])] {
            if x.abs().max(y.abs()) > 0.7 {
                let dir = if y.abs() >= x.abs() { if y < 0.0 { 0 } else { 1 } } else if x < 0.0 { 2 } else { 3 };
                return Some(usize::from(right) * 4 + dir);
            }
        }
        None
    }

    fn items(s: &Session) -> Vec<Item> {
        let mut v = vec![
            Item::Resume, Item::Save, Item::Load, Item::CaptureScreen, Item::Filter,
            Item::Scaling, Item::Fullscreen, Item::Framing, Item::Controls,
        ];
        if s.det.system == System::Xbox360 || !s.rt.options.defs.is_empty() {
            v.push(Item::Options);
        }
        if s.det.system == System::Xbox360 {
            v.push(Item::XboxContent);
        }
        if s.rt.disk_info().map(|(_, n)| n > 1).unwrap_or(false) {
            v.push(Item::Disc);
        }
        v.push(Item::Reset);
        v.push(Item::Exit);
        v
    }

    /// Retorna (fechar_menu, ações).
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, p: &egui::Painter, m: &Metrics, s: &mut Session, cfg: &mut Config, images: &mut Images, input: &Input, navs: &[Nav], toasts: &mut Vec<Toast>, t: f64) -> (bool, Vec<Action>) {
        let mut out = Vec::new();
        let mut close = false;
        let mut toast = |t: &str| toasts.push(Toast { text: t.to_string(), born: Instant::now(), ttl: Duration::from_millis(2600) });
        let items = Self::items(s);
        let sysid = s.det.system.info().id.to_string();
        // ignora a primeira leitura (o mesmo botão que abriu o menu)
        let navs: &[Nav] = if self.opened.elapsed() < Duration::from_millis(120) { &[] } else { navs };
        if let Some(menu) = &mut self.edge {
            p.rect_filled(m.screen, CornerRadius::ZERO, Color32::from_black_alpha(233));
            if !menu.frame(p, m, navs) { self.edge = None; }
            return (false, out);
        }
        if self.page == Page::XboxContent {
            p.rect_filled(m.screen, CornerRadius::ZERO, Color32::from_black_alpha(233));
            if let Some(content) = &mut self.xbox_content {
                if content.frame(p, m, cfg, navs, &mut out) {
                    return (false, out);
                }
            }
            self.xbox_content = None;
            self.page = Page::Main;
            return (false, out);
        }
        if self.page == Page::Framing {
            let previous = s.rt.video.framing;
            let mut framing = previous;
            for nav in navs {
                match nav {
                    Nav::Left => framing.x -= 1,
                    Nav::Right => framing.x += 1,
                    Nav::Up => framing.y -= 1,
                    Nav::Down => framing.y += 1,
                    Nav::PageLeft => framing.zoom -= 2,
                    Nav::PageRight => framing.zoom += 2,
                    Nav::ActionX => framing = Framing::default(),
                    Nav::Back => self.page = Page::Main,
                    Nav::Menu => close = true,
                    _ => {}
                }
            }
            framing = framing.bounded();
            if framing != previous {
                s.rt.video.framing = framing;
                cfg.set_framing(&s.det.source, framing);
                out.push(Action::SaveConfig);
            }
            if !close && self.page == Page::Framing {
                draw_framing(p, m, framing);
            }
            return (close, out);
        }
        match self.page {
            Page::XboxContent | Page::Framing => unreachable!(),
            Page::Main => {
                for nav in navs {
                    if self.confirm_exit {
                        match nav {
                            Nav::Accept => {
                                out.push(Action::CloseGame);
                                return (true, out);
                            }
                            Nav::Back | Nav::Menu => self.confirm_exit = false,
                            _ => {}
                        }
                        continue;
                    }
                    let dir = match nav {
                        Nav::Left => -1,
                        Nav::Right => 1,
                        _ => 0,
                    };
                    match nav {
                        Nav::Up | Nav::Down => self.sel = nav.step_in_list(self.sel, items.len()),
                        Nav::Menu | Nav::Back => close = true,
                        Nav::Left | Nav::Right | Nav::Accept => match items[self.sel] {
                            Item::Resume => {
                                if *nav == Nav::Accept {
                                    close = true;
                                }
                            }
                            Item::Save if *nav == Nav::Accept => self.page = Page::Save,
                            Item::Load if *nav == Nav::Accept => self.page = Page::Load,
                            Item::CaptureScreen => {
                                if *nav == Nav::Accept {
                                    out.push(Action::CaptureScreen);
                                } else {
                                    cfg.capture_resolution = match cfg.capture_resolution {
                                        Resolution::Native => Resolution::Screen,
                                        Resolution::Screen => Resolution::Native,
                                    };
                                    out.push(Action::SaveConfig);
                                }
                            }
                            Item::Framing if *nav == Nav::Accept => self.page = Page::Framing,
                            Item::Controls if *nav == Nav::Accept => {
                                self.page = Page::Controls;
                                self.ctl_sel = 0;
                                self.ctl_keyboard = false;
                                self.ctl_capture = None;
                                self.ctl_prev = input.held_phys();
                            }
                            Item::Options if *nav == Nav::Accept => {
                                if s.det.system == System::Xbox360 {
                                    self.edge = Some(super::edge::Menu::new(false));
                                } else {
                                    self.page = Page::Options;
                                }
                                self.opt_sel = 0;
                            }
                            Item::XboxContent if *nav == Nav::Accept => {
                                self.xbox_content = Some(super::xbox::State::new(s.det.source.clone(), s.det.title()));
                                self.page = Page::XboxContent;
                            }
                            Item::Filter => {
                                let d = if dir == 0 { 1 } else { dir };
                                let f = cycle_f(s.rt.video.filter, d);
                                s.rt.video.filter = f;
                                cfg.filter_per_system.insert(sysid.clone(), f);
                                out.push(Action::SaveConfig);
                            }
                            Item::Scaling => {
                                let d = if dir == 0 { 1 } else { dir };
                                let all = Scaling::ALL;
                                let i = all.iter().position(|x| *x == s.rt.video.scaling).unwrap_or(0) as i32;
                                let sc = all[((i + d).rem_euclid(all.len() as i32)) as usize];
                                s.rt.video.scaling = sc;
                                cfg.scaling = sc;
                                out.push(Action::SaveConfig);
                            }
                            Item::Fullscreen => out.push(Action::ToggleFullscreen),
                            Item::Disc => {
                                if let Some((cur, n)) = s.rt.disk_info() {
                                    let d = if dir == 0 { 1 } else { dir };
                                    let next = ((cur as i32 + d).rem_euclid(n as i32)) as u32;
                                    if s.rt.disk_select(next) {
                                        toast(&localized("Disco {} inserido", &[&(next + 1)]));
                                    }
                                }
                            }
                            Item::Reset if *nav == Nav::Accept => {
                                s.rt.reset();
                                toast(tr("Jogo reiniciado"));
                                close = true;
                            }
                            Item::Exit if *nav == Nav::Accept => self.confirm_exit = true,
                            _ => {}
                        },
                        _ => {}
                    }
                }
            }
            Page::Save | Page::Load => {
                for nav in navs {
                    match nav {
                        Nav::Left => self.slot = self.slot.saturating_sub(1),
                        Nav::Right => self.slot = (self.slot + 1).min(SLOTS - 1),
                        Nav::Back => self.page = Page::Main,
                        Nav::Menu => close = true,
                        Nav::Accept => {
                            let path = state_path(s, self.slot);
                            if self.page == Page::Save {
                                match s.rt.serialize() {
                                    Some(data) => {
                                        if std::fs::write(&path, &data).is_ok() {
                                            let thumb = thumb_of(&path);
                                            if let Some((w, h, px)) = unsafe { s.rt.video.capture(480) } {
                                                save_png(&thumb, w, h, px);
                                            }
                                            images.cache.remove(&thumb);
                                            toast(&localized("Estado salvo no slot {}", &[&(self.slot + 1)]));
                                            close = true;
                                        } else {
                                            toast(tr("Não foi possível gravar o estado"));
                                        }
                                    }
                                    None => toast(tr("Este jogo não permite salvar estado")),
                                }
                            } else if let Ok(data) = std::fs::read(&path) {
                                if s.rt.unserialize(&data) {
                                    toast(&localized("Estado do slot {} carregado", &[&(self.slot + 1)]));
                                    close = true;
                                } else {
                                    toast(tr("Não foi possível carregar o estado"));
                                }
                            } else {
                                toast(tr("Slot vazio"));
                            }
                        }
                        _ => {}
                    }
                }
            }
            Page::Controls => {
                let lay = pad::layout_for(s.det.system, pad::variant(s), &s.rt.input_desc);
                let ps = input.playstation_style();
                let n = lay.len().max(1);
                self.ctl_sel = self.ctl_sel.min(n - 1);
                let held = input.held_phys();
                let newly = held & !self.ctl_prev;
                self.ctl_prev = held;
                if self.ctl_keyboard {
                    for nav in navs {
                        match nav {
                            Nav::Start => self.ctl_keyboard = false,
                            Nav::Back => self.page = Page::Main,
                            Nav::Menu => close = true,
                            _ => {}
                        }
                    }
                } else if let Some(t0) = self.ctl_capture {
                    let stick = self.stick_pick(input);
                    let ready = t0.elapsed() > Duration::from_millis(250);
                    if lay.len() > 0 && ready && newly != 0 {
                        let physical = newly.trailing_zeros() as usize;
                        let target = lay.func(self.ctl_sel);
                        if let Some(owner) = (0..PHYS_COUNT).find(|&p| s.remap[p] == target) {
                            s.remap.swap(owner, physical);
                        } else {
                            s.remap[physical] = target;
                        }
                        cfg.set_remap(&sysid, &s.remap);
                        out.push(Action::SaveConfig);
                        toast(&format!("{}: {}", lay.name(self.ctl_sel), pad::phys_long(physical, ps)));
                        self.ctl_capture = None;
                    } else if let Some(axis) = stick.filter(|_| ready && lay.len() > 0) {
                        let target = lay.func(self.ctl_sel);
                        for slot in &mut s.stick_remap {
                            if *slot == target {
                                *slot = UNMAPPED;
                            }
                        }
                        s.stick_remap[axis] = target;
                        cfg.set_stick_remap(&sysid, &s.stick_remap);
                        out.push(Action::SaveConfig);
                        toast(&format!("{}: {}", lay.name(self.ctl_sel), pad::stick_long(axis)));
                        self.ctl_capture = None;
                    } else if t0.elapsed() > Duration::from_secs(6) || navs.contains(&Nav::Menu) && !input.any_gamepad() {
                        self.ctl_capture = None;
                    }
                } else {
                    for nav in navs {
                        match nav {
                            Nav::Up => self.ctl_sel = lay.step(self.ctl_sel, 0.0, -1.0),
                            Nav::Down => self.ctl_sel = lay.step(self.ctl_sel, 0.0, 1.0),
                            Nav::Left => self.ctl_sel = lay.step(self.ctl_sel, -1.0, 0.0),
                            Nav::Right => self.ctl_sel = lay.step(self.ctl_sel, 1.0, 0.0),
                            Nav::Accept => {
                                if lay.len() > 0 && input.any_gamepad() {
                                    self.ctl_capture = Some(Instant::now());
                                    self.ctl_stick_armed = input.sticks().iter().all(|v| v.abs() < 0.3);
                                } else {
                                    toast(tr("Conecte um controle para trocar os botões"));
                                }
                            }
                            Nav::Start if lay.has_keyboard() => self.ctl_keyboard = true,
                            Nav::ActionX => {
                                if s.remap != DEFAULT_REMAP || s.stick_remap != DEFAULT_STICK_REMAP {
                                    s.remap = DEFAULT_REMAP;
                                    s.stick_remap = DEFAULT_STICK_REMAP;
                                    cfg.set_remap(&sysid, &s.remap);
                                    cfg.set_stick_remap(&sysid, &s.stick_remap);
                                    out.push(Action::SaveConfig);
                                    toast(tr("Botões de volta ao padrão"));
                                }
                            }
                            Nav::Back => self.page = Page::Main,
                            Nav::Menu => close = true,
                            _ => {}
                        }
                    }
                }
            }
            Page::Options => {
                let has_native_config = matches!(s.det.core, "xbox" | "xbox360");
                for nav in navs {
                    let vis = option_indices(s, self.opt_advanced);
                    self.opt_sel = self.opt_sel.min(vis.len().saturating_sub(1));
                    let dir = match nav {
                        Nav::Left => -1,
                        Nav::Right | Nav::Accept => 1,
                        _ => 0,
                    };
                    match nav {
                        Nav::Up | Nav::Down => self.opt_sel = nav.step_in_list(self.opt_sel, vis.len()),
                        Nav::PageLeft => self.opt_sel = self.opt_sel.saturating_sub(8),
                        Nav::PageRight => self.opt_sel = (self.opt_sel + 8).min(vis.len().saturating_sub(1)),
                        Nav::ActionX if s.rt.options.defs.iter().any(|d| !d.visible) => {
                            let selected = vis.get(self.opt_sel).copied();
                            self.opt_advanced = !self.opt_advanced;
                            self.opt_sel = option_indices(s, self.opt_advanced).iter().position(|i| Some(*i) == selected).unwrap_or(0);
                        }
                        Nav::Start if has_native_config => out.push(Action::OpenCoreConfig),
                        Nav::Back => self.page = Page::Main,
                        Nav::Menu => close = true,
                        Nav::Left | Nav::Right | Nav::Accept => {
                            if let Some(&di) = vis.get(self.opt_sel) {
                                let d = &s.rt.options.defs[di];
                                if !d.visible || d.values.len() < 2 {
                                    continue;
                                }
                                let key = d.key.clone();
                                let cur = s.rt.options.value(&key).unwrap_or_default();
                                let i = d.values.iter().position(|(v, _)| *v == cur).unwrap_or(0) as i32;
                                let n = d.values.len() as i32;
                                let nv = d.values[((i + dir).rem_euclid(n)) as usize].0.clone();
                                s.rt.options.set(&key, &nv);
                                s.rt.options_changed();
                                s.rt.options.save();
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        // ---------------- desenho ----------------
        let scr = m.screen;
        p.rect_filled(scr, CornerRadius::ZERO, Color32::from_black_alpha(150));
        hgradient(p, Rect::from_min_max(scr.min, pos2(scr.left() + m.px(900.0), scr.bottom())), Color32::from_black_alpha(200), Color32::TRANSPARENT);
        if self.page == Page::Controls {
            // a lista e o desenho ocupam a tela toda: escurece o jogo por inteiro
            p.rect_filled(scr, CornerRadius::ZERO, Color32::from_black_alpha(235));
        }
        let left = scr.left() + m.px(80.0);
        let top = scr.top() + m.px(90.0);
        let info = s.det.system.info();
        text_fit(p, pos2(left, top), Align2::LEFT_TOP, &s.det.title(), bold(m.px(40.0)), TEXT, m.px(1100.0));
        p.text(pos2(left, top + m.px(54.0)), Align2::LEFT_TOP, info.name, regular(m.px(22.0)), MUTED);
        hgradient(p, Rect::from_min_size(pos2(left, top + m.px(92.0)), vec2(m.px(120.0), m.px(4.0))), rgb(info.color), ACCENT);

        match self.page {
            Page::XboxContent | Page::Framing => {}
            Page::Main => {
                let list_y = top + m.px(130.0);
                let list_height = scr.bottom() - m.px(80.0) - list_y;
                let visible = ((list_height / m.px(54.0)) as usize).clamp(1, items.len());
                let row_h = (list_height / visible as f32).min(m.px(66.0));
                let first = self.sel.saturating_sub(visible / 2).min(items.len().saturating_sub(visible));
                for (i, it) in items.iter().enumerate().skip(first).take(visible) {
                    let r = Rect::from_min_size(pos2(left - m.px(10.0), list_y + (i - first) as f32 * row_h), vec2(m.px(640.0), row_h - m.px(8.0)));
                    let foc = if i == self.sel { 1.0 } else { 0.0 };
                    let (ic, label, val): (&str, &str, Option<String>) = match it {
                        Item::Resume => (IC_PLAY, tr("Continuar"), None),
                        Item::Save => (IC_SAVE, tr("Salvar estado"), None),
                        Item::Load => (IC_LOAD, tr("Carregar estado"), None),
                        Item::CaptureScreen => {
                            let name = match cfg.capture_resolution {
                                Resolution::Native => tr("Original"),
                                Resolution::Screen => tr("Tela"),
                            };
                            let [width, height] = cfg.capture_resolution.size(&s.rt.video);
                            let value = if width > 0 && height > 0 {
                                format!("{name} · {width} × {height}")
                            } else {
                                name.to_owned()
                            };
                            (IC_CAMERA, tr("Capturar tela"), Some(value))
                        }
                        Item::Filter => (IC_TV, tr("Filtro de tela"), Some(tr(s.rt.video.filter.label()).into())),
                        Item::Scaling => (IC_TV, tr("Escala"), Some(tr(s.rt.video.scaling.label()).into())),
                        Item::Fullscreen => (IC_TV, tr("Tela cheia ou janela"), Some(tr(if cfg.fullscreen { "Tela cheia" } else { "Janela" }).into())),
                        Item::Framing => (IC_TUNE, tr("Enquadramento"), Some(format!("{}%", s.rt.video.framing.zoom))),
                        Item::Controls => (IC_GAME, tr("Controles"), None),
                        Item::Options => (IC_TUNE, tr("Opções do sistema"), None),
                        Item::XboxContent => (IC_SYNC, tr("Patches e atualizações"), None),
                        Item::Disc => (IC_DISC, tr("Disco"), s.rt.disk_info().map(|(c, n)| localized("{} de {}", &[&(c + 1), &n]))),
                        Item::Reset => (IC_RESET, tr("Reiniciar"), None),
                        Item::Exit => (IC_EXIT, tr("Sair do jogo"), None),
                    };
                    list_row_edit(p, m, r, label, val.as_deref(), foc, Some(ic));
                }
                if self.confirm_exit {
                    let r = Rect::from_center_size(scr.center(), vec2(m.px(680.0), m.px(240.0)));
                    glass(p, m, r);
                    p.text(pos2(r.center().x, r.top() + m.px(80.0)), Align2::CENTER_CENTER, tr("Sair do jogo?"), bold(m.px(36.0)), TEXT);
                    p.text(pos2(r.center().x, r.top() + m.px(130.0)), Align2::CENTER_CENTER, tr("O progresso salvo no jogo é mantido."), regular(m.px(22.0)), MUTED);
                    hints(p, m, &[("A", tr("Sair")), ("B", tr("Cancelar"))]);
                } else if items.get(self.sel) == Some(&Item::CaptureScreen) {
                    hints(p, m, &[("A", tr("Capturar tela")), ("‹ ›", tr("Resolução")), ("Print Screen", tr("Atalho")), ("B", tr("Voltar ao jogo"))]);
                } else {
                    hints(p, m, &[("A", tr("Selecionar")), ("‹ ›", tr("Mudar")), ("B", tr("Voltar ao jogo"))]);
                }
            }
            Page::Save | Page::Load => {
                p.text(pos2(left, top + m.px(130.0)), Align2::LEFT_TOP, if self.page == Page::Save { tr("Salvar estado") } else { tr("Carregar estado") }, bold(m.px(32.0)), TEXT);
                let (cw, ch) = (m.px(380.0), m.px(214.0));
                for i in 0..SLOTS {
                    let r = Rect::from_min_size(pos2(left + i as f32 * (cw + m.px(32.0)), top + m.px(200.0)), vec2(cw, ch));
                    let foc = if i == self.slot { 1.0 } else { 0.0 };
                    let rr = card(p, m, r, Color32::from_rgb(24, 26, 38), foc);
                    let path = state_path(s, i);
                    let thumb = thumb_of(&path);
                    let exists = path.exists();
                    if exists {
                        if let Some(tex) = images.get(&thumb) {
                            image_rounded(p, &tex, rr, m.px(18.0), Color32::WHITE);
                        }
                        rounded_vgradient(p, Rect::from_min_max(pos2(rr.left(), rr.bottom() - m.px(70.0)), rr.max), [0.0, 0.0, m.px(18.0), m.px(18.0)], Color32::TRANSPARENT, Color32::from_black_alpha(220));
                        let when = std::fs::metadata(&path)
                            .and_then(|md| md.modified())
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| ago(d.as_secs()))
                            .unwrap_or_default();
                        p.text(pos2(rr.left() + m.px(18.0), rr.bottom() - m.px(24.0)), Align2::LEFT_CENTER, format!("Slot {} · {}", i + 1, when), bold(m.px(20.0)), Color32::WHITE);
                    } else {
                        p.text(rr.center(), Align2::CENTER_CENTER, localized("Slot {}\nvazio", &[&(i + 1)]), regular(m.px(24.0)), MUTED);
                    }
                }
                hints(p, m, &[("A", if self.page == Page::Save { tr("Salvar aqui") } else { tr("Carregar") }), ("B", tr("Voltar"))]);
            }
            Page::Controls => {
                let ps = input.playstation_style();
                let lay = pad::layout_for(s.det.system, pad::variant(s), &s.rt.input_desc);
                p.text(pos2(left, top + m.px(130.0)), Align2::LEFT_TOP, tr("Controles"), bold(m.px(32.0)), TEXT);
                let mut diagram_y = top + m.px(185.0);
                if lay.has_keyboard() {
                    let controller = if lay.is_joystick() { "Joystick" } else { "Controle" };
                    let mut x = left;
                    for (label, selected) in [(controller, !self.ctl_keyboard), ("Teclado", self.ctl_keyboard)] {
                        let color = if selected { ACCENT } else { MUTED };
                        let rect = p.text(pos2(x, diagram_y), Align2::LEFT_TOP, label, bold(m.px(22.0)), color);
                        if selected {
                            p.line_segment([rect.left_bottom() + vec2(0.0, m.px(5.0)), rect.right_bottom() + vec2(0.0, m.px(5.0))], egui::Stroke::new(m.px(2.0), color));
                        }
                        x = rect.right() + m.px(30.0);
                    }
                    diagram_y += m.px(45.0);
                }
                let area = Rect::from_min_max(pos2(left, diagram_y), pos2(scr.right() - m.px(80.0), scr.bottom() - m.px(182.0)));
                let capturing = self.ctl_capture.is_some();
                let cy = scr.bottom() - m.px(146.0);
                if self.ctl_keyboard {
                    pad::draw_keyboard(p, area, &lay);
                    text_fit(p, pos2(scr.center().x, cy), Align2::CENTER_CENTER, tr("As teclas usadas variam conforme o jogo."), regular(m.px(24.0)), MUTED, scr.width() - m.px(160.0));
                    hints(p, m, &[("START", tr("Ver controle")), ("B", tr("Voltar"))]);
                } else if lay.len() > 0 {
                    let keyboard = input.last_keyboard && !capturing;
                    let look = pad::Look { sel: Some(self.ctl_sel), state: input.pad(0, &s.remap, &s.stick_remap), remap: &s.remap, sticks: &s.stick_remap, ps, keyboard, t, capturing };
                    pad::draw(p, area, &lay, &look);
                    let name = lay.name(self.ctl_sel);
                    let f = lay.func(self.ctl_sel);
                    if let Some(t0) = self.ctl_capture {
                        let remaining = (6.0 - t0.elapsed().as_secs_f32()).max(0.0).ceil();
                        let ask = format!("{name} · {}", tr("Aperte um botão ou mova um analógico"));
                        text_fit(p, pos2(scr.center().x, cy), Align2::CENTER_CENTER, &ask, bold(m.px(28.0)), ACCENT, scr.width() - m.px(160.0));
                        p.text(pos2(scr.center().x, cy + m.px(39.0)), Align2::CENTER_CENTER, localized("Cancela em {} s", &[&(remaining as u32)]), regular(m.px(20.0)), MUTED);
                        hints(p, m, &[]);
                    } else {
                        let line = format!("{name} · {}", pad::mapping(f, &s.remap, &s.stick_remap, ps, keyboard));
                        text_fit(p, pos2(scr.center().x, cy), Align2::CENTER_CENTER, &line, bold(m.px(28.0)), TEXT, scr.width() - m.px(160.0));
                        let mut actions = vec![("A", tr("Trocar botão")), ("X", tr("Restaurar padrão"))];
                        if lay.has_keyboard() {
                            actions.push(("START", tr("Ver teclado")));
                        }
                        actions.push(("B", tr("Voltar")));
                        hints(p, m, &actions);
                    }
                } else {
                    hints(p, m, &[("B", tr("Voltar"))]);
                }
            }
            Page::Options => {
                let vis = option_indices(s, self.opt_advanced);
                p.text(pos2(left, top + m.px(130.0)), Align2::LEFT_TOP, tr("Opções do sistema"), bold(m.px(32.0)), TEXT);
                let list = Rect::from_min_max(pos2(left - m.px(10.0), top + m.px(190.0)), pos2(left + m.px(1100.0), scr.bottom() - m.px(110.0)));
                let row_h = m.px(58.0);
                let visible = (list.height() / row_h).floor().max(1.0) as usize;
                self.opt_sel = self.opt_sel.min(vis.len().saturating_sub(1));
                let first = self.opt_sel.saturating_sub(visible / 2).min(vis.len().saturating_sub(visible));
                for (k, &di) in vis.iter().enumerate().skip(first).take(visible) {
                    let d = &s.rt.options.defs[di];
                    let r = Rect::from_min_size(pos2(list.left(), list.top() + (k - first) as f32 * row_h), vec2(list.width(), row_h - m.px(6.0)));
                    let cur = s.rt.options.value(&d.key).unwrap_or_default();
                    let label = d.values.iter().find(|(v, _)| *v == cur).map(|(_, label)| label.as_str()).unwrap_or(&cur);
                    let foc = if k == self.opt_sel { 1.0 } else { 0.0 };
                    if d.visible && d.values.len() > 1 {
                        list_row_edit(p, m, r, tr(&d.desc), Some(tr(label)), foc, None);
                    } else {
                        list_row(p, m, r, tr(&d.desc), Some(tr(label)), foc, None);
                    }
                }
                if let Some(&di) = vis.get(self.opt_sel) {
                    let d = &s.rt.options.defs[di];
                    let category = s.rt.options.categories.get(&d.category).map(String::as_str).unwrap_or_default();
                    if !category.is_empty() || !d.info.is_empty() || !d.visible {
                        let panel = Rect::from_min_max(pos2(list.right() + m.px(40.0), list.top()), pos2(scr.right() - m.px(80.0), list.top() + m.px(360.0)));
                        if panel.width() > m.px(260.0) {
                            glass(p, m, panel);
                            let x = panel.left() + m.px(28.0);
                            let mut y = panel.top() + m.px(26.0);
                            if !category.is_empty() {
                                p.text(pos2(x, y), Align2::LEFT_TOP, tr(category), bold(m.px(21.0)), TEXT);
                                y += m.px(38.0);
                            }
                            if !d.visible {
                                p.text(pos2(x, y), Align2::LEFT_TOP, tr("Indisponível na configuração atual do núcleo"), regular(m.px(17.0)), ACCENT);
                                y += m.px(33.0);
                            }
                            text_wrap(p, pos2(x, y), tr(&d.info), regular(m.px(20.0)), Color32::from_rgb(200, 204, 218), panel.width() - m.px(56.0), 10);
                        }
                    }
                }
                if vis.is_empty() {
                    p.text(pos2(left, top + m.px(200.0)), Align2::LEFT_TOP, tr("Este sistema não tem opções ajustáveis."), regular(m.px(24.0)), MUTED);
                }
                let mut actions = vec![("‹ ›", tr("Mudar")), ("LB / RB", tr("Página"))];
                if s.rt.options.defs.iter().any(|d| !d.visible) {
                    let label = if self.opt_advanced { "Opções habituais" } else { "Todas as opções" };
                    actions.push(("X", tr(label)));
                }
                if matches!(s.det.core, "xbox" | "xbox360") {
                    actions.push(("Start", tr("Arquivo de configuração")));
                }
                actions.push(("B", tr("Voltar")));
                hints(p, m, &actions);
            }
        }
        (close, out)
    }
}

fn option_indices(s: &Session, all: bool) -> Vec<usize> {
    s.rt.options.defs.iter().enumerate()
        .filter_map(|(i, option)| (all || option.visible).then_some(i)).collect()
}

fn draw_framing(p: &egui::Painter, m: &Metrics, framing: Framing) {
    let scr = m.screen;
    let edge = m.px(54.0);
    let panel = Rect::from_min_size(
        pos2(scr.left() + edge, scr.bottom() - m.px(332.0)),
        vec2(m.px(520.0).min(scr.width() - 2.0 * edge), m.px(236.0)),
    );
    glass(p, m, panel);
    let left = panel.left() + m.px(26.0);
    let right = panel.right() - m.px(26.0);
    let top = panel.top();
    p.text(pos2(left, top + m.px(25.0)), Align2::LEFT_TOP, tr("Enquadramento"), bold(m.px(30.0)), TEXT);
    p.text(pos2(left, top + m.px(66.0)), Align2::LEFT_TOP, tr("Salvo por jogo"), regular(m.px(18.0)), MUTED);
    let fields = [
        ("Zoom", format!("{}%", framing.zoom), framing.zoom, Framing::MIN_ZOOM, Framing::MAX_ZOOM, 100),
        ("Horizontal", format!("{:+}%", framing.x), framing.x, -Framing::MAX_OFFSET, Framing::MAX_OFFSET, 0),
        ("Vertical", format!("{:+}%", framing.y), framing.y, -Framing::MAX_OFFSET, Framing::MAX_OFFSET, 0),
    ];
    for (i, (label, value, current, min, max, origin)) in fields.into_iter().enumerate() {
        let y = top + m.px(116.0 + 42.0 * i as f32);
        p.text(pos2(left, y), Align2::LEFT_CENTER, tr(label), regular(m.px(20.0)), TEXT);
        p.text(pos2(right, y), Align2::RIGHT_CENTER, value, bold(m.px(20.0)), TEXT);
        let start = left + m.px(150.0);
        let end = right - m.px(82.0);
        let at = |v| egui::lerp(start..=end, (v - min) as f32 / (max - min) as f32);
        let cursor = at(current);
        let baseline = at(origin);
        p.line_segment([pos2(start, y), pos2(end, y)], egui::Stroke::new(m.px(3.0), Color32::from_white_alpha(44)));
        p.line_segment([pos2(baseline, y), pos2(cursor, y)], egui::Stroke::new(m.px(3.0), ACCENT));
        p.circle_filled(pos2(cursor, y), m.px(5.0), ACCENT);
    }
    hints(p, m, &[ ("↔ ↕", tr("Mover")), ("LB / RB", tr("Zoom")), ("X", tr("Restaurar")), ("B", tr("Voltar")) ]);
}

fn cycle_f(f: Filter, d: i32) -> Filter {
    let all = Filter::ALL;
    let i = all.iter().position(|x| *x == f).unwrap_or(0) as i32;
    all[((i + d).rem_euclid(all.len() as i32)) as usize]
}

fn info_name(s: &Session) -> &'static str {
    s.det.system.info().name
}
