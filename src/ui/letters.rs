//! Jump to the first game of a group using the library's sort order.
use super::{
    library::{title_group, Game},
    theme::*,
    widgets::*,
};
use crate::{
    i18n::{text, tr},
    input::Nav,
};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect};

const COLS: usize = 9;
const VISIBLE_ROWS: usize = 4;

pub(super) struct Picker {
    initial: Option<char>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    Stay,
    Close,
    Artwork,
    Jump(usize),
}

struct Group {
    initial: Option<char>,
    start: usize,
    count: usize,
}

fn groups(games: &[Game]) -> Vec<Group> {
    let mut out = Vec::new();
    let mut start = 0;
    for chunk in games.chunk_by(|a, b| title_group(&a.name) == title_group(&b.name)) {
        out.push(Group {
            initial: title_group(&chunk[0].name),
            start,
            count: chunk.len(),
        });
        start += chunk.len();
    }
    out
}

impl Picker {
    pub fn new(games: &[Game], index: usize) -> Self {
        Self {
            initial: games.get(index).and_then(|g| title_group(&g.name)),
        }
    }

    fn cursor(&self, list: &[Group]) -> usize {
        list.iter()
            .position(|g| g.initial == self.initial)
            .unwrap_or(0)
    }

    pub fn input(&mut self, nav: Nav, games: &[Game]) -> Outcome {
        let list = groups(games);
        if list.is_empty() {
            return Outcome::Close;
        }
        let i = self.cursor(&list);
        let n = list.len();
        let next = match nav {
            Nav::Left | Nav::PageLeft => (i + n - 1) % n,
            Nav::Right | Nav::PageRight => (i + 1) % n,
            Nav::Up | Nav::Down => {
                let row = nav.step_in_list(i / COLS, n.div_ceil(COLS));
                (row * COLS + i % COLS).min(n - 1)
            }
            Nav::Back | Nav::Start | Nav::Menu => return Outcome::Close,
            Nav::ActionX => return Outcome::Artwork,
            Nav::Accept => return Outcome::Jump(list[i].start),
            _ => return Outcome::Stay,
        };
        self.initial = list[next].initial;
        Outcome::Stay
    }

    pub fn draw(&self, p: &Painter, m: &Metrics, games: &[Game], gallery: bool) {
        let list = groups(games);
        let cursor = self.cursor(&list);
        let Some(group) = list.get(cursor) else {
            return;
        };
        let rows = list.len().div_ceil(COLS);
        let visible = rows.min(VISIBLE_ROWS);
        let first = (cursor / COLS)
            .saturating_sub(visible / 2)
            .min(rows - visible)
            * COLS;
        let pitch = m.px(100.);
        let width = m.px(988.);
        let height = m.px(237.) + pitch * visible as f32;
        let panel = Rect::from_center_size(m.screen.center(), vec2(width, height));
        p.rect_filled(m.screen, 0., Color32::from_black_alpha(196));
        glass(p, m, panel);
        let left = panel.left() + m.px(50.);
        let top = panel.top() + m.px(42.);
        p.text(
            pos2(left, top),
            Align2::LEFT_TOP,
            tr("Ir para letra"),
            bold(m.px(38.)),
            TEXT,
        );
        let count = text(
            if group.count == 1 {
                "{} jogo"
            } else {
                "{} jogos"
            },
            &[&group.count],
        );
        p.text(
            pos2(panel.right() - m.px(50.), top + m.px(9.)),
            Align2::RIGHT_TOP,
            count,
            bold(m.px(23.)),
            MUTED,
        );
        for (i, g) in list.iter().enumerate().skip(first).take(visible * COLS) {
            let pos = pos2(
                left + pitch * (i % COLS) as f32,
                top + m.px(81.) + pitch * ((i - first) / COLS) as f32,
            );
            let rect = Rect::from_min_size(pos, vec2(m.px(88.), m.px(82.)));
            let active = i == cursor;
            p.rect_filled(
                rect,
                m.px(14.),
                if active {
                    ACCENT
                } else {
                    Color32::from_white_alpha(22)
                },
            );
            let letter = g.initial.unwrap_or('#').to_uppercase().to_string();
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                letter,
                bold(m.px(35.)),
                if active { Color32::WHITE } else { TEXT },
            );
        }
        text_fit(
            p,
            pos2(left, panel.bottom() - m.px(56.)),
            Align2::LEFT_CENTER,
            &games[group.start].name,
            bold(m.px(28.)),
            TEXT,
            panel.width() - m.px(100.),
        );
        let mut actions = vec![("A", tr("Selecionar"))];
        if gallery {
            actions.push(("X", tr("Trocar imagem")));
        }
        actions.push(("B", tr("Voltar")));
        hints(p, m, &actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initial_selects_first_title_and_skips_absent_groups() {
        let games: Vec<_> = ["1942", "Ace", "The Bard", "Battle", "Zelda"]
            .into_iter()
            .map(|s| Game {
                name: s.into(),
                ..Game::default()
            })
            .collect();
        let mut picker = Picker::new(&games, 3);
        assert_eq!(picker.input(Nav::Accept, &games), Outcome::Jump(2));
        picker.input(Nav::Right, &games);
        assert_eq!(picker.input(Nav::Accept, &games), Outcome::Jump(4));
        picker.input(Nav::Right, &games);
        assert_eq!(picker.input(Nav::Accept, &games), Outcome::Jump(0));
        assert_eq!(picker.input(Nav::Back, &games), Outcome::Close);
        assert_eq!(picker.input(Nav::Accept, &[]), Outcome::Close);
    }
}
