//! Gamepad navigation over the exact configuration exported by the embedded runner.
use super::{theme::*, widgets::*, xbox::Keyboard, IC_GAME, IC_INFO, IC_OPEN, IC_TUNE};
use crate::{
    edge::{choices, player, raw, Config},
    i18n::{text as localized, tr},
    input::Nav,
};
use anyhow::Result;
use egui::{pos2, vec2, Align2, Rect};

#[derive(Clone)]
enum Page {
    Home,
    Profiles,
    Group(String),
    Results(String),
}
#[derive(Clone)]
enum Row {
    Profiles,
    Group(String, usize),
    Search,
    Key(String, String),
    Slot(usize),
    Create,
    Delete(String),
}
enum Input {
    Search,
    Value(String, String),
    Name(usize),
}

pub(super) struct Menu {
    cfg: Option<Config>,
    page: Page,
    rows: Vec<Row>,
    cursor: usize,
    parent: usize,
    profiles_only: bool,
    keyboard: Option<(Keyboard, Input)>,
    confirm: Option<String>,
    status: String,
    target: usize,
}

fn category(name: &str) -> String {
    crate::i18n::xenia(&format!("@{name}")).map_or_else(|| label(name), |(text, _)| text.into())
}

fn label(key: &str) -> String {
    if let Some((name, _)) = crate::i18n::xenia(key) {
        return name.into();
    }
    let known = tr(match key {
        "lr_players" => "Controles conectados",
        "lr_follow_language" => "Usar idioma do Fliperama",
        "user_language" => "Idioma do Xbox 360",
        "user_country" => "País do Xbox 360",
        "draw_resolution_scale_x" => "Resolução interna horizontal",
        "draw_resolution_scale_y" => "Resolução interna vertical",
        "apply_patches" => "Aplicar patches",
        "apply_title_update" => "Aplicar atualizações de jogos",
        "guest_display_refresh_cap" => "Sincronizar o relógio do Xbox 360",
        "merge_tiled_frames" => "Otimização Vulkan (experimental)",
        "readback_resolve" => "Leitura de imagem da GPU",
        "framerate_limit" => "Limite de FPS",
        "gpu" => "API gráfica",
        "render_target_path_vulkan" => "Renderização Vulkan",
        "Console" => "Console",
        "Profiles" => "Perfis",
        "Storage" => "Armazenamento",
        "General" => "Geral",
        "Video" => "Vídeo",
        "Audio" => "Áudio",
        _ => key,
    });
    // Sem nome próprio (em inglês), a chave vira texto legível.
    if known != key || !key.contains('_') {
        return known.into();
    }
    let text = key.trim_start_matches("lr_").replace('_', " ");
    text[..1].to_uppercase() + &text[1..]
}

fn choice<'a>(key: &str, id: &str, name: &'a str) -> &'a str {
    match (key, id) {
        ("media_type", "auto") | ("spirv_version_override", "auto") => tr("Automático"),
        ("media_type", "hdd") => tr("Disco rígido"),
        ("media_type", "odd") => tr("Disco (DVD)"),
        ("apu", "nop") => tr("Sem som"),
        ("edram_tile_count", "standard") => tr("Padrão"),
        ("edram_tile_count", "extended") => tr("Estendida"),
        ("internal_display_resolution", "17") => tr("Personalizada"),
        ("occlusion_query", "fake") => tr("Simulado"),
        ("occlusion_query", "fast") => tr("Rápido"),
        ("occlusion_query", "fast-alt") => tr("Rápido alternativo"),
        ("occlusion_query", "strict") => tr("Exato"),
        ("xma_decoder", "old") => tr("Antigo"),
        ("xma_decoder", "new") => tr("Novo"),
        ("xma_decoder", "fake") => tr("Sem som"),
        ("user_language", _) => match id {
            "1" => "English", "2" => "日本語", "3" => "Deutsch", "4" => "Français", "5" => "Español", "6" => "Italiano",
            "7" => "한국어", "8" => "繁體中文", "9" => "Português", "11" => "Polski", "12" => "Русский", "13" => "Svenska",
            "14" => "Türkçe", "15" => "Norsk", "16" => "Nederlands", "17" => "简体中文", _ => name,
        },
        _ => name,
    }
}

fn display(cfg: &Config, cat: &str, k: &str) -> String {
    let v = cfg.get(cat, k);
    if let Some(b) = v.as_bool() {
        return tr(if b { "Ligado" } else { "Desligado" }).into();
    }
    let value = raw(v);
    if value.is_empty() {
        return tr("Padrão").into();
    }
    if ["token", "secret", "password", "private_key"]
        .iter()
        .any(|part| k.contains(part))
    {
        return "••••••".into();
    }
    match (k, value.as_str()) {
        ("user_country", "13") => "Brasil · 13".into(),
        ("user_country", "103") => "USA · 103".into(),
        ("user_country", "31") => "España · 31".into(),
        ("draw_resolution_scale_x" | "draw_resolution_scale_y", _) => format!("{value}×"),
        _ if !choices(k).is_empty() => choices(k)
            .iter()
            .find(|(id, _)| *id == value)
            .map(|(id, name)| {
                let name = choice(k, id, name);
                if *id == name {
                    name.to_string()
                } else {
                    format!("{name} · {id}")
                }
            })
            .unwrap_or(value),
        _ if value.chars().count() > 24 => {
            format!("{}…", value.chars().take(23).collect::<String>())
        }
        _ => value,
    }
}

impl Menu {
    pub fn new(profiles_only: bool) -> Self {
        let mut status = String::new();
        let cfg = Config::open()
            .and_then(|mut cfg| {
                cfg.prepare()?;
                Ok(cfg)
            })
            .map_err(|err| status = err.to_string())
            .ok();
        let mut menu = Self {
            cfg,
            page: if profiles_only {
                Page::Profiles
            } else {
                Page::Home
            },
            rows: vec![],
            cursor: 0,
            parent: 0,
            profiles_only,
            keyboard: None,
            confirm: None,
            status,
            target: 0,
        };
        menu.rebuild();
        menu
    }
    fn rebuild(&mut self) {
        let Some(c) = &self.cfg else { return };
        let mut rows = vec![];
        match &self.page {
            Page::Home => {
                rows.push(Row::Profiles);
                for k in [
                    "lr_follow_language",
                    "user_language",
                    "user_country",
                    "draw_resolution_scale_x",
                    "draw_resolution_scale_y",
                    "readback_resolve",
                    "guest_display_refresh_cap",
                    "apply_patches",
                    "merge_tiled_frames",
                ] {
                    if let Some(cat) = c.category(k) {
                        rows.push(Row::Key(cat, k.into()));
                    }
                }
                rows.push(Row::Search);
                for (cat, keys) in c.groups() {
                    if cat != "Profiles" {
                        rows.push(Row::Group(cat, keys.len()));
                    }
                }
            }
            Page::Profiles => {
                rows.push(Row::Key("Fliperama".into(), "lr_players".into()));
                self.target = self.target.min(c.count() - 1);
                for i in 0..c.count() {
                    rows.push(Row::Slot(i));
                }
                rows.push(Row::Create);
                let names = names(c);
                for name in names {
                    rows.push(Row::Delete(name));
                }
            }
            Page::Group(cat) => {
                if let Some((_, keys)) = c.groups().into_iter().find(|(s, _)| s == cat) {
                    for key in keys {
                        rows.push(Row::Key(cat.clone(), key));
                    }
                }
            }
            Page::Results(term) => {
                rows.push(Row::Search);
                let query = term.to_lowercase().replace(' ', "_");
                for (cat, keys) in c.groups() {
                    if cat == "Profiles" {
                        if keys.iter().any(|key| key.contains(&query))
                            || [
                                cat.as_str(),
                                &category(&cat),
                                tr("Gerenciar perfis"),
                                tr("Criar perfil"),
                                tr("Excluir perfil"),
                            ]
                            .iter()
                            .any(|s| s.to_lowercase().replace(' ', "_").contains(&query))
                        {
                            rows.push(Row::Profiles);
                        }
                        continue;
                    }
                    for k in keys {
                        if [k.as_str(), &label(&k), cat.as_str(), &category(&cat)]
                            .iter()
                            .any(|s| s.to_lowercase().replace(' ', "_").contains(&query))
                        {
                            rows.push(Row::Key(cat.clone(), k));
                        }
                    }
                }
            }
        }
        self.cursor = self.cursor.min(rows.len().saturating_sub(1));
        self.rows = rows;
    }

    fn enter(&mut self, page: Page) {
        if matches!(self.page, Page::Home) {
            self.parent = self.cursor;
        }
        self.page = page;
        self.cursor = 0;
        self.rebuild();
    }

    fn input(&mut self, what: Input, title: &str, text: String) {
        let profile = matches!(what, Input::Name(_));
        self.keyboard = Some((Keyboard::new(title.into(), text, profile), what));
    }

    fn act(&mut self, nav: Nav) -> Result<()> {
        let Some(row) = self.rows.get(self.cursor).cloned() else {
            return Ok(());
        };
        let c = self.cfg.as_mut().unwrap();
        let dir = if nav == Nav::Left { -1 } else { 1 };
        match row {
            Row::Profiles if nav == Nav::Accept => {
                self.enter(Page::Profiles);
                return Ok(());
            }
            Row::Group(group, _) if nav == Nav::Accept => {
                self.enter(Page::Group(group));
                return Ok(());
            }
            Row::Search if nav == Nav::Accept => {
                self.input(Input::Search, tr("Buscar configuração"), String::new());
                return Ok(());
            }
            Row::Key(cat, key) => {
                if key == "storage_root" || key == "gpu" {
                    return Ok(());
                }
                let v = c.get(&cat, &key);
                let text = if nav == Nav::ActionX {
                    let Some(default) = c.default(&cat, &key) else {
                        return Ok(());
                    };
                    raw(default)
                } else if let Some(value) = v.as_bool() {
                    (!value).to_string()
                } else if !choices(&key).is_empty() {
                    let options = choices(&key);
                    let value = raw(v);
                    let index = options
                        .iter()
                        .position(|(id, _)| *id == value)
                        .map(|j| (j as i64 + dir).rem_euclid(options.len() as i64) as usize)
                        .unwrap_or(0);
                    options[index].0.to_owned()
                } else if key == "lr_players" || key.starts_with("draw_resolution_scale_") {
                    let end = if key == "lr_players" { 4 } else { 7 };
                    ((v.as_integer().unwrap_or(1) - 1 + dir).rem_euclid(end) + 1).to_string()
                } else if nav == Nav::Accept {
                    let text = raw(v);
                    self.input(Input::Value(cat, key.clone()), &label(&key), text);
                    return Ok(());
                } else if let Some(value) = v.as_integer() {
                    value.saturating_add(dir).to_string()
                } else if let Some(value) = v.as_float() {
                    format!("{:.3}", value + dir as f64 / 10.0)
                } else {
                    return Ok(());
                };
                c.change(&cat, &key, &text)?;
            }
            Row::Slot(slot) => {
                self.target = slot;
                let all = names(c);
                if nav == Nav::Accept || all.is_empty() {
                    self.input(
                        Input::Name(slot),
                        &localized("Criar perfil para {}", &[&player(slot)]),
                        String::new(),
                    );
                    return Ok(());
                }
                let current = all.iter().position(|s| Some(s.as_str()) == c.slot(slot));
                let next = current
                    .map(|i| (i as i64 + dir).rem_euclid(all.len() as i64) as usize)
                    .unwrap_or(0);
                c.choose(slot, &all[next], false)?;
            }
            Row::Create => {
                if nav != Nav::Accept {
                    self.target = (self.target as i64 + dir).rem_euclid(c.count() as i64) as usize;
                    return Ok(());
                }
                self.input(
                    Input::Name(self.target),
                    &localized("Criar perfil para {}", &[&player(self.target)]),
                    String::new(),
                );
                return Ok(());
            }
            Row::Delete(name) if nav == Nav::Accept => {
                self.confirm = Some(name);
                return Ok(());
            }
            _ => return Ok(()),
        }
        self.status = tr("Salvo. Vale na próxima inicialização do jogo.").into();
        self.rebuild();
        Ok(())
    }

    pub fn frame(&mut self, p: &egui::Painter, m: &Metrics, navs: &[Nav]) -> bool {
        if let Some((keyboard, _)) = &mut self.keyboard {
            let Some(result) = keyboard.frame(p, m, navs) else {
                return true;
            };
            let (_, what) = self.keyboard.take().unwrap();
            if let Some(text) = result {
                let cfg = self.cfg.as_mut().unwrap();
                let r = match what {
                    Input::Name(i) => cfg.choose(i, &text, true),
                    Input::Value(cat, key) => cfg.change(&cat, &key, &text),
                    Input::Search => {
                        self.enter(Page::Results(text));
                        self.draw(p, m);
                        return true;
                    }
                };
                self.status = match r {
                    Ok(()) => tr("Salvo. Vale na próxima inicialização do jogo.").into(),
                    Err(e) => e.to_string(),
                };
                self.rebuild();
            }
        } else if let Some(name) = self.confirm.clone() {
            if navs.contains(&Nav::Back) || navs.contains(&Nav::Menu) {
                self.confirm = None;
            } else if navs.contains(&Nav::ActionY) {
                self.status = match self.cfg.as_mut().unwrap().remove(&name) {
                    Ok(()) => tr("Perfil removido da seleção. Os saves serão mantidos.").into(),
                    Err(e) => e.to_string(),
                };
                self.confirm = None;
                self.rebuild();
            }
        } else {
            for &nav in navs {
                if self.cfg.is_none() {
                    return !matches!(nav, Nav::Back | Nav::Menu);
                }
                self.status.clear();
                match nav {
                    Nav::Menu => return false,
                    Nav::Back => {
                        if self.profiles_only || matches!(self.page, Page::Home) {
                            return false;
                        }
                        self.page = Page::Home;
                        self.cursor = self.parent;
                        self.rebuild();
                    }
                    Nav::Up | Nav::Down => {
                        self.cursor = nav.step_in_list(self.cursor, self.rows.len())
                    }
                    Nav::PageLeft => self.cursor = self.cursor.saturating_sub(9),
                    Nav::PageRight => {
                        self.cursor = (self.cursor + 9).min(self.rows.len().saturating_sub(1))
                    }
                    Nav::ActionY => {
                        self.input(Input::Search, tr("Buscar configuração"), String::new())
                    }
                    Nav::ActionX if !matches!(self.rows.get(self.cursor), Some(Row::Key(..))) => {}
                    Nav::Left | Nav::Right | Nav::Accept | Nav::ActionX => {
                        if let Err(e) = self.act(nav) {
                            self.status = e.to_string();
                        }
                    }
                    _ => {}
                }
                if self.keyboard.is_some() || self.confirm.is_some() {
                    break;
                }
            }
        }
        self.draw(p, m);
        true
    }

    fn draw(&self, p: &egui::Painter, m: &Metrics) {
        let screen = m.screen;
        let x = screen.left() + m.px(80.);
        let y = screen.top() + m.px(119.);
        let title = match &self.page {
            Page::Home => tr("Opções do sistema").into(),
            Page::Profiles => tr("Perfis e controles").into(),
            Page::Results(term) => format!("{}  ·  {}", tr("Busca"), term),
            Page::Group(name) => category(name),
        };
        p.text(
            pos2(x, y),
            Align2::LEFT_TOP,
            "XBOX 360    /    XENIA EDGE",
            bold(m.px(21.)),
            ACCENT,
        );
        text_fit(
            p,
            pos2(x, y + m.px(30.)),
            Align2::LEFT_TOP,
            &title,
            bold(m.px(46.)),
            TEXT,
            screen.width() - m.px(365.),
        );
        let Some(c) = &self.cfg else {
            text_wrap(
                p,
                pos2(x, y + m.px(155.)),
                &self.status,
                regular(m.px(24.)),
                TEXT,
                screen.width() - m.px(160.),
                9,
            );
            hints(p, m, &[("B", tr("Voltar"))]);
            return;
        };
        p.text(
            pos2(screen.right() - m.px(85.), y + m.px(59.)),
            Align2::RIGHT_TOP,
            format!("{} / {}", self.cursor + 1, self.rows.len()),
            bold(m.px(21.)),
            MUTED,
        );
        let top = y + m.px(105.);
        let h = m.px(64.);
        let count = ((screen.bottom() - m.px(108.) - top) / h).floor().max(1.) as usize;
        let first = self
            .cursor
            .saturating_sub(count / 2)
            .min(self.rows.len().saturating_sub(count));
        let w = (screen.width() - m.px(210.)) * 0.61;
        let panel = Rect::from_min_max(
            pos2(x + w + m.px(48.), top),
            pos2(screen.right() - m.px(80.), screen.bottom() - m.px(140.)),
        );
        glass(p, m, panel);
        for (i, item) in self.rows.iter().enumerate().skip(first).take(count) {
            let rect =
                Rect::from_min_size(pos2(x, top + (i - first) as f32 * h), vec2(w, h - m.px(7.)));
            type Entry<'a> = (String, Option<String>, String, bool, Option<&'a str>);
            let (name, val, info, edit, icon): Entry<'_> = match item {
                Row::Profiles => (
                    tr("Gerenciar perfis").into(), Some(tr("Criar ou excluir").into()),
                    tr("Escolha um perfil para cada controle ou crie e exclua perfis pelo nome.").into(),
                    false, Some(IC_GAME),
                ),
                Row::Key(cat,key) => {
                    let help = match key.as_str() {
                        "lr_players" => tr("Cada controle entra com um perfil diferente. Os nomes automáticos seguem o idioma do console."),
                        "lr_follow_language" => tr("Usa o idioma do Fliperama ao iniciar o jogo. Alterar o país ou o idioma manualmente desliga esta opção."),
                        "user_country" | "user_language" if c.follow() => tr("Usa o idioma do Fliperama ao iniciar o jogo. Alterar o país ou o idioma manualmente desliga esta opção."),
                        "gpu" => tr("O Xenia Edge usa Vulkan no Windows."),
                        "merge_tiled_frames" => tr("Evita redesenhar partes da mesma cena. Pode usar mais memória de vídeo. Desligue se notar erros na imagem."),
                        "apply_patches" => tr("Lê os patches ativos na pasta patches ao lado do jogo e confere se são compatíveis com a versão em uso."),
                        "guest_display_refresh_cap" => tr("Mantém o ritmo do console em 50 ou 60 Hz. O VSync da tela fica nas configurações do Fliperama."),
                        "storage_root" => tr("O Fliperama controla a pasta de saves."),
                        _ => crate::i18n::xenia(key).map_or_else(|| c.help(key), |(_, help)| help),
                    };
                    let default = c.default(cat,key).map(|v| match v.as_bool() {
                        Some(on) => tr(if on { "Ligado" } else { "Desligado" }).into(),
                        None => raw(v),
                    }).unwrap_or_default();
                    let desc = format!("[{cat}]\n{key}\n\n{} {default}\n\n{help}",tr("Padrão"));
                    let arrows = !c.get(cat,key).is_str() || choices(key).len() > 1;
                    (label(key), Some(display(c,cat,key)), desc, arrows, None)
                }
                Row::Group(group,n) => (
                    category(group), Some(n.to_string()),
                    localized("{} opções em xenia-edge.config.toml",&[n]), false, Some(IC_TUNE),
                ),
                Row::Search => (
                    tr("Buscar configuração").into(), None,
                    tr("Busque pelo nome exibido ou pela chave no arquivo TOML.").into(),
                    false, Some(IC_OPEN),
                ),
                Row::Slot(i) => (
                    player(*i), Some(c.slot(*i).map(str::to_owned).unwrap_or_else(||localized("{} (automático)", &[&player(*i)]))),
                    tr("Use as setas para trocar o perfil deste controle. Pressione A para criar outro.").into(),
                    true, Some(IC_GAME),
                ),
                Row::Create => (
                    tr("Criar perfil").into(), Some(player(self.target)),
                    tr("Escolha o controle com as setas e pressione A para digitar o nome.").into(),
                    true, Some(IC_GAME),
                ),
                Row::Delete(name) => (
                    tr("Excluir perfil").into(), Some(name.clone()),
                    tr("O perfil será arquivado ao iniciar o jogo. Os saves ficam na pasta original.").into(),
                    false, Some(IC_INFO),
                ),
            };
            let focus = f32::from(self.cursor == i);
            if edit {
                list_row_edit(p, m, rect, &name, val.as_deref(), focus, icon);
            } else {
                list_row(p, m, rect, &name, val.as_deref(), focus, icon);
            }
            if i == self.cursor {
                let origin = panel.min + vec2(m.px(30.), m.px(30.));
                let width = panel.width() - m.px(60.);
                let lines = ((panel.height() - m.px(150.)) / m.px(28.))
                    .floor()
                    .clamp(1., 16.) as usize;
                text_wrap(p, origin, &info, regular(m.px(22.)), TEXT, width, lines);
                let status = if self.status.is_empty() {
                    tr("As alterações entram em vigor ao reiniciar o jogo.")
                } else {
                    &self.status
                };
                text_wrap(
                    p,
                    pos2(origin.x, panel.bottom() - m.px(110.)),
                    status,
                    bold(m.px(20.)),
                    if self.status.is_empty() {
                        MUTED
                    } else {
                        ACCENT
                    },
                    width,
                    3,
                );
            }
        }
        if let Some(name) = &self.confirm {
            p.rect_filled(screen, 0., egui::Color32::from_black_alpha(215));
            let r = Rect::from_center_size(screen.center(), vec2(m.px(860.), m.px(240.)));
            glass(p, m, r);
            p.text(
                r.center() - vec2(0., m.px(45.)),
                Align2::CENTER_CENTER,
                localized("Excluir o perfil {}?", &[name]),
                bold(m.px(32.)),
                TEXT,
            );
            text_wrap(
                p,
                r.left_center() + vec2(m.px(44.), 0.),
                tr("O perfil será arquivado ao iniciar o jogo. Os saves ficam na pasta original."),
                regular(m.px(23.)),
                MUTED,
                r.width() - m.px(88.),
                3,
            );
            hints(p, m, &[("Y", tr("Excluir perfil")), ("B", tr("Cancelar"))]);
        } else {
            let mut actions = vec![("A", tr("Selecionar")), ("LB / RB", tr("Página"))];
            if matches!(self.rows.get(self.cursor), Some(Row::Key(..))) {
                actions.push(("X", tr("Restaurar padrão")));
            }
            actions.extend([("Y", tr("Buscar")), ("B", tr("Voltar"))]);
            hints(p, m, &actions);
        }
    }
}
fn names(c: &Config) -> Vec<String> {
    let mut all: Vec<_> = c
        .accounts
        .values()
        .chain(c.pending.values())
        .cloned()
        .collect();
    all.sort_by_key(|n| n.to_ascii_lowercase());
    all.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    all
}
