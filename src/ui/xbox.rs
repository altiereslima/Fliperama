use super::browser::{BrowserResult, BrowserState, XboxFile};
use super::theme::*;
use super::widgets::*;
use super::{Action, IC_INFO, IC_OPEN, IC_SYNC};
use crate::config::Config;
use crate::i18n::{text as localized, tr};
use crate::input::Nav;
use crate::xbox_content::{self, Game, PatchFile};
use crossbeam_channel::Receiver;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect};
use std::path::PathBuf;

pub struct State {
    game_path: PathBuf,
    title: String,
    game: Option<Game>,
    inspected: bool,
    selected: usize,
    pending: Option<(bool, Receiver<anyhow::Result<Game>>)>,
    browser: Option<(XboxFile, BrowserState)>,
    keyboard: Option<Keyboard>,
    profile: String,
    patches: Vec<PatchFile>,
    status: String,
}

impl State {
    pub fn new(game_path: PathBuf, title: String) -> Self {
        Self {
            game_path,
            title,
            game: None,
            inspected: false,
            selected: 0,
            pending: None,
            browser: None,
            keyboard: None,
            profile: xbox_content::profile(),
            patches: Vec::new(),
            status: String::new(),
        }
    }

    fn request(&mut self, update: Option<PathBuf>, actions: &mut Vec<Action>) {
        let (send, receive) = crossbeam_channel::bounded(1);
        self.pending = Some((update.is_some(), receive));
        self.status = String::new();
        actions.push(Action::XboxManage(self.game_path.clone(), update, send));
    }

    pub fn frame(
        &mut self,
        p: &egui::Painter,
        m: &Metrics,
        cfg: &Config,
        navs: &[Nav],
        actions: &mut Vec<Action>,
    ) -> bool {
        if !self.inspected {
            self.inspected = true;
            self.request(None, actions);
        }
        if let Some((update, receiver)) = &self.pending {
            let update = *update;
            match receiver.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    match result {
                        Ok(game) => {
                            self.game = Some(game);
                            self.patches = PatchFile::list_for(game.title);
                            self.status = if update {
                                tr("Atualização instalada. Reinicie o jogo para usar.").into()
                            } else {
                                String::new()
                            };
                        }
                        Err(error) => self.status = error.to_string(),
                    }
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.status = tr("O utilitário do Xbox 360 não respondeu.").into();
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {}
            }
        }
        if let Some((kind, browser)) = &mut self.browser {
            let kind = *kind;
            match browser.frame(p, m, cfg, navs, p.ctx()) {
                BrowserResult::Open(path) => {
                    self.browser = None;
                    match kind {
                        XboxFile::Patch => {
                            if let Some(game) = self.game {
                                match PatchFile::import(&path, game.title) {
                                    Ok(()) => {
                                        self.patches = PatchFile::list_for(game.title);
                                        self.status =
                                            tr("Patch importado. Confira as opções abaixo.").into();
                                    }
                                    Err(error) => self.status = error.to_string(),
                                }
                            }
                        }
                        XboxFile::Update => self.request(Some(path), actions),
                    }
                }
                BrowserResult::Close => self.browser = None,
                _ => {}
            }
            return true;
        }
        if let Some(keyboard) = &mut self.keyboard {
            if let Some(result) = keyboard.frame(p, m, navs) {
                self.keyboard = None;
                if let Some(name) = result {
                    self.status = match xbox_content::save_profile(&name) {
                        Ok(()) => {
                            self.profile = name;
                            tr("Perfil salvo. Reinicie o jogo para entrar com esse nome.").into()
                        }
                        Err(error) => error.to_string(),
                    };
                }
            }
            return true;
        }

        let groups: Vec<_> = self
            .patches
            .iter()
            .enumerate()
            .flat_map(|(file, patch)| {
                patch
                    .groups()
                    .enumerate()
                    .map(move |(index, (label, desc, on))| {
                        (file, index, label.to_owned(), desc.to_owned(), on)
                    })
            })
            .collect();
        let size = 3 + groups.len();
        self.selected = self.selected.min(size - 1);
        for &nav in navs {
            match nav {
                Nav::Back | Nav::Menu => return false,
                Nav::Up | Nav::Down => self.selected = nav.step_in_list(self.selected, size),
                Nav::Accept if self.selected == 2 => {
                    self.keyboard = Some(Keyboard::new(self.profile.clone()))
                }
                Nav::Accept
                    if self.selected < 2 && self.game.is_some() && self.pending.is_none() =>
                {
                    let kind = if self.selected == 0 {
                        XboxFile::Patch
                    } else {
                        XboxFile::Update
                    };
                    self.browser = Some((
                        kind,
                        BrowserState::xbox_file(
                            kind,
                            cfg,
                            self.game_path.parent().map(|path| path.to_owned()),
                        ),
                    ));
                }
                Nav::Accept | Nav::Left | Nav::Right if self.selected >= 3 => {
                    let (file, index, _, _, enabled) = groups[self.selected - 3];
                    let new = match nav {
                        Nav::Left => false,
                        Nav::Right => true,
                        _ => !enabled,
                    };
                    if new != enabled {
                        self.status = match self.patches[file].set(index, new) {
                            Ok(()) => tr("Alteração salva. Reinicie o jogo para aplicar.").into(),
                            Err(error) => error.to_string(),
                        };
                    }
                }
                _ => {}
            }
        }

        let left = m.screen.left() + m.px(80.0);
        let top = m.screen.top() + m.px(110.0);
        let width = m.screen.width() - m.px(160.0);
        let list_width = width * 0.56;
        p.text(
            pos2(left, top),
            Align2::LEFT_TOP,
            tr("Patches e atualizações"),
            bold(m.px(48.0)),
            TEXT,
        );
        text_fit(
            p,
            pos2(left, top + m.px(68.0)),
            Align2::LEFT_TOP,
            &self.title,
            regular(m.px(24.0)),
            MUTED,
            width,
        );
        let list_top = top + m.px(132.0);
        let row_height = m.px(64.0);
        let visible = ((m.screen.bottom() - list_top - m.px(100.0)) / row_height)
            .floor()
            .max(1.0) as usize;
        let first = self.selected.saturating_sub(visible - 1);
        let update = self
            .game
            .filter(|game| game.has_update)
            .map(|_| tr("Instalada"));
        for i in first..(first + visible).min(size) {
            let row = Rect::from_min_size(
                pos2(left, list_top + (i - first) as f32 * row_height),
                vec2(list_width, row_height - m.px(6.0)),
            );
            let focus = f32::from(i == self.selected);
            match i {
                0 => list_row(p, m, row, tr("Importar patch"), None, focus, Some(IC_OPEN)),
                1 => list_row(
                    p,
                    m,
                    row,
                    tr("Instalar atualização (TU)"),
                    update,
                    focus,
                    Some(IC_SYNC),
                ),
                2 => list_row(
                    p,
                    m,
                    row,
                    tr("Perfil local do Xbox 360"),
                    Some(if self.profile.is_empty() {
                        tr("Automático")
                    } else {
                        &self.profile
                    }),
                    focus,
                    Some(IC_INFO),
                ),
                _ => {
                    let (file, index, ref label, _, _) = groups[i - 3];
                    let enabled = self.patches[file]
                        .groups()
                        .nth(index)
                        .is_some_and(|(_, _, on)| on);
                    list_row_edit(
                        p,
                        m,
                        row,
                        label,
                        Some(if enabled {
                            tr("Ligado")
                        } else {
                            tr("Desligado")
                        }),
                        focus,
                        None,
                    );
                }
            }
        }
        let panel = Rect::from_min_size(
            pos2(left + list_width + m.px(44.0), list_top),
            vec2(width - list_width - m.px(44.0), m.px(435.0)),
        );
        glass(p, m, panel);
        let mut lines = Vec::new();
        if let Some(game) = self.game {
            let title = format!("{:08X}", game.title);
            let media = format!("{:08X}", game.media);
            lines.push(localized("Title ID {} · Media ID {}", &[&title, &media]));
        }
        if let Some((update, _)) = &self.pending {
            lines.push(
                tr(if *update {
                    "Instalando a atualização…"
                } else {
                    "Identificando o jogo…"
                })
                .into(),
            );
        } else if !self.status.is_empty() {
            lines.push(self.status.clone());
        }
        let explanation = match self.selected {
            0 => tr("Escolha um arquivo .patch.toml. O Xenia aplica apenas patches ativados que correspondem à versão do jogo."),
            1 => tr("Escolha o pacote original da atualização. O Fliperama confere o jogo e a edição antes de instalar."),
            2 => tr("Escolha o nome do perfil usado para salvar. Cada perfil mantém seus próprios saves."),
            _ => groups[self.selected - 3].3.as_str(),
        };
        if !explanation.is_empty() {
            lines.push(explanation.into());
        }
        text_wrap(
            p,
            pos2(panel.left() + m.px(30.0), panel.top() + m.px(28.0)),
            &lines.join("\n\n"),
            regular(m.px(23.0)),
            TEXT,
            panel.width() - m.px(60.0),
            11,
        );
        hints(p, m, &[("A", tr("Selecionar")), ("B", tr("Voltar"))]);
        true
    }
}

struct Keyboard {
    name: String,
    selected: usize,
    uppercase: bool,
}

impl Keyboard {
    const CHARS: &'static [u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    const COLS: usize = 7;
    const KEYS: usize = Self::CHARS.len() + 3;

    fn new(name: String) -> Self {
        Self {
            name,
            selected: 0,
            uppercase: true,
        }
    }

    fn valid(&self) -> bool {
        xbox_content::valid_profile(&self.name)
    }

    fn frame(&mut self, p: &egui::Painter, m: &Metrics, navs: &[Nav]) -> Option<Option<String>> {
        let rows = Self::KEYS.div_ceil(Self::COLS);
        for &nav in navs {
            match nav {
                Nav::Back | Nav::Menu => return Some(None),
                Nav::Left | Nav::Right => {
                    self.selected = (self.selected as isize + if nav == Nav::Left { -1 } else { 1 })
                        .rem_euclid(Self::KEYS as isize)
                        as usize
                }
                Nav::Up | Nav::Down => {
                    let row = nav.step_in_list(self.selected / Self::COLS, rows);
                    self.selected =
                        (row * Self::COLS + self.selected % Self::COLS).min(Self::KEYS - 1);
                }
                Nav::ActionX => {
                    self.name.pop();
                }
                Nav::ActionY => self.uppercase = !self.uppercase,
                Nav::Start if self.valid() => return Some(Some(self.name.trim_end().into())),
                Nav::Accept => match self.selected.saturating_sub(Self::CHARS.len()) {
                    2 if self.valid() => return Some(Some(self.name.trim_end().into())),
                    1 => {
                        self.name.pop();
                    }
                    _ if self.name.len() < 15 => {
                        if let Some(&byte) = Self::CHARS.get(self.selected) {
                            if !self.name.is_empty() || byte.is_ascii_alphabetic() {
                                self.name.push(if self.uppercase {
                                    byte.to_ascii_uppercase().into()
                                } else {
                                    byte.into()
                                });
                            }
                        } else if !self.name.is_empty() && !self.name.ends_with(' ') {
                            self.name.push(' ');
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        p.rect_filled(m.screen, CornerRadius::ZERO, Color32::from_black_alpha(190));
        let panel = Rect::from_center_size(m.screen.center(), vec2(m.px(1120.0), m.px(728.0)));
        let green = Color32::from_rgb(150, 215, 67);
        glass(p, m, panel);
        let left = panel.left() + m.px(46.0);
        let top = panel.top() + m.px(32.0);
        p.text(
            pos2(left, top),
            Align2::LEFT_TOP,
            tr("Perfil local do Xbox 360"),
            bold(m.px(36.0)),
            TEXT,
        );
        p.text(
            pos2(left, top + m.px(58.0)),
            Align2::LEFT_TOP,
            tr("Nome do perfil"),
            regular(m.px(21.0)),
            MUTED,
        );
        let field = Rect::from_min_size(
            pos2(left, top + m.px(90.0)),
            vec2(panel.width() - m.px(92.0), m.px(60.0)),
        );
        p.rect_filled(field, m.px(9.0), Color32::from_rgb(43, 52, 59));
        p.text(
            field.left_center() + vec2(m.px(20.0), 0.0),
            Align2::LEFT_CENTER,
            &self.name,
            bold(m.px(29.0)),
            TEXT,
        );
        p.text(
            field.right_center() - vec2(m.px(20.0), 0.0),
            Align2::RIGHT_CENTER,
            format!("{}/15", self.name.len()),
            regular(m.px(18.0)),
            MUTED,
        );
        let step = (field.width() + m.px(9.0)) / Self::COLS as f32;
        for i in 0..Self::KEYS {
            let key = Rect::from_min_size(
                pos2(
                    left + (i % Self::COLS) as f32 * step,
                    top + m.px(173.0 + 62.0 * (i / Self::COLS) as f32),
                ),
                vec2(step - m.px(9.0), m.px(52.0)),
            );
            let label = Self::CHARS.get(i).map_or_else(
                || [tr("Espaço"), tr("Apagar"), tr("Salvar")][i - Self::CHARS.len()].into(),
                |&byte| {
                    char::from(if self.uppercase {
                        byte.to_ascii_uppercase()
                    } else {
                        byte
                    })
                    .to_string()
                },
            );
            p.rect_filled(
                key,
                m.px(8.0),
                if self.selected == i {
                    green
                } else {
                    Color32::from_rgb(58, 70, 77)
                },
            );
            p.text(
                key.center(),
                Align2::CENTER_CENTER,
                label,
                bold(m.px(24.0)),
                if self.selected == i {
                    Color32::from_rgb(24, 36, 22)
                } else {
                    TEXT
                },
            );
        }
        p.text(
            pos2(left, panel.bottom() - m.px(125.0)),
            Align2::LEFT_TOP,
            tr("Use até 15 caracteres e comece com uma letra."),
            regular(m.px(21.0)),
            MUTED,
        );
        hints(
            p,
            m,
            &[
                ("A", tr("Digitar")),
                ("X", tr("Apagar")),
                ("Y", "Aa"),
                ("START", tr("Salvar")),
                ("B", tr("Voltar")),
            ],
        );
        None
    }
}
