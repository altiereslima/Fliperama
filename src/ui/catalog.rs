use super::library::{Game, Library};
use super::theme::*;
use super::widgets::*;
use super::IC_SYNC;
use crate::i18n::{text as localized, tr};
use crate::input::Nav;
use crate::scrape::{self, Job, Progress, Selection, Target, ITEM_COUNT};
use crate::systems::System;
use egui::{pos2, vec2, Align2, Color32, Rect};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Eq)]
pub enum Scope {
    Library,
    System(System),
    Game(System, PathBuf),
}

impl Scope {
    fn games<'a>(&'a self, library: &'a Library) -> impl Iterator<Item = (System, &'a Game)> {
        library.systems.iter().flat_map(move |(&system, games)| {
            games
                .iter()
                .filter(move |game| match self {
                    Self::Library => true,
                    Self::System(selected) => *selected == system,
                    Self::Game(selected, path) => *selected == system && *path == game.path,
                })
                .map(move |game| (system, game))
        })
    }

    fn title<'a>(&'a self, library: &'a Library) -> &'a str {
        match self {
            Self::Library => tr("Biblioteca inteira"),
            Self::System(system) => system.info().name,
            Self::Game(system, path) => library
                .games(*system)
                .iter()
                .find(|game| game.path == *path)
                .map_or_else(|| tr("Jogo selecionado"), |game| game.name.as_str()),
        }
    }

    pub fn targets(&self, library: &Library, items: Selection) -> Vec<Target> {
        self.games(library)
            .filter(|(system, _)| scrape::supports(*system))
            .filter_map(|(system, game)| {
                let mut missing = missing(game);
                for (needs_item, selected) in missing.iter_mut().zip(items) {
                    *needs_item &= selected;
                }
                missing.contains(&true).then(|| Target {
                    system,
                    path: game.path.clone(),
                    name: game.name.clone(),
                    missing,
                })
            })
            .collect()
    }
}

fn missing(game: &Game) -> Selection {
    [
        game.image.is_none(),
        game.artwork[0].is_none(),
        game.artwork[1].is_none(),
        game.year.trim().is_empty(),
        game.developer.trim().is_empty(),
        game.genre.trim().is_empty(),
        game.players.trim().is_empty(),
    ]
}

#[derive(Default)]
struct Inventory {
    supported: usize,
    unsupported: usize,
    incomplete: usize,
    counts: [usize; ITEM_COUNT],
    missing_by_game: HashMap<Selection, usize>,
    game: Option<[String; ITEM_COUNT]>,
}

impl Inventory {
    fn read(scope: &Scope, library: &Library) -> Self {
        let mut result = Self::default();
        for (system, game) in scope.games(library) {
            if !scrape::supports(system) {
                result.unsupported += 1;
                continue;
            }
            result.supported += 1;
            let missing = missing(game);
            result.incomplete += usize::from(missing.contains(&true));
            *result.missing_by_game.entry(missing).or_default() += 1;
            for (count, missing) in result.counts.iter_mut().zip(missing) {
                *count += usize::from(missing);
            }
            if matches!(scope, Scope::Game(..)) {
                result.game = Some([
                    tr("Disponível").into(),
                    tr("Disponível").into(),
                    tr("Disponível").into(),
                    game.year.clone(),
                    game.developer.clone(),
                    game.genre.clone(),
                    game.players.clone(),
                ]);
            }
        }
        result
    }

    fn selected_games(&self, selected: Selection) -> usize {
        self.missing_by_game
            .iter()
            .filter_map(|(missing, count)| {
                missing
                    .iter()
                    .zip(selected)
                    .any(|(&missing, selected)| missing && selected)
                    .then_some(count)
            })
            .sum()
    }
}

pub struct Active {
    pub scope: Scope,
    pub job: Job,
}

pub enum Outcome {
    None,
    Back,
    Start(Selection),
    Cancel,
}

pub struct State {
    pub scope: Scope,
    selected: Selection,
    focus: usize,
    inventory: Option<Inventory>,
}

impl State {
    pub fn new(scope: Scope) -> Self {
        let mut selected = [matches!(scope, Scope::Game(..)); ITEM_COUNT];
        selected[0] = true;
        Self {
            scope,
            selected,
            focus: 0,
            inventory: None,
        }
    }

    pub fn frame(
        &mut self,
        p: &egui::Painter,
        m: &Metrics,
        library: &Library,
        scanned: bool,
        navs: &[Nav],
        active: Option<&Active>,
        result: Option<&(Scope, Progress)>,
    ) -> Outcome {
        if library.scanning {
            self.inventory = None;
        } else if self.inventory.is_none() || scanned {
            self.inventory = Some(Inventory::read(&self.scope, library));
        }
        let current = active.filter(|search| search.scope == self.scope);
        let inventory = self.inventory.as_ref();
        let counts = inventory.map_or([0; ITEM_COUNT], |info| info.counts);
        let rows = if inventory.is_some_and(|info| info.supported > 0) {
            ITEM_COUNT + 1
        } else {
            1
        };
        let all_selected = |selected: Selection| {
            counts
                .iter()
                .zip(selected)
                .all(|(&count, enabled)| count == 0 || enabled)
        };
        self.focus = self.focus.min(rows - 1);
        let mut outcome = Outcome::None;
        for &nav in navs {
            match nav {
                Nav::Back => return Outcome::Back,
                Nav::Up | Nav::Down => self.focus = nav.step_in_list(self.focus, rows),
                Nav::Accept if self.focus == 0 => {
                    if current.is_some() {
                        outcome = Outcome::Cancel;
                    } else if active.is_none()
                        && !library.scanning
                        && counts
                            .iter()
                            .zip(self.selected)
                            .any(|(&count, enabled)| count > 0 && enabled)
                    {
                        outcome = Outcome::Start(self.selected);
                    }
                }
                Nav::Accept | Nav::Left | Nav::Right
                    if self.focus > 0 && active.is_none() && !library.scanning =>
                {
                    let item = self.focus - 1;
                    if counts[item] > 0 {
                        self.selected[item] = match nav {
                            Nav::Left => false,
                            Nav::Right => true,
                            _ => !self.selected[item],
                        };
                    }
                }
                Nav::ActionX if active.is_none() && !library.scanning => {
                    let enable = !all_selected(self.selected);
                    self.selected = counts.map(|count| count > 0 && enable);
                }
                _ => {}
            }
        }

        let left = m.screen.left() + m.px(80.0);
        let right = m.screen.right() - m.px(80.0);
        let top = m.screen.top() + m.px(118.0);
        let width = right - left;
        let list_width = width * 0.58;
        p.text(
            pos2(left, top),
            Align2::LEFT_TOP,
            tr("Buscar capas e informações"),
            bold(m.px(48.0)),
            TEXT,
        );
        text_fit(
            p,
            pos2(left, top + m.px(66.0)),
            Align2::LEFT_TOP,
            self.scope.title(library),
            regular(m.px(24.0)),
            MUTED,
            width,
        );
        let list_top = top + m.px(132.0);
        let row_height = m.px(65.0);
        let action = if current.is_some() {
            tr("Cancelar busca")
        } else if inventory.is_some_and(|info| info.supported > 0 && info.incomplete == 0) {
            tr("Já está completo")
        } else if rows > 1
            && !counts
                .iter()
                .zip(self.selected)
                .any(|(&count, enabled)| count > 0 && enabled)
        {
            tr("Escolha o que buscar")
        } else {
            tr("Buscar itens selecionados")
        };
        let row = |i| {
            Rect::from_min_size(
                pos2(left, list_top + i as f32 * row_height),
                vec2(list_width, row_height - m.px(7.0)),
            )
        };
        list_row(
            p,
            m,
            row(0),
            action,
            None,
            f32::from(self.focus == 0),
            Some(IC_SYNC),
        );
        for i in 0..rows - 1 {
            let count = counts[i];
            let (value, edit) = if count == 0 {
                (
                    inventory
                        .and_then(|info| info.game.as_ref())
                        .map_or_else(|| tr("Completo").into(), |values| values[i].clone()),
                    false,
                )
            } else {
                let choice = if self.selected[i] {
                    tr("Buscar")
                } else {
                    tr("Ignorar")
                };
                if matches!(self.scope, Scope::Game(..)) {
                    (localized("Falta · {}", &[&choice]), active.is_none())
                } else {
                    (
                        localized("{} faltando · {}", &[&count, &choice]),
                        active.is_none(),
                    )
                }
            };
            if edit {
                list_row_edit(
                    p,
                    m,
                    row(i + 1),
                    tr(scrape::label(i)),
                    Some(&value),
                    f32::from(self.focus == i + 1),
                    None,
                );
            } else {
                list_row(
                    p,
                    m,
                    row(i + 1),
                    tr(scrape::label(i)),
                    Some(&value),
                    f32::from(self.focus == i + 1),
                    None,
                );
            }
        }

        let panel = Rect::from_min_max(
            pos2(left + list_width + m.px(40.0), list_top),
            pos2(right, list_top + m.px(440.0)),
        );
        glass(p, m, panel);
        let pos = pos2(panel.left() + m.px(30.0), panel.top() + m.px(26.0));
        p.text(
            pos,
            Align2::LEFT_TOP,
            tr("Resumo da busca"),
            bold(m.px(26.0)),
            TEXT,
        );
        let mut summary = Vec::new();
        if let Some(search) = current {
            let progress = search.job.progress;
            summary.push(localized(
                "{} de {} jogos verificados",
                &[&progress.checked, &progress.total],
            ));
            summary.push(search.job.current.as_ref().map_or_else(
                || tr("Consultando o catálogo Libretro…").into(),
                |name| localized("Verificando {}", &[name]),
            ));
        } else if active.is_some() {
            summary.push(tr("Já existe uma busca em andamento.").into());
        }
        if let Some((_, progress)) =
            result.filter(|(scope, _)| *scope == self.scope && current.is_none())
        {
            summary.push(if progress.cancelled {
                tr("Busca cancelada").into()
            } else {
                tr("Busca concluída").into()
            });
            summary.push(localized(
                "Atualizados: {} · Sem novos itens: {} · Falhas: {}",
                &[&progress.updated, &progress.unchanged, &progress.errors],
            ));
        }
        if library.scanning {
            summary.push(tr("Aguarde a biblioteca terminar de carregar.").into());
        } else if let Some(info) = inventory {
            if info.supported > 0 {
                summary.push(localized(
                    "Jogos com itens faltando: {} de {}",
                    &[&info.incomplete, &info.supported],
                ));
                if active.is_none() && info.incomplete > 0 {
                    summary.push(localized(
                        "Jogos nos itens selecionados: {}",
                        &[&info.selected_games(self.selected)],
                    ));
                }
            } else if info.unsupported == 0 {
                summary.push(tr("Nenhum jogo encontrado").into());
            }
            if info.unsupported > 0 {
                summary.push(localized(
                    "Jogos de sistemas sem catálogo: {}",
                    &[&info.unsupported],
                ));
            }
        }
        if rows > 1 && active.is_none() {
            summary.push(
                tr("Escolha os itens da lista e inicie a busca. A fonte é o catálogo Libretro.")
                    .into(),
            );
        }
        text_wrap(
            p,
            pos + vec2(0.0, m.px(48.0)),
            &summary.join("\n\n"),
            regular(m.px(22.0)),
            Color32::from_rgb(200, 204, 218),
            panel.width() - m.px(60.0),
            11,
        );
        let mut actions = vec![("‹ ›", tr("Mudar")), ("A", tr("Selecionar"))];
        if inventory.is_some_and(|info| info.incomplete > 0)
            && active.is_none()
            && !library.scanning
        {
            actions.push((
                "X",
                if all_selected(self.selected) {
                    tr("Desmarcar todos")
                } else {
                    tr("Marcar todos")
                },
            ));
        }
        actions.push(("B", tr("Voltar")));
        hints(p, m, &actions);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_scope_only_searches_selected_missing_items() {
        let first = Game {
            path: "first.nes".into(),
            image: Some("first.png".into()),
            year: "1989".into(),
            ..Game::default()
        };
        let second = Game {
            path: "second.nes".into(),
            ..Game::default()
        };
        let mut library = Library::new();
        library
            .systems
            .insert(System::Nes, vec![first.clone(), second]);
        let scope = Scope::Game(System::Nes, first.path.clone());
        let targets = scope.targets(&library, [true, true, false, true, false, false, false]);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].path, first.path);
        assert_eq!(
            targets[0].missing,
            [false, true, false, false, false, false, false]
        );
        let inventory = Inventory::read(&Scope::System(System::Nes), &library);
        assert_eq!(inventory.incomplete, 2);
        assert_eq!(inventory.counts, [1, 2, 2, 1, 2, 2, 2]);
        let selected = State::new(Scope::Library).selected;
        assert_eq!(inventory.selected_games(selected), 1);
        assert_eq!(inventory.selected_games([true; ITEM_COUNT]), 2);
    }
}
