//! Telas de Configurações e de Pastas de jogos.

use super::browser::PickTarget;
use super::library::Library;
use super::theme::*;
use super::widgets::*;
use super::*;
use crate::config::Config;
use crate::gfx::{Filter, Scaling};
use crate::input::Nav;
use crate::systems::{System, SYSTEMS};
use egui::{pos2, vec2, Align2, Rect};
use std::path::PathBuf;

pub fn apply_pick(cfg: &mut Config, target: &PickTarget, dir: PathBuf) {
    match target {
        PickTarget::Root => {
            if !cfg.roms_root.contains(&dir) {
                cfg.roms_root.push(dir);
            }
        }
        PickTarget::System(id) => {
            let v = cfg.folders.entry(id.clone()).or_default();
            if !v.contains(&dir) {
                v.push(dir);
            }
        }
    }
}

fn cycle<T: Copy + PartialEq>(all: &[T], cur: T, dir: i32) -> T {
    let i = all.iter().position(|x| *x == cur).unwrap_or(0) as i32;
    let n = all.len() as i32;
    all[((i + dir).rem_euclid(n)) as usize]
}

// ---------------------------------------------------------------------------
// Configurações
// ---------------------------------------------------------------------------

pub enum SettingsResult {
    None,
    Close,
    Changed,
    Fullscreen,
    Rescan,
    Folders,
}

pub struct SettingsState {
    sel: usize,
}

impl SettingsState {
    pub fn new() -> SettingsState {
        SettingsState { sel: 0 }
    }

    pub fn frame(&mut self, p: &egui::Painter, m: &Metrics, cfg: &mut Config, navs: &[Nav]) -> SettingsResult {
        use Row::*;
        let n = ROWS.len();
        let mut res = SettingsResult::None;
        for nav in navs {
            let dir = match nav {
                Nav::Left => -1,
                _ => 1,
            };
            match nav {
                Nav::Up => self.sel = self.sel.saturating_sub(1),
                Nav::Down => self.sel = (self.sel + 1).min(n - 1),
                Nav::Back => return SettingsResult::Close,
                Nav::Left | Nav::Right | Nav::Accept => {
                    let changed = match ROWS[self.sel] {
                        Filter_ => {
                            cfg.filter = cycle(&Filter::ALL, cfg.filter, dir);
                            true
                        }
                        Scaling_ => {
                            cfg.scaling = cycle(&Scaling::ALL, cfg.scaling, dir);
                            true
                        }
                        Retro => {
                            cfg.retro_ui = !cfg.retro_ui;
                            true
                        }
                        Vsync => {
                            cfg.vsync = !cfg.vsync;
                            true
                        }
                        Fps => {
                            cfg.show_fps = !cfg.show_fps;
                            true
                        }
                        Fullscreen => {
                            res = SettingsResult::Fullscreen;
                            false
                        }
                        Volume => {
                            cfg.volume = ((cfg.volume * 10.0).round() + dir as f32).clamp(0.0, 10.0) / 10.0;
                            true
                        }
                        Sound => {
                            cfg.muted = !cfg.muted;
                            true
                        }
                        Controls => false,
                        Folders => {
                            if *nav == Nav::Accept {
                                res = SettingsResult::Folders;
                            }
                            false
                        }
                        Rescan => {
                            if *nav == Nav::Accept {
                                res = SettingsResult::Rescan;
                            }
                            false
                        }
                        About => false,
                    };
                    if changed {
                        res = SettingsResult::Changed;
                    }
                }
                _ => {}
            }
        }
        let left = m.screen.left() + m.px(80.0);
        let top = m.screen.top() + m.px(118.0);
        p.text(pos2(left, top), Align2::LEFT_TOP, "Configurações", bold(m.px(52.0)), TEXT);
        let onoff = |b: bool| if b { "Ligado" } else { "Desligado" };
        let w = m.px(980.0);
        let row_h = m.px(66.0);
        for (i, row) in ROWS.iter().enumerate() {
            let (ic, label, val): (&str, &str, Option<String>) = match row {
                Filter_ => (IC_TV, "Filtro de tela", Some(cfg.filter.label().to_string())),
                Scaling_ => (IC_TV, "Escala da imagem", Some(cfg.scaling.label().to_string())),
                Retro => (IC_TV, "Fundo retrô no menu", Some(onoff(cfg.retro_ui).into())),
                Vsync => (IC_SYNC, "Sincronia vertical (VSync)", Some(onoff(cfg.vsync).into())),
                Fps => (IC_INFO, "Mostrar FPS", Some(onoff(cfg.show_fps).into())),
                Fullscreen => (IC_TV, "Tela cheia", Some(onoff(cfg.fullscreen).into())),
                Volume => (IC_VOLUME, "Volume", Some(format!("{:.0}%", cfg.volume * 100.0))),
                Sound => (IC_VOLUME, "Som", Some(if cfg.muted { "Mudo".into() } else { "Ligado".into() })),
                Controls => (IC_GAME, "Controles", None),
                Folders => (IC_LIBRARY, "Pastas de jogos", None),
                Rescan => (IC_SYNC, "Procurar jogos novamente", None),
                About => (IC_INFO, "Sobre o Fliperama", None),
            };
            let r = Rect::from_min_size(pos2(left - m.px(10.0), top + m.px(110.0) + i as f32 * row_h), vec2(w, row_h - m.px(8.0)));
            let foc = if self.sel == i { 1.0 } else { 0.0 };
            list_row_edit(p, m, r, label, val.as_deref(), foc, Some(ic));
        }
        // painel lateral: explicação / sobre
        let panel = Rect::from_min_max(pos2(left + w + m.px(60.0), top + m.px(110.0)), pos2(m.screen.right() - m.px(80.0), top + m.px(110.0) + row_h * 6.0));
        if panel.width() > m.px(300.0) {
            glass(p, m, panel);
            let text: String = match ROWS[self.sel] {
                Filter_ => "Nítido mantém os pixels definidos. Suave interpola. CRT imita as linhas de uma TV de tubo. LCD imita a tela de um portátil. Também dá para mudar durante o jogo.".into(),
                Scaling_ => "Proporção original ocupa o máximo da tela sem distorcer. Escala inteira deixa todos os pixels do mesmo tamanho. Esticar ocupa a tela toda.".into(),
                Retro => "Mosaico de consoles em pixel art passando devagar no fundo e linhas de varredura de TV de tubo.".into(),
                Vsync => "Sincroniza com a taxa da tela para movimento sem tremores. Desligue apenas se a tela tiver uma taxa muito diferente da do console.".into(),
                Fps => "Mostra a taxa de quadros no canto da tela durante o jogo.".into(),
                Fullscreen => "Alterna entre tela cheia e janela (atalho: F11).".into(),
                Volume | Sound => "Volume geral do áudio dos jogos.".into(),
                Controls => "Os botões são ajustados por sistema, com o jogo aberto: aperte Select+Start (ou Esc) durante o jogo e escolha Controles. Lá aparece o desenho do controle, e cada botão pode fazer qualquer função do console.".into(),
                Folders => "Escolha as pastas onde ficam os jogos de cada sistema, ou a pasta raiz no padrão Batocera (roms\\megadrive, roms\\snes…).".into(),
                Rescan => "Procura de novo os jogos em todas as pastas configuradas.".into(),
                About => format!(
                    "Fliperama 1.0\n\nDados e saves: {}\n\nAbra jogos arrastando o arquivo sobre o Fliperama.exe ou pela linha de comando.",
                    crate::paths::data_dir().display()
                ),
            };
            text_wrap(p, pos2(panel.left() + m.px(32.0), panel.top() + m.px(30.0)), &text, regular(m.px(22.0)), Color32::from_rgb(200, 204, 218), panel.width() - m.px(64.0), 14);
        }
        hints(p, m, &[("‹ ›", "Mudar"), ("A", "Selecionar"), ("B", "Voltar")]);
        res
    }
}

#[derive(Clone, Copy, PartialEq)]
#[allow(non_camel_case_types)]
enum Row {
    Filter_,
    Scaling_,
    Retro,
    Vsync,
    Fps,
    Fullscreen,
    Volume,
    Sound,
    Controls,
    Folders,
    Rescan,
    About,
}

/// Ordem das linhas: imagem, desempenho, áudio, biblioteca, sobre.
const ROWS: [Row; 12] = [Row::Filter_, Row::Scaling_, Row::Retro, Row::Vsync, Row::Fps, Row::Fullscreen, Row::Volume, Row::Sound, Row::Controls, Row::Folders, Row::Rescan, Row::About];

// ---------------------------------------------------------------------------
// Pastas de jogos
// ---------------------------------------------------------------------------

pub enum FoldersResult {
    None,
    Close,
    Browse(PickTarget),
    Changed,
}

enum Level {
    Top,
    Roots,
    System(System),
}

pub struct FoldersState {
    level: Level,
    sel: usize,
    top_sel: usize,
}

impl FoldersState {
    pub fn new() -> FoldersState {
        FoldersState { level: Level::Top, sel: 0, top_sel: 0 }
    }

    pub fn for_system(s: System) -> FoldersState {
        FoldersState { level: Level::System(s), sel: 0, top_sel: 0 }
    }

    pub fn frame(&mut self, p: &egui::Painter, m: &Metrics, cfg: &mut Config, lib: &Library, navs: &[Nav]) -> FoldersResult {
        let left = m.screen.left() + m.px(80.0);
        let top = m.screen.top() + m.px(118.0);
        let row_h = m.px(64.0);
        let list = Rect::from_min_max(pos2(left - m.px(10.0), top + m.px(120.0)), pos2(m.screen.right() - m.px(80.0), m.screen.bottom() - m.px(100.0)));
        let visible = (list.height() / row_h).floor().max(1.0) as usize;
        match self.level {
            Level::Top => {
                let n = 1 + SYSTEMS.len();
                for nav in navs {
                    match nav {
                        Nav::Up => self.sel = self.sel.saturating_sub(1),
                        Nav::Down => self.sel = (self.sel + 1).min(n - 1),
                        Nav::Back => return FoldersResult::Close,
                        Nav::Accept => {
                            self.top_sel = self.sel;
                            self.level = if self.sel == 0 { Level::Roots } else { Level::System(SYSTEMS[self.sel - 1].sys) };
                            self.sel = 0;
                            return FoldersResult::None;
                        }
                        _ => {}
                    }
                }
                p.text(pos2(left, top), Align2::LEFT_TOP, "Pastas de jogos", bold(m.px(52.0)), TEXT);
                p.text(pos2(left, top + m.px(66.0)), Align2::LEFT_TOP, "Escolha onde ficam os jogos de cada sistema", regular(m.px(22.0)), MUTED);
                let first = self.sel.saturating_sub(visible / 2).min(n.saturating_sub(visible));
                for (k, i) in (first..n.min(first + visible)).enumerate() {
                    let r = Rect::from_min_size(pos2(list.left(), list.top() + k as f32 * row_h), vec2(list.width().min(m.px(1200.0)), row_h - m.px(8.0)));
                    let foc = if i == self.sel { 1.0 } else { 0.0 };
                    if i == 0 {
                        let v = format!("{} pasta(s)", cfg.roms_root.len());
                        list_row(p, m, r, "Pasta raiz no padrão Batocera (roms)", Some(&v), foc, Some(IC_LIBRARY));
                    } else {
                        let s = &SYSTEMS[i - 1];
                        let nf = cfg.folders.get(s.id).map(|v| v.len()).unwrap_or(0);
                        let v = format!("{} pasta(s) · {} jogos", nf, lib.count(s.sys));
                        list_row(p, m, r, s.name, Some(&v), foc, Some(IC_FOLDER));
                    }
                }
                hints(p, m, &[("A", "Abrir"), ("B", "Voltar")]);
                FoldersResult::None
            }
            Level::Roots | Level::System(_) => {
                let (title, mut items, target): (String, Vec<PathBuf>, PickTarget) = match self.level {
                    Level::Roots => ("Pastas raiz (roms)".into(), cfg.roms_root.clone(), PickTarget::Root),
                    Level::System(s) => (format!("Pastas de {}", s.info().name), cfg.folders.get(s.info().id).cloned().unwrap_or_default(), PickTarget::System(s.info().id.to_string())),
                    _ => unreachable!(),
                };
                // pastas automáticas (vindas das raízes) aparecem só como informação
                let auto: Vec<PathBuf> = match self.level {
                    Level::System(s) => {
                        // raízes escolhidas + a pasta "roms" ao lado do Fliperama.exe
                        let mut roots = cfg.roms_root.clone();
                        roots.push(crate::paths::exe_dir().join("roms"));
                        let mut v: Vec<PathBuf> = roots.iter().flat_map(|r| s.info().folders.iter().map(move |f| r.join(f))).filter(|d| d.is_dir()).collect();
                        v.dedup();
                        v
                    }
                    _ => Vec::new(),
                };
                let n = items.len() + 1 + auto.len();
                let mut res = FoldersResult::None;
                for nav in navs {
                    match nav {
                        Nav::Up => self.sel = self.sel.saturating_sub(1),
                        Nav::Down => self.sel = (self.sel + 1).min(n - 1),
                        Nav::Back => {
                            self.level = Level::Top;
                            self.sel = self.top_sel;
                            return FoldersResult::None;
                        }
                        Nav::Accept => {
                            if self.sel == items.len() {
                                return FoldersResult::Browse(target.clone());
                            }
                        }
                        Nav::ActionX => {
                            if self.sel < items.len() {
                                items.remove(self.sel);
                                match &target {
                                    PickTarget::Root => cfg.roms_root = items.clone(),
                                    PickTarget::System(id) => {
                                        cfg.folders.insert(id.clone(), items.clone());
                                    }
                                }
                                res = FoldersResult::Changed;
                            }
                        }
                        _ => {}
                    }
                }
                let n = items.len() + 1 + auto.len();
                self.sel = self.sel.min(n - 1);
                p.text(pos2(left, top), Align2::LEFT_TOP, &title, bold(m.px(52.0)), TEXT);
                p.text(pos2(left, top + m.px(66.0)), Align2::LEFT_TOP, "Adicione quantas pastas quiser; subpastas também são lidas", regular(m.px(22.0)), MUTED);
                for i in 0..n.min(visible) {
                    let r = Rect::from_min_size(pos2(list.left(), list.top() + i as f32 * row_h), vec2(list.width().min(m.px(1400.0)), row_h - m.px(8.0)));
                    let foc = if i == self.sel { 1.0 } else { 0.0 };
                    if i < items.len() {
                        let ok = items[i].is_dir();
                        list_row(p, m, r, &items[i].display().to_string(), Some(if ok { "" } else { "não encontrada" }), foc, Some(IC_FOLDER));
                    } else if i == items.len() {
                        list_row(p, m, r, "Adicionar pasta…", None, foc, Some(IC_ADD));
                    } else {
                        let d = &auto[i - items.len() - 1];
                        list_row(p, m, r, &d.display().to_string(), Some("automática"), foc * 0.6, Some(IC_LIBRARY));
                    }
                }
                let mut h: Vec<(&str, &str)> = vec![("A", "Adicionar")];
                if self.sel < items.len() {
                    h.push(("X", "Remover"));
                }
                h.push(("B", "Voltar"));
                hints(p, m, &h);
                res
            }
        }
    }
}
