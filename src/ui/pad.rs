//! Ilustrações dos controles e posições compartilhadas com os destaques.
use crate::i18n::tr;
use super::theme::*;
use super::widgets::*;
use crate::app::Session;
use crate::detect::Content;
use crate::input::*;
use crate::libretro::ffi::*;
use crate::systems::System;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Painter, Rect, Stroke, StrokeKind};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::OnceLock;
use zip::ZipArchive;

const ART: &[u8] = include_bytes!("../../assets/controles.zip");
const ART_WIDTH: f32 = 900.0;
const ART_HEIGHT: f32 = 540.0;

#[derive(Deserialize)]
struct Button {
    func: u8,
    name: String,
    center: [f32; 2],
    size: [f32; 2],
    tag: [f32; 2],
    circle: bool,
}

#[derive(Deserialize)]
struct Model {
    #[serde(default)]
    keyboard: bool,
    buttons: Vec<Button>,
}

#[derive(Deserialize)]
struct Catalogue {
    controls: HashMap<String, Model>,
}

fn archive() -> zip::result::ZipResult<ZipArchive<Cursor<&'static [u8]>>> {
    ZipArchive::new(Cursor::new(ART))
}

fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let mut zip = archive().expect("arquivo de controles embutido");
        let mut data = String::new();
        zip.by_name("controles/layouts.toml")
            .expect("posições dos botões")
            .read_to_string(&mut data)
            .expect("ler posições dos botões");
        toml::from_str(&data).expect("catálogo de controles válido")
    })
}

fn texture(p: &Painter, model: &'static str, keyboard: bool) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("ilustração de controle", model, keyboard));
    if let Some(texture) = p.ctx().data(|data| data.get_temp(id)) {
        return Some(texture);
    }
    let filename = if keyboard { "teclado.png" } else { "controle.png" };
    let mut zip = archive().ok()?;
    let mut entry = zip.by_name(&format!("controles/{model}/{filename}")).ok()?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).ok()?;
    let png = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [png.width() as usize, png.height() as usize], png.as_raw(),
    );
    let texture = p.ctx().load_texture(format!("{model}/{filename}"), image, egui::TextureOptions::LINEAR);
    p.ctx().data_mut(|data| data.insert_temp(id, texture.clone()));
    Some(texture)
}

pub fn variant(s: &Session) -> &'static str {
    use System::*;
    let source = &s.det.source;
    let content = match &s.det.content {
        Content::Archived { entry, .. } => Path::new(entry),
        Content::File(path) => path,
    };
    let extension = content.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
    let has_folder = |names: &[&str]| {
        source.ancestors().skip(1).filter_map(|dir| dir.file_name()?.to_str())
            .any(|part| names.iter().any(|name| part.eq_ignore_ascii_case(name)))
    };
    match s.det.system {
        Amiga => {
            let machine = s.rt.options.value("puae_model").unwrap_or_default().to_ascii_lowercase();
            let path = source.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if machine.contains("cd32") {
                "amigacd32"
            } else if machine.contains("1200") || machine.contains("4000") {
                "amiga1200"
            } else if machine.contains("500") || machine.contains("600") || machine.contains("2000") {
                "amiga500"
            } else if has_folder(&["amigacd32", "cd32"]) || path.contains("cd32") {
                "amigacd32"
            } else if has_folder(&["amiga1200"]) || path.contains("aga") || path.contains("a1200") {
                "amiga1200"
            } else {
                "amiga500"
            }
        }
        Msx => "msx1",
        Arcade => "fbneo",
        PcEngine if extension == "sgx" || has_folder(&["supergrafx"]) => "supergrafx",
        PcEngine if matches!(extension.as_str(), "cue" | "chd" | "ccd" | "m3u" | "iso") || has_folder(&["pcenginecd", "tg-cd"]) => "pcenginecd",
        _ => s.det.system.info().id,
    }
}

/// Controles de computador e arcade usam o rótulo oferecido pelo jogo/núcleo quando disponível.
pub struct Layout<'a> {
    id: &'static str,
    keyboard: bool,
    list: bool,
    buttons: Vec<(&'static Button, &'a str)>,
}

fn list_model(system: System) -> &'static Model {
    use System::*;
    const DIRECTIONS: &[(u32, &str)] = &[
        (JOYPAD_UP, "Direcional para cima"), (JOYPAD_DOWN, "Direcional para baixo"),
        (JOYPAD_LEFT, "Direcional para a esquerda"), (JOYPAD_RIGHT, "Direcional para a direita"),
    ];
    static POCKET: OnceLock<Model> = OnceLock::new();
    static CDI: OnceLock<Model> = OnceLock::new();
    static DEFAULT: OnceLock<Model> = OnceLock::new();
    let (slot, actions): (&_, &[(u32, &str)]) = match system {
        NeoGeoPocket | NeoGeoPocketColor => (&POCKET, &[(JOYPAD_B, "A"), (JOYPAD_A, "B"), (JOYPAD_START, "Option")]),
        PhilipsCdI => (&CDI, &[(JOYPAD_B, "Z"), (JOYPAD_A, "X"), (JOYPAD_X, "S"), (JOYPAD_Y, "A")]),
        // Sem ilustração: os botões do RetroPad; só ficam os que o núcleo informa, com o nome dele.
        _ => (&DEFAULT, &[
            (JOYPAD_B, "Botão B"), (JOYPAD_A, "Botão A"), (JOYPAD_Y, "Botão Y"), (JOYPAD_X, "Botão X"),
            (JOYPAD_L, "L"), (JOYPAD_R, "R"), (JOYPAD_L2, "L2"), (JOYPAD_R2, "R2"),
            (JOYPAD_L3, "L3"), (JOYPAD_R3, "R3"), (JOYPAD_SELECT, "Select"), (JOYPAD_START, "Start"),
        ]),
    };
    slot.get_or_init(|| {
        let count = DIRECTIONS.len() + actions.len();
        let cols = count.div_ceil(2);
        let top = (ART_HEIGHT - cols as f32 * 64.0) / 2.0 + 32.0;
        let buttons = DIRECTIONS.iter().chain(actions).enumerate().map(|(i, (func, name))| Button {
            func: *func as u8,
            name: (*name).into(),
            center: [ART_WIDTH * if i < cols { 0.26 } else { 0.74 }, top + (i % cols) as f32 * 64.0],
            size: [404.0, 52.0],
            tag: [0.0, 0.0],
            circle: false,
        }).collect();
        Model { keyboard: false, buttons }
    })
}

pub fn layout_for<'a>(system: System, id: &'static str, desc: &'a [(u32, String)]) -> Layout<'a> {
    let illustration = catalogue().controls.get(id);
    let model = illustration.unwrap_or_else(|| list_model(system));
    let list = illustration.is_none();
    let uses_descriptors = matches!(system, System::Arcade | System::Dos);
    let has_buttons = desc.iter().any(|(id, _)| !matches!(*id, JOYPAD_UP..=JOYPAD_RIGHT));
    let buttons = model.buttons.iter().filter_map(|button| {
        let func = u32::from(button.func);
        let reported = desc.iter().find(|(id, _)| *id == func).map(|(_, label)| label.trim());
        let has_fixed_position = matches!(func, JOYPAD_UP..=JOYPAD_RIGHT)
            || stick_direction(button.func).is_some() || matches!(button.func, JAGUAR_KEY_FIRST..=JAGUAR_KEY_LAST);
        if has_buttons && reported.is_none() && !has_fixed_position
        {
            return None;
        }
        let name = reported.filter(|name| (uses_descriptors || list) && !name.is_empty()).unwrap_or(&button.name);
        Some((button, name))
    }).collect();
    Layout { id, keyboard: model.keyboard, list, buttons }
}

impl Layout<'_> {
    pub fn len(&self) -> usize {
        self.buttons.len()
    }

    pub fn has_keyboard(&self) -> bool {
        self.keyboard
    }

    pub fn is_joystick(&self) -> bool {
        matches!(self.id, "amiga500" | "amiga1200" | "msx1" | "msx2" | "dos")
    }

    pub fn name(&self, i: usize) -> &str {
        tr(self.buttons[i].1)
    }

    pub fn func(&self, i: usize) -> u8 {
        self.buttons[i].0.func
    }

    pub fn step(&self, from: usize, dx: f32, dy: f32) -> usize {
        let Some((button, _)) = self.buttons.get(from) else { return from };
        let [fx, fy] = button.center;
        self.buttons.iter().enumerate().filter_map(|(i, (target, _))| {
            let vx = target.center[0] - fx;
            let vy = target.center[1] - fy;
            let along = vx * dx + vy * dy;
            let across = (vx * dy - vy * dx).abs();
            (along > 4.5).then_some((i, along + 2.2 * across))
        }).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(from, |(i, _)| i)
    }
}

pub struct Look<'a> {
    pub sel: Option<usize>,
    pub state: PadState,
    pub remap: &'a Remap,
    pub sticks: &'a StickRemap,
    pub ps: bool,
    pub keyboard: bool,
    pub t: f64,
    pub capturing: bool,
}

fn pressed(state: &PadState, func: u8) -> bool {
    match func {
        0..=15 => state.pressed(u32::from(func)),
        JAGUAR_KEY_FIRST..=JAGUAR_KEY_LAST => state.jaguar_key_pressed(func),
        _ => state.stick_pressed(func),
    }
}

fn keyboard_tag(func: u8) -> &'static str {
    match u32::from(func) {
        JOYPAD_B => "Z",
        JOYPAD_Y => "A",
        JOYPAD_SELECT => "Shift / ⌫",
        JOYPAD_START => "Enter",
        JOYPAD_UP => "↑",
        JOYPAD_DOWN => "↓",
        JOYPAD_LEFT => "←",
        JOYPAD_RIGHT => "→",
        JOYPAD_A => "X",
        JOYPAD_X => "S",
        JOYPAD_L => "Q",
        JOYPAD_R => "W",
        JOYPAD_L2 => "1",
        JOYPAD_R2 => "2",
        _ => "—",
    }
}

pub fn mapping(func: u8, remap: &Remap, sticks: &StickRemap, ps: bool, keyboard: bool) -> String {
    if keyboard && !matches!(func, JAGUAR_KEY_FIRST..=JAGUAR_KEY_LAST) {
        keyboard_tag(func).into()
    } else {
        tag_long(func, remap, sticks, ps)
    }
}

fn image_rect(r: Rect) -> Rect {
    let scale = (r.width() * 0.94 / ART_WIDTH).min(r.height() / ART_HEIGHT);
    Rect::from_center_size(r.center(), vec2(ART_WIDTH, ART_HEIGHT) * scale)
}

pub fn draw_keyboard(p: &Painter, r: Rect, l: &Layout<'_>) {
    if let Some(tex) = texture(p, l.id, true) {
        p.image(tex.id(), image_rect(r), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}

fn look_tag(func: u8, selected: bool, look: &Look<'_>) -> String {
    if selected && look.capturing {
        "?".into()
    } else if look.keyboard && !matches!(func, JAGUAR_KEY_FIRST..=JAGUAR_KEY_LAST) {
        keyboard_tag(func).into()
    } else {
        tag_for(func, look.remap, look.sticks, look.ps)
    }
}

pub fn draw(p: &Painter, r: Rect, l: &Layout<'_>, look: &Look<'_>) {
    let art = image_rect(r);
    let scale = art.width() / ART_WIDTH;
    if l.list {
        for (i, (button, name)) in l.buttons.iter().enumerate() {
            let selected = look.sel == Some(i);
            let active = pressed(&look.state, button.func);
            let [x, y] = button.center;
            let [w, h] = button.size;
            let row = Rect::from_center_size(art.min + vec2(x, y) * scale, vec2(w, h) * scale);
            let bg = if selected || active { ACCENT } else { Color32::from_rgb(39, 41, 56) };
            p.rect_filled(row, CornerRadius::from(8.0 * scale), bg);
            let inset = vec2(16.0 * scale, 0.0);
            let font = bold((20.0 * scale).max(11.0));
            p.text(row.left_center() + inset, Align2::LEFT_CENTER, tr(name), font.clone(), Color32::WHITE);
            p.text(row.right_center() - inset, Align2::RIGHT_CENTER, look_tag(button.func, selected, look), font, Color32::WHITE);
        }
        return;
    }
    let Some(tex) = texture(p, l.id, false) else { return };
    p.image(tex.id(), art, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    let pulse = (0.5 + 0.5 * (look.t * 4.0).sin()) as f32;
    for (i, (button, _)) in l.buttons.iter().enumerate() {
        let selected = look.sel == Some(i);
        let active = pressed(&look.state, button.func);
        let [x, y] = button.center;
        let center = art.min + vec2(x, y) * scale;
        if selected || active {
            let [w, h] = button.size;
            let color = if active { ACCENT } else { lerp_color(ACCENT, Color32::WHITE, 0.18 + 0.25 * pulse) };
            let frame = Rect::from_center_size(center, vec2(w, h) * scale).expand(2.5 * scale);
            let ink = Stroke::new((3.4 * scale).max(1.5), color);
            if button.circle {
                p.circle_stroke(center, frame.width() / 2.0, ink);
            } else {
                p.rect_stroke(frame, CornerRadius::from(7.0 * scale), ink, StrokeKind::Outside);
            }
        }

        let binding = look_tag(button.func, selected, look);
        if matches!(button.func, JAGUAR_KEY_FIRST..=JAGUAR_KEY_LAST) && binding == "—" && !selected {
            continue;
        }
        let [dx, dy] = button.tag;
        let label = p.layout_no_wrap(binding, bold((18.0 * scale).max(11.0)), Color32::WHITE);
        let size = label.size() + vec2(16.0, 5.0) * scale;
        let mut c = art.min + vec2(x + dx, y + dy) * scale;
        c.x = c.x.clamp(r.left() + size.x / 2.0, (r.right() - size.x / 2.0).max(r.left() + size.x / 2.0));
        let tag = Rect::from_center_size(c, size);
        let bg = if selected { ACCENT } else { Color32::from_rgba_unmultiplied(14, 16, 28, 238) };
        let radius = CornerRadius::from(tag.height() / 2.0);
        p.rect_filled(tag, radius, bg);
        p.rect_stroke(tag, radius, Stroke::new(1.0, Color32::from_white_alpha(56)), StrokeKind::Inside);
        p.galley(tag.center() - label.size() / 2.0, label, Color32::WHITE);
    }
}


/// Nome curto do botão físico (etiqueta no desenho).
pub fn phys_short(i: usize, ps: bool) -> &'static str {
    match (i, ps) {
        (PH_SOUTH, false) => "A",
        (PH_EAST, false) => "B",
        (PH_WEST, false) => "X",
        (PH_NORTH, false) => "Y",
        (PH_SOUTH, true) => "Xis",
        (PH_EAST, true) => "Bola",
        (PH_WEST, true) => "Quadrado",
        (PH_NORTH, true) => tr("Triângulo"),
        (PH_LB, false) => "LB",
        (PH_RB, false) => "RB",
        (PH_LT, false) => "LT",
        (PH_RT, false) => "RT",
        (PH_LB, true) => "L1",
        (PH_RB, true) => "R1",
        (PH_LT, true) => "L2",
        (PH_RT, true) => "R2",
        (PH_LS, false) => "LS",
        (PH_RS, false) => "RS",
        (PH_LS, true) => "L3",
        (PH_RS, true) => "R3",
        (PH_SELECT, false) => "Select",
        (PH_START, false) => "Start",
        (PH_SELECT, true) => "Share",
        (PH_START, true) => "Options",
        (PH_UP, _) => "↑",
        (PH_DOWN, _) => "↓",
        (PH_LEFT, _) => "←",
        (PH_RIGHT, _) => "→",
        _ => "?",
    }
}

/// Nome do botão físico por extenso (frases da tela).
pub fn phys_long(i: usize, ps: bool) -> String {
    match i {
        PH_SOUTH | PH_EAST | PH_WEST | PH_NORTH => format!("botão {}", phys_short(i, ps)),
        PH_UP => tr("direcional para cima").into(),
        PH_DOWN => tr("direcional para baixo").into(),
        PH_LEFT => tr("direcional para a esquerda").into(),
        PH_RIGHT => tr("direcional para a direita").into(),
        PH_LS => tr("apertar o analógico esquerdo").into(),
        PH_RS => tr("apertar o analógico direito").into(),
        _ => phys_short(i, ps).to_string(),
    }
}

const STICK_ARROWS: [&str; 4] = ["↑", "↓", "←", "→"];

fn stick_short(axis: usize) -> String {
    let prefix = if axis < 4 { "LS" } else { "RS" };
    format!("{prefix} {}", STICK_ARROWS[axis % 4])
}

pub fn stick_long(axis: usize) -> String {
    tr(match axis % 8 {
        0 => "analógico esquerdo para cima",
        1 => "analógico esquerdo para baixo",
        2 => "analógico esquerdo para a esquerda",
        3 => "analógico esquerdo para a direita",
        4 => "analógico direito para cima",
        5 => "analógico direito para baixo",
        6 => "analógico direito para a esquerda",
        _ => "analógico direito para a direita",
    }).into()
}

fn default_stick_direction(func: u8, sticks: &StickRemap) -> Option<usize> {
    let axis = stick_direction(func)?;
    (sticks[axis] == UNMAPPED).then_some(axis)
}

fn tag_for(func: u8, remap: &Remap, sticks: &StickRemap, ps: bool) -> String {
    let mut owners: Vec<String> = remap.iter().enumerate().filter(|(_, f)| **f == func)
        .map(|(p, _)| phys_short(p, ps).to_string()).collect();
    owners.extend(sticks.iter().enumerate().filter(|(_, f)| **f == func).map(|(i, _)| stick_short(i)));
    if owners.is_empty() {
        default_stick_direction(func, sticks).map_or_else(|| "—".into(), stick_short)
    } else {
        owners.join(" / ")
    }
}

fn tag_long(func: u8, remap: &Remap, sticks: &StickRemap, ps: bool) -> String {
    let mut owners: Vec<String> = remap.iter().enumerate().filter(|(_, f)| **f == func)
        .map(|(p, _)| phys_long(p, ps)).collect();
    owners.extend(sticks.iter().enumerate().filter(|(_, f)| **f == func).map(|(i, _)| stick_long(i)));
    if owners.is_empty() {
        let unassigned = if matches!(func, JAGUAR_KEY_FIRST..=JAGUAR_KEY_LAST) {
            tr("sem remapeamento")
        } else {
            tr("sem atribuição")
        };
        default_stick_direction(func, sticks).map_or_else(|| unassigned.into(), stick_long)
    } else {
        owners.join(tr(" ou "))
    }
}
