//! Controles: gamepads (gilrs: XInput, Windows.Gaming.Input, DirectInput) e
//! teclado. Gera o estado libretro por porta e eventos de navegação da UI
//! (com repetição automática ao segurar o direcional).

use crate::libretro::ffi::*;
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use winit::keyboard::KeyCode;

pub const MAX_PORTS: usize = 4;

// Botões físicos do controle (posição, não o nome impresso): índice = bit.
pub const PH_SOUTH: usize = 0;
pub const PH_EAST: usize = 1;
pub const PH_WEST: usize = 2;
pub const PH_NORTH: usize = 3;
pub const PH_LB: usize = 4;
pub const PH_RB: usize = 5;
pub const PH_LT: usize = 6;
pub const PH_RT: usize = 7;
pub const PH_SELECT: usize = 8;
pub const PH_START: usize = 9;
pub const PH_LS: usize = 10;
pub const PH_RS: usize = 11;
pub const PH_UP: usize = 12;
pub const PH_DOWN: usize = 13;
pub const PH_LEFT: usize = 14;
pub const PH_RIGHT: usize = 15;
pub const PHYS_COUNT: usize = 16;
/// Botão físico sem função no jogo.
pub const UNMAPPED: u8 = 255;

/// Mapa botão físico -> função do controle emulado.
pub type Remap = [u8; PHYS_COUNT];

/// Alvos do teclado numérico do Jaguar: 0–9, asterisco e cerquilha.
pub const JAGUAR_KEY_FIRST: u8 = 20;
pub const JAGUAR_KEY_LAST: u8 = 31;
const LEFT_STICK_FIRST: u8 = 32;
const LEFT_STICK_LAST: u8 = 35;

/// Bindings independentes para cima, baixo, esquerda e direita de cada analógico.
pub type StickRemap = [u8; 8];
pub const DEFAULT_STICK_REMAP: StickRemap = [UNMAPPED; 8];
const STICK_DIRECTIONS: [(usize, i16); 8] = [
    (1, -1), (1, 1), (0, -1), (0, 1), (3, -1), (3, 1), (2, -1), (2, 1),
];

pub(crate) fn stick_direction(target: u8) -> Option<usize> {
    match target {
        16..=19 => Some(usize::from(target - 16) + 4),
        LEFT_STICK_FIRST..=LEFT_STICK_LAST => Some(usize::from(target - LEFT_STICK_FIRST)),
        _ => None,
    }
}

/// Padrão: a posição do botão no controle é a mesma do RetroPad (SNES).
pub const DEFAULT_REMAP: Remap = [
    JOYPAD_B as u8,
    JOYPAD_A as u8,
    JOYPAD_Y as u8,
    JOYPAD_X as u8,
    JOYPAD_L as u8,
    JOYPAD_R as u8,
    JOYPAD_L2 as u8,
    JOYPAD_R2 as u8,
    JOYPAD_SELECT as u8,
    JOYPAD_START as u8,
    JOYPAD_L3 as u8,
    JOYPAD_R3 as u8,
    JOYPAD_UP as u8,
    JOYPAD_DOWN as u8,
    JOYPAD_LEFT as u8,
    JOYPAD_RIGHT as u8,
];

#[derive(Clone, Copy, Default, Debug)]
pub struct PadState {
    pub buttons: u16,
    jaguar_keys: u16,
    /// lx, ly, rx, ry
    pub axes: [i16; 4],
    pub l2: i16,
    pub r2: i16,
}

impl PadState {
    pub fn pressed(&self, id: u32) -> bool {
        self.buttons & (1 << id) != 0
    }

    pub fn jaguar_key_pressed(&self, target: u8) -> bool {
        self.jaguar_keys & (1 << (target - JAGUAR_KEY_FIRST)) != 0
    }

    pub(crate) fn stick_pressed(&self, target: u8) -> bool {
        stick_direction(target).is_some_and(|direction| {
            let (axis, sign) = STICK_DIRECTIONS[direction];
            i32::from(self.axes[axis]) * i32::from(sign) > 16384
        })
    }

    fn apply(&mut self, target: u8) {
        match target {
            0..=15 => self.buttons |= 1 << target,
            JAGUAR_KEY_FIRST..=JAGUAR_KEY_LAST => self.jaguar_keys |= 1 << (target - JAGUAR_KEY_FIRST),
            _ => {
                if let Some(direction) = stick_direction(target) {
                    let (axis, sign) = STICK_DIRECTIONS[direction];
                    self.axes[axis] = sign * 32767;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Back,
    /// Botão Guide/Home, Esc ou Select+Start: abre/fecha o menu.
    Menu,
    PageLeft,
    PageRight,
    ActionX,
    ActionY,
    Start,
    Select,
}

impl Nav {
    pub fn step_in_list(self, selection: usize, len: usize) -> usize {
        let last = len.saturating_sub(1);
        let selection = selection.min(last);
        match self {
            Nav::Up if selection == 0 => last,
            Nav::Up => selection - 1,
            Nav::Down if selection == last => 0,
            Nav::Down => selection + 1,
            _ => selection,
        }
    }
}

#[cfg(test)]
#[test]
fn vertical_navigation_wraps_at_each_end_of_a_list() {
    assert_eq!(Nav::Up.step_in_list(0, 9), 8);
    assert_eq!(Nav::Down.step_in_list(8, 9), 0);
    assert_eq!(Nav::Up.step_in_list(4, 9), 3);
    assert_eq!(Nav::Down.step_in_list(4, 9), 5);
    for len in [0, 1] {
        assert_eq!(Nav::Up.step_in_list(0, len), 0);
        assert_eq!(Nav::Down.step_in_list(0, len), 0);
    }
}

struct Repeat {
    nav: Nav,
    next: Instant,
    count: u32,
}

pub struct Input {
    gilrs: Option<Gilrs>,
    ports: Vec<GamepadId>,
    pads: [PadState; MAX_PORTS],
    kb: PadState,
    nav: VecDeque<Nav>,
    held_dir: Option<Nav>,
    repeat: Option<Repeat>,
    combo_latch: bool,
    pub stick_to_dpad: bool,
    pub last_activity: Instant,
    /// O último aparelho usado foi o teclado (para as dicas na tela).
    pub last_keyboard: bool,
}

const DEAD: f32 = 0.25;

/// Botão do gilrs -> índice do botão físico (PH_*).
fn btn_to_phys(b: Button) -> Option<u32> {
    Some(match b {
        Button::South => PH_SOUTH,
        Button::East => PH_EAST,
        Button::West => PH_WEST,
        Button::North => PH_NORTH,
        Button::LeftTrigger => PH_LB,
        Button::RightTrigger => PH_RB,
        Button::LeftTrigger2 => PH_LT,
        Button::RightTrigger2 => PH_RT,
        Button::Select => PH_SELECT,
        Button::Start => PH_START,
        Button::LeftThumb => PH_LS,
        Button::RightThumb => PH_RS,
        Button::DPadUp => PH_UP,
        Button::DPadDown => PH_DOWN,
        Button::DPadLeft => PH_LEFT,
        Button::DPadRight => PH_RIGHT,
        _ => return None,
    } as u32)
}

fn key_to_retro(k: KeyCode) -> Option<u32> {
    Some(match k {
        KeyCode::ArrowUp => JOYPAD_UP,
        KeyCode::ArrowDown => JOYPAD_DOWN,
        KeyCode::ArrowLeft => JOYPAD_LEFT,
        KeyCode::ArrowRight => JOYPAD_RIGHT,
        KeyCode::KeyZ => JOYPAD_B,
        KeyCode::KeyX => JOYPAD_A,
        KeyCode::KeyA => JOYPAD_Y,
        KeyCode::KeyS => JOYPAD_X,
        KeyCode::KeyQ => JOYPAD_L,
        KeyCode::KeyW => JOYPAD_R,
        KeyCode::Digit1 => JOYPAD_L2,
        KeyCode::Digit2 => JOYPAD_R2,
        KeyCode::Enter => JOYPAD_START,
        KeyCode::ShiftRight | KeyCode::Backspace => JOYPAD_SELECT,
        _ => return None,
    })
}

impl Input {
    pub fn new() -> Input {
        let gilrs = match Gilrs::new() {
            Ok(g) => Some(g),
            Err(e) => {
                log::warn!("gamepads indisponíveis: {e}");
                None
            }
        };
        let mut s = Input {
            gilrs,
            ports: Vec::new(),
            pads: [PadState::default(); MAX_PORTS],
            kb: PadState::default(),
            nav: VecDeque::new(),
            held_dir: None,
            repeat: None,
            combo_latch: false,
            stick_to_dpad: true,
            last_activity: Instant::now(),
            last_keyboard: false,
        };
        if let Some(g) = &s.gilrs {
            for (id, gp) in g.gamepads() {
                if gp.is_connected() && s.ports.len() < MAX_PORTS {
                    log::info!("controle: {} ({:?})", gp.name(), gp.power_info());
                    s.ports.push(id);
                }
            }
        }
        s
    }

    pub fn connected_names(&self) -> Vec<String> {
        let Some(g) = &self.gilrs else { return vec![] };
        self.ports.iter().filter_map(|id| g.connected_gamepad(*id).map(|gp| gp.name().to_string())).collect()
    }

    fn port_of(&mut self, id: GamepadId) -> Option<usize> {
        if let Some(p) = self.ports.iter().position(|x| *x == id) {
            return Some(p);
        }
        if self.ports.len() < MAX_PORTS {
            self.ports.push(id);
            return Some(self.ports.len() - 1);
        }
        None
    }

    fn push_nav(&mut self, n: Nav) {
        self.nav.push_back(n);
        self.last_activity = Instant::now();
    }

    fn set_dir(&mut self, dir: Option<Nav>) {
        if dir == self.held_dir {
            return;
        }
        self.held_dir = dir;
        match dir {
            Some(d) => {
                self.push_nav(d);
                self.repeat = Some(Repeat { nav: d, next: Instant::now() + Duration::from_millis(380), count: 0 });
            }
            None => self.repeat = None,
        }
    }

    /// Processa eventos pendentes e indica atividade no controle.
    pub fn poll(&mut self) -> bool {
        let mut pad_active = false;
        let mut events = Vec::new();
        if let Some(g) = &mut self.gilrs {
            while let Some(ev) = g.next_event() {
                events.push(ev);
            }
        }
        for ev in events {
            match ev.event {
                EventType::Connected => {
                    let _ = self.port_of(ev.id);
                }
                EventType::Disconnected => {
                    if let Some(p) = self.ports.iter().position(|x| *x == ev.id) {
                        self.pads[p] = PadState::default();
                    }
                }
                EventType::ButtonPressed(b, _) => {
                    pad_active = true;
                    self.last_keyboard = false;
                    let Some(port) = self.port_of(ev.id) else { continue };
                    if let Some(id) = btn_to_phys(b) {
                        self.pads[port].buttons |= 1 << id;
                    }
                    match b {
                        Button::Mode => self.push_nav(Nav::Menu),
                        Button::South => self.push_nav(Nav::Accept),
                        Button::East => self.push_nav(Nav::Back),
                        Button::West => self.push_nav(Nav::ActionX),
                        Button::North => self.push_nav(Nav::ActionY),
                        Button::LeftTrigger => self.push_nav(Nav::PageLeft),
                        Button::RightTrigger => self.push_nav(Nav::PageRight),
                        Button::Start => self.push_nav(Nav::Start),
                        Button::Select => self.push_nav(Nav::Select),
                        _ => {}
                    }
                }
                EventType::ButtonReleased(b, _) => {
                    let Some(port) = self.port_of(ev.id) else { continue };
                    if let Some(id) = btn_to_phys(b) {
                        self.pads[port].buttons &= !(1 << id);
                    }
                }
                EventType::ButtonChanged(b, v, _) => {
                    let Some(port) = self.port_of(ev.id) else { continue };
                    let a = (v.clamp(0.0, 1.0) * 32767.0) as i16;
                    match b {
                        Button::LeftTrigger2 => self.pads[port].l2 = a,
                        Button::RightTrigger2 => self.pads[port].r2 = a,
                        _ => {}
                    }
                }
                EventType::AxisChanged(ax, v, _) => {
                    if v.abs() > 0.5 {
                        pad_active = true;
                        self.last_keyboard = false;
                    }
                    let Some(port) = self.port_of(ev.id) else { continue };
                    let i = match ax {
                        Axis::LeftStickX => 0,
                        Axis::LeftStickY => 1,
                        Axis::RightStickX => 2,
                        Axis::RightStickY => 3,
                        _ => continue,
                    };
                    // gilrs: Y positivo = cima; libretro: Y positivo = baixo
                    let v = if i % 2 == 1 { -v } else { v };
                    self.pads[port].axes[i] = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
                _ => {}
            }
        }
        // Direção para navegação: dpad ou analógico esquerdo de qualquer controle + teclado.
        // (controles: bits físicos; teclado: bits RetroPad)
        let mut dir = None;
        let pad_dirs = [PH_UP as u32, PH_DOWN as u32, PH_LEFT as u32, PH_RIGHT as u32];
        let kb_dirs = [JOYPAD_UP, JOYPAD_DOWN, JOYPAD_LEFT, JOYPAD_RIGHT];
        let all = self.pads.iter().map(|p| (p, pad_dirs)).chain(std::iter::once((&self.kb, kb_dirs)));
        for (p, [up, down, left, right]) in all {
            let lx = p.axes[0] as f32 / 32767.0;
            let ly = p.axes[1] as f32 / 32767.0;
            let d = if p.pressed(up) || ly < -0.5 {
                Some(Nav::Up)
            } else if p.pressed(down) || ly > 0.5 {
                Some(Nav::Down)
            } else if p.pressed(left) || lx < -0.5 {
                Some(Nav::Left)
            } else if p.pressed(right) || lx > 0.5 {
                Some(Nav::Right)
            } else {
                None
            };
            if d.is_some() {
                dir = d;
                break;
            }
        }
        self.set_dir(dir);
        if let Some(r) = &mut self.repeat {
            if Instant::now() >= r.next {
                let n = r.nav;
                r.count += 1;
                let ms = if r.count > 12 { 35 } else if r.count > 4 { 60 } else { 95 };
                r.next = Instant::now() + Duration::from_millis(ms);
                self.push_nav(n);
            }
        }
        // Select + Start juntos = menu
        let combo = self.pads.iter().any(|p| p.pressed(PH_SELECT as u32) && p.pressed(PH_START as u32));
        if combo && !self.combo_latch {
            self.push_nav(Nav::Menu);
        }
        self.combo_latch = combo;
        pad_active
    }

    pub fn on_key(&mut self, key: KeyCode, pressed: bool) {
        if pressed {
            self.last_keyboard = true;
        }
        if let Some(id) = key_to_retro(key) {
            if pressed {
                self.kb.buttons |= 1 << id;
            } else {
                self.kb.buttons &= !(1 << id);
            }
        }
        if pressed {
            let n = match key {
                KeyCode::Escape | KeyCode::F1 => Some(Nav::Menu),
                KeyCode::Enter | KeyCode::KeyX | KeyCode::Space => Some(Nav::Accept),
                KeyCode::Backspace | KeyCode::KeyZ => Some(Nav::Back),
                KeyCode::KeyQ | KeyCode::PageUp => Some(Nav::PageLeft),
                KeyCode::KeyW | KeyCode::PageDown => Some(Nav::PageRight),
                KeyCode::KeyA => Some(Nav::ActionX),
                KeyCode::KeyS => Some(Nav::ActionY),
                KeyCode::Tab => Some(Nav::Start),
                KeyCode::ShiftRight => Some(Nav::Select),
                _ => None,
            };
            if let Some(n) = n {
                self.push_nav(n);
            }
        }
    }

    pub fn drain_nav(&mut self) -> Vec<Nav> {
        self.nav.drain(..).collect()
    }

    pub fn clear_nav(&mut self) {
        self.nav.clear();
    }

    /// Estado de uma porta para o núcleo, já com o remapeamento dos botões
    /// (teclado soma na porta 0, sem remapeamento).
    pub fn pad(&self, port: usize, remap: &Remap, sticks: &StickRemap) -> PadState {
        let raw = self.pads.get(port).copied().unwrap_or_default();
        let mut p = Self::map_pad(raw, remap, sticks);
        if port == 0 {
            p.buttons |= self.kb.buttons;
        }
        if self.stick_to_dpad {
            let (lx, ly) = (p.axes[0] as f32 / 32767.0, p.axes[1] as f32 / 32767.0);
            if lx < -0.5 {
                p.buttons |= 1 << JOYPAD_LEFT;
            }
            if lx > 0.5 {
                p.buttons |= 1 << JOYPAD_RIGHT;
            }
            if ly < -0.5 {
                p.buttons |= 1 << JOYPAD_UP;
            }
            if ly > 0.5 {
                p.buttons |= 1 << JOYPAD_DOWN;
            }
        }
        // zona morta
        for a in p.axes.iter_mut() {
            if (*a as f32 / 32767.0).abs() < DEAD {
                *a = 0;
            }
        }
        p
    }

    fn map_pad(raw: PadState, remap: &Remap, sticks: &StickRemap) -> PadState {
        let mut phys = raw.buttons;
        if raw.l2 > 16000 {
            phys |= 1 << PH_LT;
        }
        if raw.r2 > 16000 {
            phys |= 1 << PH_RT;
        }
        let mut pad = PadState { buttons: 0, l2: 0, r2: 0, ..raw };
        for (&target, (axis, sign)) in sticks.iter().zip(STICK_DIRECTIONS) {
            if target <= LEFT_STICK_LAST && i32::from(raw.axes[axis]) * i32::from(sign) > 0 {
                pad.axes[axis] = 0;
            }
        }
        for (physical, &target) in remap.iter().enumerate() {
            if phys & (1 << physical) != 0 {
                pad.apply(target);
            }
        }
        for (&target, (axis, sign)) in sticks.iter().zip(STICK_DIRECTIONS) {
            if i32::from(raw.axes[axis]) * i32::from(sign) > 16384 {
                pad.apply(target);
            }
        }
        for (i, value) in [(PH_LT, raw.l2), (PH_RT, raw.r2)] {
            match remap[i] as u32 {
                JOYPAD_L2 => pad.l2 = pad.l2.max(value),
                JOYPAD_R2 => pad.r2 = pad.r2.max(value),
                _ => {}
            }
        }
        pad
    }

    /// Botões físicos segurados agora em qualquer controle (bits PH_*).
    pub fn held_phys(&self) -> u16 {
        let mut b = 0;
        for p in &self.pads {
            b |= p.buttons;
            if p.l2 > 16000 {
                b |= 1 << PH_LT;
            }
            if p.r2 > 16000 {
                b |= 1 << PH_RT;
            }
        }
        b
    }

    /// Analógicos (lx, ly, rx, ry) do controle que estiver mexendo.
    pub fn sticks(&self) -> [f32; 4] {
        let p = self.pads.iter().max_by_key(|p| p.axes.iter().map(|a| (*a as i32).abs()).max().unwrap_or(0)).copied().unwrap_or_default();
        p.axes.map(|a| {
            let v = a as f32 / 32767.0;
            if v.abs() < 0.12 {
                0.0
            } else {
                v
            }
        })
    }

    /// O primeiro controle é de PlayStation? (rótulos Cruz/Bola/Quadrado/Triângulo)
    pub fn playstation_style(&self) -> bool {
        self.connected_names()
            .first()
            .map(|n| {
                let n = n.to_lowercase();
                ["playstation", "dualshock", "dualsense", "ps3", "ps4", "ps5", "sony", "wireless controller"].iter().any(|k| n.contains(k))
            })
            .unwrap_or(false)
    }

    pub fn any_gamepad(&self) -> bool {
        !self.ports.is_empty()
    }
}

#[cfg(test)]
mod remap_tests {
    use super::*;

    #[test]
    fn unassigned_sticks_keep_both_analog_axes() {
        let raw = PadState { axes: [-28000, -25000, 21000, 18000], ..PadState::default() };
        let mapped = Input::map_pad(raw, &DEFAULT_REMAP, &DEFAULT_STICK_REMAP);
        assert_eq!(mapped.axes, raw.axes);
    }

    #[test]
    fn left_up_can_press_n64_c_up_without_also_moving_left_stick_up() {
        let raw = PadState { axes: [8000, -26000, 0, 0], ..PadState::default() };
        let mut sticks = DEFAULT_STICK_REMAP;
        sticks[0] = 16;
        let mapped = Input::map_pad(raw, &DEFAULT_REMAP, &sticks);
        assert_eq!(mapped.axes, [8000, 0, 0, -32767]);
        let opposite = PadState { axes: [8000, 26000, 0, 0], ..raw };
        assert_eq!(Input::map_pad(opposite, &DEFAULT_REMAP, &sticks).axes, opposite.axes);
    }

    #[test]
    fn a_stick_direction_can_press_a_regular_button() {
        let raw = PadState { axes: [0, 0, 27500, 0], ..PadState::default() };
        let mut sticks = DEFAULT_STICK_REMAP;
        sticks[7] = JOYPAD_B as u8;
        let mapped = Input::map_pad(raw, &DEFAULT_REMAP, &sticks);
        assert!(mapped.pressed(JOYPAD_B));
        assert_eq!(mapped.axes, [0; 4]);
    }

    #[test]
    fn right_stick_can_drive_the_left_stick() {
        let raw = PadState { axes: [8000, 0, 27500, 0], ..PadState::default() };
        let mut sticks = DEFAULT_STICK_REMAP;
        sticks[7] = LEFT_STICK_FIRST;
        let mapped = Input::map_pad(raw, &DEFAULT_REMAP, &sticks);
        assert_eq!(mapped.axes, [8000, -32767, 0, 0]);
        assert!(mapped.stick_pressed(LEFT_STICK_FIRST));
        assert!(!mapped.stick_pressed(19));
    }

    #[test]
    fn jaguar_keypad_keeps_button_and_stick_assignments_separate_from_retropad() {
        let raw = PadState {
            buttons: 1 << PH_WEST,
            axes: [0, -26000, 0, 0],
            ..PadState::default()
        };
        let mut remap = DEFAULT_REMAP;
        remap[PH_WEST] = JAGUAR_KEY_LAST;
        let mut sticks = DEFAULT_STICK_REMAP;
        let seven = JAGUAR_KEY_FIRST + 7;
        sticks[0] = seven;
        let mapped = Input::map_pad(raw, &remap, &sticks);
        assert!(mapped.jaguar_key_pressed(JAGUAR_KEY_LAST));
        assert!(mapped.jaguar_key_pressed(seven));
        assert!(!mapped.jaguar_key_pressed(seven + 1));
        assert_eq!(mapped.buttons, 0);
        assert_eq!(mapped.axes, [0; 4]);
    }
}
