//! Explorador de arquivos navegável pelo controle: abrir qualquer jogo ou
//! escolher uma pasta de ROMs.

use crate::i18n::{text as localized, tr};
use super::theme::*;
use super::widgets::*;
use super::*;
use crate::config::Config;
use crate::input::Nav;
use egui::{pos2, vec2, Align2, Rect};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub enum PickTarget {
    Root,
    System(String),
}

pub enum BrowseMode {
    OpenGame,
    PickFolder(PickTarget),
    XboxFile(XboxFile),
}

#[derive(Clone, Copy)]
pub enum XboxFile { Patch, Update }

pub enum BrowserResult {
    None,
    Close,
    Open(PathBuf),
    Picked(PickTarget, PathBuf),
}

#[derive(Clone, PartialEq)]
enum Kind {
    Drive,
    Shortcut,
    Dir,
    File,
}

#[derive(Clone)]
struct Entry {
    label: String,
    sub: String,
    path: PathBuf,
    kind: Kind,
}

pub struct BrowserState {
    mode: BrowseMode,
    dir: Option<PathBuf>,
    entries: Vec<Entry>,
    sel: usize,
    show_all: bool,
    history: Vec<usize>,
}

fn game_exts() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for s in crate::systems::SYSTEMS {
        for e in s.exts {
            if !v.contains(e) {
                v.push(e);
            }
        }
    }
    for e in ["cue", "chd", "iso", "m3u", "gdi", "cdi", "pbp", "cso", "bin", "img", "ccd", "zip", "7z", "neo", "j64"] {
        if !v.contains(&e) {
            v.push(e);
        }
    }
    v
}

impl BrowserState {
    pub fn open_game(cfg: &Config) -> BrowserState {
        let mut b = BrowserState { mode: BrowseMode::OpenGame, dir: None, entries: Vec::new(), sel: 0, show_all: false, history: Vec::new() };
        match cfg.last_browse.clone().filter(|p| p.is_dir()) {
            Some(d) => b.enter(Some(d), cfg),
            None => b.enter(None, cfg),
        }
        b
    }

    pub fn pick(target: PickTarget, cfg: &Config) -> BrowserState {
        let mut b = BrowserState { mode: BrowseMode::PickFolder(target), dir: None, entries: Vec::new(), sel: 0, show_all: false, history: Vec::new() };
        b.enter(None, cfg);
        b
    }

    pub fn xbox_file(kind: XboxFile, cfg: &Config, start: Option<PathBuf>) -> BrowserState {
        let mut browser = BrowserState { mode: BrowseMode::XboxFile(kind), dir: None, entries: Vec::new(), sel: 0, show_all: false, history: Vec::new() };
        browser.enter(start.filter(|path| path.is_dir()), cfg);
        browser
    }

    fn enter(&mut self, dir: Option<PathBuf>, cfg: &Config) {
        self.dir = dir;
        self.sel = 0;
        self.entries = match &self.dir {
            None => roots(cfg),
            Some(d) => self.list(d),
        };
    }

    fn list(&self, d: &Path) -> Vec<Entry> {
        let exts = game_exts();
        let pick = matches!(self.mode, BrowseMode::PickFolder(_));
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name.starts_with('$') {
                    continue;
                }
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_dir() {
                    dirs.push(Entry { label: name, sub: String::new(), path: e.path(), kind: Kind::Dir });
                } else if !pick {
                    let ext = e.path().extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                    let valid = match self.mode {
                        BrowseMode::XboxFile(XboxFile::Patch) => crate::xbox_content::patch_name(&e.file_name()),
                        BrowseMode::XboxFile(XboxFile::Update) => matches!(ext.as_str(), "" | "bin" | "tu" | "con" | "live" | "pirs"),
                        _ => exts.contains(&ext.as_str()) && !crate::detect::NOT_GAMES.contains(&ext.as_str()),
                    };
                    if self.show_all || valid {
                        let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                        files.push(Entry { label: name, sub: human(size), path: e.path(), kind: Kind::File });
                    }
                }
            }
        }
        let key = |e: &Entry| e.label.to_lowercase();
        dirs.sort_by_key(key);
        files.sort_by_key(key);
        dirs.extend(files);
        dirs
    }

    pub fn frame(&mut self, p: &egui::Painter, m: &Metrics, cfg: &Config, navs: &[Nav], ctx: &egui::Context) -> BrowserResult {
        let mut wrapped = false;
        for nav in navs {
            let n = self.entries.len();
            match nav {
                Nav::Up | Nav::Down => {
                    let next = nav.step_in_list(self.sel, n);
                    wrapped |= self.sel.abs_diff(next) > 1;
                    self.sel = next;
                }
                Nav::Left | Nav::PageLeft => self.sel = self.sel.saturating_sub(10),
                Nav::Right | Nav::PageRight => self.sel = (self.sel + 10).min(n.saturating_sub(1)),
                Nav::ActionX => {
                    self.show_all = !self.show_all;
                    let d = self.dir.clone();
                    let s = self.sel;
                    self.enter(d, cfg);
                    self.sel = s.min(self.entries.len().saturating_sub(1));
                }
                Nav::ActionY => {
                    if let (BrowseMode::PickFolder(t), Some(d)) = (&self.mode, &self.dir) {
                        return BrowserResult::Picked(t.clone(), d.clone());
                    }
                }
                Nav::Accept => {
                    if let Some(e) = self.entries.get(self.sel).cloned() {
                        match e.kind {
                            Kind::File => return BrowserResult::Open(e.path),
                            _ => {
                                self.history.push(self.sel);
                                self.enter(Some(e.path), cfg);
                            }
                        }
                    }
                }
                Nav::Menu if matches!(self.mode, BrowseMode::XboxFile(_)) => return BrowserResult::Close,
                Nav::Back => {
                    match &self.dir {
                        None => return BrowserResult::Close,
                        Some(d) => {
                            let parent = d.parent().map(|p| p.to_path_buf()).filter(|p| p != d);
                            self.enter(parent, cfg);
                            if let Some(s) = self.history.pop() {
                                self.sel = s.min(self.entries.len().saturating_sub(1));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // a lista pode ter mudado acima (entrou/saiu de uma pasta)
        let n = self.entries.len();
        let left = m.screen.left() + m.px(80.0);
        let top = m.screen.top() + m.px(118.0);
        let title = match &self.mode {
            BrowseMode::OpenGame => tr("Abrir jogo").to_string(),
            BrowseMode::PickFolder(PickTarget::Root) => tr("Escolher pasta raiz (roms)").to_string(),
            BrowseMode::XboxFile(XboxFile::Patch) => tr("Escolher patch (.patch.toml)").to_string(),
            BrowseMode::XboxFile(XboxFile::Update) => tr("Escolher atualização do Xbox 360 (TU)").to_string(),
            BrowseMode::PickFolder(PickTarget::System(id)) => localized("Pasta de {}", &[&crate::systems::System::from_id(id).map(|s| s.info().name).unwrap_or("")]),
        };
        p.text(pos2(left, top), Align2::LEFT_TOP, title, bold(m.px(48.0)), TEXT);
        let path = self.dir.as_ref().map(|d| d.display().to_string()).unwrap_or_else(|| tr("Este computador").into());
        text_fit(p, pos2(left, top + m.px(62.0)), Align2::LEFT_TOP, &path, regular(m.px(22.0)), MUTED, m.screen.width() - m.px(160.0));

        let list = Rect::from_min_max(pos2(left - m.px(10.0), top + m.px(120.0)), pos2(m.screen.right() - m.px(80.0), m.screen.bottom() - m.px(100.0)));
        let xbox_file = matches!(self.mode, BrowseMode::XboxFile(_));
        if n == 0 {
            let empty = if self.show_all { tr("Pasta vazia") }
                else if xbox_file { tr("Nenhum arquivo compatível aqui (X mostra todos os arquivos)") }
                else { tr("Nenhum jogo ou pasta aqui (X mostra todos os arquivos)") };
            p.text(pos2(left, list.top() + m.px(30.0)), Align2::LEFT_TOP, empty, regular(m.px(24.0)), MUTED);
        } else {
            self.sel = self.sel.min(n - 1);
            let row_h = m.px(60.0);
            let visible = (list.height() / row_h).floor().max(1.0);
            let target = (self.sel as f32 - (visible / 2.0 - 0.5)).clamp(0.0, (n as f32 - visible).max(0.0)) * row_h;
            let id = egui::Id::new(("br", path.clone()));
            let scroll = ctx.animate_value_with_time(id, target, if wrapped { 0.0 } else { 0.16 });
            let pl = p.with_clip_rect(list.expand2(vec2(m.px(20.0), 0.0)));
            let first = ((scroll / row_h).floor().max(0.0) as usize).min(n - 1);
            for i in first..(first + visible as usize + 2).min(n) {
                let e = &self.entries[i];
                let y = list.top() + i as f32 * row_h - scroll;
                let r = Rect::from_min_size(pos2(list.left(), y), vec2(list.width(), row_h - m.px(6.0)));
                let foc = ctx.animate_bool_with_time(egui::Id::new(("bri", path.clone(), i)), i == self.sel, 0.1);
                let icon = match e.kind {
                    Kind::Drive => IC_DRIVE,
                    Kind::Shortcut => IC_LIBRARY,
                    Kind::Dir => IC_FOLDER,
                    Kind::File => IC_GAME,
                };
                list_row(&pl, m, r, &e.label, if e.sub.is_empty() { None } else { Some(e.sub.as_str()) }, foc, Some(icon));
            }
        }
        let mut h: Vec<(&str, &str)> = vec![("A", tr("Abrir"))];
        if matches!(self.mode, BrowseMode::PickFolder(_)) && self.dir.is_some() {
            h.push(("Y", tr("Usar esta pasta")));
        } else {
            let filter = if xbox_file { tr("Só arquivos compatíveis") } else { tr("Só jogos") };
            h.push(("X", if self.show_all { filter } else { tr("Todos os arquivos") }));
        }
        h.push(("B", if self.dir.is_some() { tr("Subir") } else { tr("Voltar") }));
        hints(p, m, &h);
        BrowserResult::None
    }
}

fn roots(cfg: &Config) -> Vec<Entry> {
    let mut v = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in &cfg.roms_root {
        if r.is_dir() && seen.insert(r.clone()) {
            v.push(Entry { label: localized("Jogos: {}", &[&r.display()]), sub: tr("pasta raiz").into(), path: r.clone(), kind: Kind::Shortcut });
        }
    }
    for (id, dirs) in &cfg.folders {
        for d in dirs {
            if d.is_dir() && seen.insert(d.clone()) {
                let name = crate::systems::System::from_id(id).map(|s| s.info().name).unwrap_or(id);
                v.push(Entry { label: d.display().to_string(), sub: name.to_string(), path: d.clone(), kind: Kind::Shortcut });
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for (sub, label) in [("Desktop", tr("Área de trabalho")), ("Downloads", "Downloads"), ("Documents", "Documentos")] {
            let p = home.join(sub);
            if p.is_dir() {
                v.push(Entry { label: label.into(), sub: String::new(), path: p, kind: Kind::Shortcut });
            }
        }
    }
    for c in b'A'..=b'Z' {
        let p = PathBuf::from(format!("{}:\\", c as char));
        if p.exists() {
            v.push(Entry { label: localized("Disco {}:", &[&(c as char)]), sub: String::new(), path: p, kind: Kind::Drive });
        }
    }
    v
}

fn human(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1_048_575 => format!("{:.0} KB", n as f64 / 1024.0),
        1_048_576..=1_073_741_823 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}
