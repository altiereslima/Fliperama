//! Telas de Configurações e de Pastas de jogos.

use super::browser::PickTarget;
use super::library::Library;
use super::theme::*;
use super::widgets::*;
use super::*;
use crate::config::Config;
use crate::gfx::{Filter, Scaling};
use crate::i18n::{self, text as localized, tr, LanguageChoice};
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
    Scrape,
}

pub struct SettingsState {
    sel: usize,
    edge: Option<super::edge::Menu>,
}

impl SettingsState {
    pub fn new() -> SettingsState {
        SettingsState { sel: 0, edge: None }
    }

    pub fn frame(&mut self, p: &egui::Painter, m: &Metrics, cfg: &mut Config, navs: &[Nav]) -> SettingsResult {
        if let Some(menu) = &mut self.edge {
            if !menu.frame(p, m, navs) { self.edge = None; }
            return SettingsResult::None;
        }
        use Row::*;
        let n = ROWS.len();
        let mut res = SettingsResult::None;
        for nav in navs {
            let dir = match nav {
                Nav::Left => -1,
                _ => 1,
            };
            match nav {
                Nav::Up | Nav::Down => self.sel = nav.step_in_list(self.sel, n),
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
                        ShaderNotice => {
                            cfg.show_shader_notice = !cfg.show_shader_notice;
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
                        Edge => {
                            if *nav == Nav::Accept { self.edge = Some(super::edge::Menu::new(false)); }
                            false
                        }
                        Controls => false,
                        Language => {
                            cfg.language = cycle(&LanguageChoice::ALL, cfg.language, dir);
                            i18n::set_language(cfg.language);
                            true
                        }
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
                        Scrape => {
                            if *nav == Nav::Accept { res = SettingsResult::Scrape; }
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
        p.text(pos2(left, top), Align2::LEFT_TOP, tr("Configurações"), bold(m.px(52.0)), TEXT);
        let onoff = |b: bool| if b { tr("Ligado") } else { tr("Desligado") };
        let w = m.px(980.0);
        let row_h = m.px(66.0);
        let list_y = top + m.px(110.0);
        let visible = ((m.screen.bottom() - m.px(94.0) - list_y) / row_h).floor().max(1.0) as usize;
        let first = self.sel.saturating_sub(visible / 2).min(n.saturating_sub(visible));
        for (i, row) in ROWS.iter().enumerate().skip(first).take(visible) {
            let (ic, label, val): (&str, &str, Option<String>) = match row {
                Filter_ => (IC_TV, tr("Filtro de tela"), Some(cfg.filter.label().to_string())),
                Scaling_ => (IC_TV, tr("Escala da imagem"), Some(cfg.scaling.label().to_string())),
                Retro => (IC_TV, tr("Fundo retrô no menu"), Some(onoff(cfg.retro_ui).into())),
                Vsync => (IC_SYNC, tr("Sincronia vertical (VSync)"), Some(onoff(cfg.vsync).into())),
                ShaderNotice => (IC_INFO, tr("Aviso de shaders"), Some(onoff(cfg.show_shader_notice).into())),
                Fps => (IC_INFO, tr("Mostrar FPS"), Some(onoff(cfg.show_fps).into())),
                Fullscreen => (IC_TV, tr("Tela cheia ou janela"), Some(tr(if cfg.fullscreen { "Tela cheia" } else { "Janela" }).into())),
                Volume => (IC_VOLUME, tr("Volume"), Some(format!("{:.0}%", cfg.volume * 100.0))),
                Sound => (IC_VOLUME, tr("Som"), Some(if cfg.muted { tr("Mudo").into() } else { tr("Ligado").into() })),
                Edge => (IC_GAME, "Xbox 360", Some("Xenia Edge".into())),
                Controls => (IC_GAME, tr("Controles"), None),
                Language => (IC_INFO, tr("Idioma"), Some(cfg.language.label().to_string())),
                Folders => (IC_LIBRARY, tr("Pastas de jogos"), None),
                Rescan => (IC_SYNC, tr("Procurar jogos novamente"), None),
                Scrape => (IC_SYNC, tr("Buscar capas e informações"), None),
                About => (IC_INFO, tr("Sobre o Fliperama"), None),
            };
            let r = Rect::from_min_size(pos2(left - m.px(10.0), list_y + (i - first) as f32 * row_h), vec2(w, row_h - m.px(8.0)));
            let foc = if self.sel == i { 1.0 } else { 0.0 };
            list_row_edit(p, m, r, label, val.as_deref().map(tr), foc, Some(ic));
        }
        // painel lateral: explicação / sobre
        let panel = Rect::from_min_max(pos2(left + w + m.px(60.0), top + m.px(110.0)), pos2(m.screen.right() - m.px(80.0), top + m.px(110.0) + row_h * 6.0));
        if panel.width() > m.px(300.0) {
            glass(p, m, panel);
            let text: String = match ROWS[self.sel] {
                Filter_ => tr("Nítido mantém os pixels definidos. Suave interpola. CRT imita as linhas de uma TV de tubo. LCD imita a tela de um portátil. Pixel AA suaviza o serrilhado das bordas sem borrar os pixels. Também dá para mudar durante o jogo.").into(),
                Scaling_ => tr("Proporção original ocupa o máximo da tela sem distorcer. Escala inteira deixa todos os pixels do mesmo tamanho. Esticar ocupa a tela toda.").into(),
                Retro => tr("Mosaico de consoles em pixel art passando devagar no fundo e linhas de varredura de TV de tubo.").into(),
                Vsync => tr("Sincroniza com a taxa da tela para movimento sem tremores. Desligue apenas se a tela tiver uma taxa muito diferente da do console.").into(),
                ShaderNotice => tr("Mostra uma mensagem enquanto o Xbox 360 carrega ou compila shaders.").into(),
                Fps => tr("Mostra a taxa de quadros no canto da tela durante o jogo.").into(),
                Fullscreen => tr("Pressione A ou use as setas para alternar entre tela cheia e janela. A escolha fica salva.").into(),
                Volume | Sound => tr("Volume geral do áudio dos jogos.").into(),
                Edge => tr("Gerencie os perfis, o idioma e todas as opções do Xenia Edge.").into(),
                Controls => tr("Os botões são ajustados por sistema, com o jogo aberto: aperte Select+Start (ou Esc) durante o jogo e escolha Controles. Lá aparece o desenho do controle, e cada botão pode fazer qualquer função do console.").into(),
                Language => tr("Use o idioma do Windows ou selecione um idioma para o Fliperama.").into(),
                Folders => tr("Escolha as pastas onde ficam os jogos de cada sistema, ou a pasta raiz no padrão Batocera (roms/megadrive, roms/snes…).").into(),
                Rescan => tr("Procura de novo os jogos em todas as pastas configuradas.").into(),
                Scrape => tr("Busca capas, capturas, telas de título e informações disponíveis no catálogo Libretro.").into(),
                About => localized(
                    "Fliperama 1.0\n\nDados e saves: {}\n\nAbra jogos arrastando o arquivo sobre o Fliperama.exe ou pela linha de comando.",
                    &[&crate::paths::data_dir().display()]
                ),
            };
            text_wrap(p, pos2(panel.left() + m.px(32.0), panel.top() + m.px(30.0)), &text, regular(m.px(22.0)), Color32::from_rgb(200, 204, 218), panel.width() - m.px(64.0), 14);
        }
        hints(p, m, &[("‹ ›", tr("Mudar")), ("A", tr("Selecionar")), ("B", tr("Voltar"))]);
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
    ShaderNotice,
    Fps,
    Fullscreen,
    Volume,
    Sound,
    Controls,
    Edge,
    Language,
    Folders,
    Rescan,
    Scrape,
    About,
}

/// Ordem das linhas: imagem, desempenho, áudio, biblioteca, sobre.
const ROWS: [Row; 16] = [Row::Fullscreen, Row::Filter_, Row::Scaling_, Row::Retro, Row::Vsync, Row::Fps, Row::Volume, Row::Sound, Row::Language, Row::Edge, Row::ShaderNotice, Row::Controls, Row::Folders, Row::Rescan, Row::Scrape, Row::About];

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
                        Nav::Up | Nav::Down => self.sel = nav.step_in_list(self.sel, n),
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
                p.text(pos2(left, top), Align2::LEFT_TOP, tr("Pastas de jogos"), bold(m.px(52.0)), TEXT);
                p.text(pos2(left, top + m.px(66.0)), Align2::LEFT_TOP, tr("Escolha onde ficam os jogos de cada sistema"), regular(m.px(22.0)), MUTED);
                let first = self.sel.saturating_sub(visible / 2).min(n.saturating_sub(visible));
                for (k, i) in (first..n.min(first + visible)).enumerate() {
                    let r = Rect::from_min_size(pos2(list.left(), list.top() + k as f32 * row_h), vec2(list.width().min(m.px(1200.0)), row_h - m.px(8.0)));
                    let foc = if i == self.sel { 1.0 } else { 0.0 };
                    if i == 0 {
                        let v = localized("{} pasta(s)", &[&cfg.roms_root.len()]);
                        list_row(p, m, r, tr("Pasta raiz no padrão Batocera (roms)"), Some(&v), foc, Some(IC_LIBRARY));
                    } else {
                        let s = &SYSTEMS[i - 1];
                        let nf = cfg.folders.get(s.id).map(|v| v.len()).unwrap_or(0);
                        let v = localized("{} pasta(s) · {} jogos", &[&nf, &lib.count(s.sys)]);
                        list_row(p, m, r, s.name, Some(&v), foc, Some(IC_FOLDER));
                    }
                }
                hints(p, m, &[("A", tr("Abrir")), ("B", tr("Voltar"))]);
                FoldersResult::None
            }
            Level::Roots | Level::System(_) => {
                let (title, mut items, target): (String, Vec<PathBuf>, PickTarget) = match self.level {
                    Level::Roots => (tr("Pastas raiz (roms)").into(), cfg.roms_root.clone(), PickTarget::Root),
                    Level::System(s) => (localized("Pastas de {}", &[&s.info().name]), cfg.folders.get(s.info().id).cloned().unwrap_or_default(), PickTarget::System(s.info().id.to_string())),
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
                        Nav::Up | Nav::Down => self.sel = nav.step_in_list(self.sel, n),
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
                p.text(pos2(left, top + m.px(66.0)), Align2::LEFT_TOP, tr("Adicione quantas pastas quiser; subpastas também são lidas"), regular(m.px(22.0)), MUTED);
                for i in 0..n.min(visible) {
                    let r = Rect::from_min_size(pos2(list.left(), list.top() + i as f32 * row_h), vec2(list.width().min(m.px(1400.0)), row_h - m.px(8.0)));
                    let foc = if i == self.sel { 1.0 } else { 0.0 };
                    if i < items.len() {
                        let ok = items[i].is_dir();
                        list_row(p, m, r, &items[i].display().to_string(), Some(if ok { "" } else { tr("não encontrada") }), foc, Some(IC_FOLDER));
                    } else if i == items.len() {
                        list_row(p, m, r, tr("Adicionar pasta…"), None, foc, Some(IC_ADD));
                    } else {
                        let d = &auto[i - items.len() - 1];
                        list_row(p, m, r, &d.display().to_string(), Some(tr("automática")), foc * 0.6, Some(IC_LIBRARY));
                    }
                }
                let mut h: Vec<(&str, &str)> = vec![("A", "Adicionar")];
                if self.sel < items.len() {
                    h.push(("X", "Remover"));
                }
                h.push(("B", tr("Voltar")));
                hints(p, m, &h);
                res
            }
        }
    }
}
