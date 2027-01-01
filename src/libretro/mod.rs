//! Frontend libretro: carrega o núcleo (DLL), responde ao ambiente e roda quadros.
//!
//! Os callbacks da libretro são funções C sem ponteiro de contexto, então a
//! instância ativa fica num ponteiro global (`RT`). Só existe um jogo rodando
//! por vez e tudo acontece na thread principal (a do OpenGL).

pub mod ffi;
pub mod options;
pub mod vulkan;

use crate::audio::AudioOut;
use crate::detect::{Content, Detection};
use crate::gfx::{PixFmt, Video};
use crate::input::PadState;
use crate::systems::System;
use anyhow::{anyhow, bail, Context, Result};
use ffi::*;
use libloading::{Library, Symbol};
use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int, c_uint};
use std::path::{Path, PathBuf};
use std::time::Instant;

extern "C" {
    fn fliperama_core_log(level: c_int, fmt: *const c_char, ...);
    fn fliperama_set_log_sink(f: extern "C" fn(c_int, *const c_char));
}

extern "C" fn log_sink(level: c_int, msg: *const c_char) {
    let m = unsafe { CStr::from_ptr(msg) }.to_string_lossy();
    let m = m.trim_end();
    match level {
        3 => log::error!(target: "core", "{m}"),
        2 => log::warn!(target: "core", "{m}"),
        1 => log::info!(target: "core", "{m}"),
        _ => log::debug!(target: "core", "{m}"),
    }
}

/// Funções exportadas pelo núcleo.
struct CoreFns {
    init: unsafe extern "C" fn(),
    deinit: unsafe extern "C" fn(),
    api_version: unsafe extern "C" fn() -> c_uint,
    get_system_info: unsafe extern "C" fn(*mut retro_system_info),
    get_system_av_info: unsafe extern "C" fn(*mut retro_system_av_info),
    set_environment: unsafe extern "C" fn(retro_environment_t),
    set_video_refresh: unsafe extern "C" fn(retro_video_refresh_t),
    set_audio_sample: unsafe extern "C" fn(retro_audio_sample_t),
    set_audio_sample_batch: unsafe extern "C" fn(retro_audio_sample_batch_t),
    set_input_poll: unsafe extern "C" fn(retro_input_poll_t),
    set_input_state: unsafe extern "C" fn(retro_input_state_t),
    set_controller_port_device: unsafe extern "C" fn(c_uint, c_uint),
    reset: unsafe extern "C" fn(),
    run: unsafe extern "C" fn(),
    serialize_size: unsafe extern "C" fn() -> usize,
    serialize: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    unserialize: unsafe extern "C" fn(*const c_void, usize) -> bool,
    load_game: unsafe extern "C" fn(*const retro_game_info) -> bool,
    unload_game: unsafe extern "C" fn(),
    get_memory_data: unsafe extern "C" fn(c_uint) -> *mut c_void,
    get_memory_size: unsafe extern "C" fn(c_uint) -> usize,
}

unsafe fn sym<T: Copy>(lib: &Library, name: &str) -> Result<T> {
    let s: Symbol<T> = lib.get(name.as_bytes()).with_context(|| format!("símbolo {name} ausente"))?;
    Ok(*s)
}

pub struct OsdMessage {
    pub text: String,
    pub until: Instant,
}

pub struct LoadParams<'a> {
    pub core_path: PathBuf,
    pub core_name: &'static str,
    pub detection: &'a Detection,
    pub system_dir: PathBuf,
    pub save_dir: PathBuf,
    pub options_file: PathBuf,
    /// Tamanho da tela (para GET_TARGET_REFRESH_RATE etc.)
    pub refresh_rate: f32,
    pub get_proc_address: Box<dyn Fn(&CStr) -> *const c_void>,
}

/// Métricas de abertura (usadas pelos testes de velocidade).
#[derive(Default, Clone, Debug)]
pub struct LoadTimes {
    pub lib_ms: f64,
    pub init_ms: f64,
    pub content_ms: f64,
    pub load_game_ms: f64,
    pub hw_ms: f64,
}

/// Conquista entregue pelo núcleo do Xbox 360 (mesma disposição da struct em C).
#[repr(C)]
struct RawAchievement {
    gamerscore: u32,
    award: u32,
    icon_bytes: u32,
    name: [u8; 256],
    text: [u8; 512],
    icon: [u8; 65536],
}

type NextAchievement = unsafe extern "C" fn(*mut RawAchievement) -> bool;

pub struct Achievement {
    pub gamerscore: u32,
    /// Prêmio de avatar, sem pontos.
    pub award: bool,
    pub name: String,
    pub text: String,
    /// PNG do próprio jogo; pode vir vazio.
    pub icon: Vec<u8>,
}

pub struct Runtime {
    fns: CoreFns,
    _lib: Library,
    frontend_pause: Option<unsafe extern "C" fn(bool)>,
    shader_busy: Option<unsafe extern "C" fn() -> bool>,
    next_achievement: Option<NextAchievement>,
    pub core_name: &'static str,
    pub system: System,
    pub library_name: String,
    pub library_version: String,
    pub av: retro_system_av_info,
    pub options: options::Options,
    pub video: Video,
    pub audio: AudioOut,
    pub pads: [PadState; crate::input::MAX_PORTS],
    pixfmt: PixFmt,
    hw_cb: Option<retro_hw_render_callback>,
    pub vulkan: Option<Box<vulkan::VulkanHw>>,
    sys_dir: CString,
    save_dir: CString,
    lib_path: CString,
    username: CString,
    content_path: CString,
    content_data: Vec<u8>,
    frame_time_cb: Option<retro_frame_time_callback>,
    last_frame_time: Option<Instant>,
    pub fast_forward: bool,
    audio_cb: Option<retro_audio_callback>,
    pub disk: Option<retro_disk_control_ext_callback>,
    keyboard_cb: retro_keyboard_event_t,
    pub controller_types: Vec<Vec<(String, u32)>>,
    /// Nomes reais dos botões do console (porta 1, RetroPad): (id, nome).
    pub input_desc: Vec<(u32, String)>,
    pub messages: Vec<OsdMessage>,
    pub shutdown: bool,
    pub frames: u64,
    pub video_frames: u64,
    pub last_video_run: Option<u64>,
    pub first_frame: Option<Instant>,
    pub refresh_rate: f32,
    get_proc: Box<dyn Fn(&CStr) -> *const c_void>,
    sram_path: PathBuf,
    sram_hash: u64,
    pub times: LoadTimes,
    pub geometry_changed: bool,
    options_display_cb: Option<unsafe extern "C" fn() -> bool>,
    /// O núcleo pediu contexto GL próprio (SET_HW_SHARED_CONTEXT).
    wants_shared: bool,
}

static mut RT: *mut Runtime = std::ptr::null_mut();

#[inline]
unsafe fn rt() -> &'static mut Runtime {
    &mut *RT
}

// ---------------------------------------------------------------------------
// Callbacks C
// ---------------------------------------------------------------------------

unsafe extern "C" fn cb_video_refresh(data: *const c_void, w: c_uint, h: c_uint, pitch: usize) {
    let r = rt();
    if data.is_null() || w == 0 || h == 0 {
        return; // quadro duplicado
    }
    let accepted = if data == HW_FRAME_BUFFER_VALID {
        if let Some(vk) = r.vulkan.as_mut() {
            vk.read_frame(w, h).is_some_and(|frame| {
                r.video.upload_rgba(frame.rgba, frame.width, frame.height, frame.source)
            })
        } else {
            r.video.hw_frame(w, h)
        }
    } else {
        r.video.upload_sw(data as *const u8, w, h, pitch, r.pixfmt)
    };
    if !accepted {
        log::debug!("quadro rejeitado: {w}x{h}, pitch {pitch}");
        return;
    }
    r.last_video_run = Some(r.frames);
    r.video_frames += 1;
    if r.first_frame.is_none() {
        r.first_frame = Some(Instant::now());
    }
}

unsafe extern "C" fn cb_audio_sample(l: i16, rr: i16) {
    let r = rt();
    if !r.fast_forward {
        r.audio.push(&[l, rr]);
    }
}

unsafe extern "C" fn cb_audio_batch(data: *const i16, frames: usize) -> usize {
    let r = rt();
    if !r.fast_forward && !data.is_null() && frames > 0 {
        r.audio.push(std::slice::from_raw_parts(data, frames * 2));
    }
    frames
}

unsafe extern "C" fn cb_input_poll() {}

// O Virtual Jaguar consulta as duas portas no teclado da porta 0.
fn jaguar_keyboard_key(id: u32) -> Option<(usize, u8)> {
    let (port, key) = match id {
        48..=57 => (0, id - 48),
        45 => (0, 10),
        61 => (0, 11),
        256..=265 => (1, id - 256), // RETROK_KP0 até RETROK_KP9
        267 => (1, 10), // RETROK_KP_DIVIDE
        268 => (1, 11), // RETROK_KP_MULTIPLY
        _ => (1, b"pqwertyuio[]".iter().position(|&key| u32::from(key) == id)? as u32),
    };
    Some((port, crate::input::JAGUAR_KEY_FIRST + key as u8))
}

// No modo alternativo do núcleo, cada porta precisa de um conjunto distinto
// de códigos para que o remapeamento do Fliperama continue independente.
fn jaguar_keypad_option(core: &str, key: &str) -> Option<&'static CStr> {
    if core != "virtualjaguar" {
        return None;
    }
    match key {
        "virtualjaguar_p1_numpad_to_kb" => Some(c"numbers"),
        "virtualjaguar_p2_numpad_to_kb" => Some(c"keypad"),
        _ => None,
    }
}

fn joypad_action(core: &str, id: u32) -> u32 {
    // Preserva os alvos lógicos 1, 2 e 1+2 entre os dois núcleos de CD-i.
    match (core, id) {
        ("opencdi", JOYPAD_B) => JOYPAD_A,
        ("opencdi", JOYPAD_Y) => JOYPAD_B,
        ("opencdi", JOYPAD_A) => JOYPAD_X,
        _ => id,
    }
}

unsafe extern "C" fn cb_input_state(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
    let r = rt();
    let Some(p) = r.pads.get(port as usize) else { return 0 };
    match device & DEVICE_MASK {
        DEVICE_JOYPAD => {
            if id == JOYPAD_MASK {
                p.buttons as i16
            } else if id < 16 {
                p.pressed(joypad_action(&r.core_name, id)) as i16
            } else {
                0
            }
        }
        DEVICE_ANALOG => match index {
            ANALOG_LEFT => p.axes[if id == ANALOG_X { 0 } else { 1 }],
            ANALOG_RIGHT => p.axes[if id == ANALOG_X { 2 } else { 3 }],
            ANALOG_BUTTON => match id {
                JOYPAD_L2 => p.l2.max(if p.pressed(JOYPAD_L2) { 32767 } else { 0 }),
                JOYPAD_R2 => p.r2.max(if p.pressed(JOYPAD_R2) { 32767 } else { 0 }),
                i if i < 16 => if p.pressed(i) { 32767 } else { 0 },
                _ => 0,
            },
            _ => 0,
        },
        DEVICE_KEYBOARD if r.core_name == "virtualjaguar" && port == 0 && index == 0 => {
            jaguar_keyboard_key(id).is_some_and(|(port, key)| r.pads[port].jaguar_key_pressed(key)) as i16
        }
        _ => 0,
    }
}

unsafe extern "C" fn cb_get_current_framebuffer() -> usize {
    rt().video.hw_fbo_id()
}

unsafe extern "C" fn cb_get_proc_address(sym: *const c_char) -> *const c_void {
    if sym.is_null() {
        return std::ptr::null();
    }
    (rt().get_proc)(CStr::from_ptr(sym))
}

unsafe extern "C" fn cb_rumble(_port: c_uint, _effect: c_int, _strength: u16) -> bool {
    true
}

unsafe extern "C" fn cb_led(_led: c_int, _state: c_int) {}

unsafe extern "C" fn cb_get_time_usec() -> i64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as i64
}
unsafe extern "C" fn cb_cpu_features() -> u64 {
    // SSE..AVX2 (bits libretro: SSE=1<<3 ... AVX2=1<<17); suficiente para os núcleos
    (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 16) | (1 << 17)
}
unsafe extern "C" fn cb_perf_counter() -> u64 {
    cb_get_time_usec() as u64
}
unsafe extern "C" fn cb_perf_register(c: *mut retro_perf_counter) {
    if !c.is_null() {
        (*c).registered = true;
    }
}
unsafe extern "C" fn cb_perf_noop(_c: *mut retro_perf_counter) {}
unsafe extern "C" fn cb_perf_log() {}

static mut PERF: retro_perf_callback = retro_perf_callback {
    get_time_usec: Some(cb_get_time_usec),
    get_cpu_features: Some(cb_cpu_features),
    get_perf_counter: Some(cb_perf_counter),
    perf_register: Some(cb_perf_register),
    perf_start: Some(cb_perf_noop),
    perf_stop: Some(cb_perf_noop),
    perf_log: Some(cb_perf_log),
};

unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

unsafe extern "C" fn cb_environment(cmd: c_uint, data: *mut c_void) -> bool {
    let r = rt();
    let cmd = cmd & !EXPERIMENTAL;
    log::trace!("env {cmd}");
    use ffi::env::*;
    // Núcleos às vezes passam NULL para "limpar" ou só consultar suporte.
    if data.is_null() {
        return match cmd {
            SET_DISK_CONTROL_INTERFACE | SET_DISK_CONTROL_EXT_INTERFACE => {
                r.disk = None;
                true
            }
            SET_FRAME_TIME_CALLBACK => {
                r.frame_time_cb = None;
                true
            }
            SET_AUDIO_CALLBACK => {
                r.audio_cb = None;
                true
            }
            SET_VARIABLE | GET_AUDIO_VIDEO_ENABLE | GET_FASTFORWARDING | SET_SUPPORT_NO_GAME | SHUTDOWN | GET_INPUT_BITMASKS
            | SET_PERFORMANCE_LEVEL | SET_SUPPORT_ACHIEVEMENTS | SET_HW_SHARED_CONTEXT => cmd != SHUTDOWN || {
                r.shutdown = true;
                true
            },
            _ => false,
        };
    }
    match cmd {
        GET_LOG_INTERFACE => {
            *(data as *mut *const c_void) = fliperama_core_log as *const c_void;
            true
        }
        GET_CAN_DUPE => {
            *(data as *mut bool) = true;
            true
        }
        GET_SYSTEM_DIRECTORY => {
            *(data as *mut *const c_char) = r.sys_dir.as_ptr();
            true
        }
        GET_SAVE_DIRECTORY => {
            *(data as *mut *const c_char) = r.save_dir.as_ptr();
            true
        }
        GET_CORE_ASSETS_DIRECTORY => {
            *(data as *mut *const c_char) = r.sys_dir.as_ptr();
            true
        }
        GET_LIBRETRO_PATH => {
            *(data as *mut *const c_char) = r.lib_path.as_ptr();
            true
        }
        GET_USERNAME => {
            *(data as *mut *const c_char) = r.username.as_ptr();
            true
        }
        GET_LANGUAGE => {
            *(data as *mut c_uint) = crate::i18n::current().libretro_id();
            true
        }
        SET_PIXEL_FORMAT => {
            let f = *(data as *const c_int);
            r.pixfmt = match f {
                PIXEL_FORMAT_0RGB1555 => PixFmt::Rgb1555,
                PIXEL_FORMAT_XRGB8888 => PixFmt::Xrgb8888,
                PIXEL_FORMAT_RGB565 => PixFmt::Rgb565,
                _ => return false,
            };
            true
        }
        SET_ROTATION => {
            r.video.rotation = *(data as *const c_uint) % 4;
            true
        }
        GET_OVERSCAN => {
            *(data as *mut bool) = false;
            true
        }
        SET_MESSAGE => {
            let m = &*(data as *const retro_message);
            let secs = (m.frames as f32 / 60.0).clamp(1.0, 8.0);
            r.messages.push(OsdMessage { text: cstr(m.msg), until: Instant::now() + std::time::Duration::from_secs_f32(secs) });
            true
        }
        GET_MESSAGE_INTERFACE_VERSION => {
            *(data as *mut c_uint) = 1;
            true
        }
        SET_MESSAGE_EXT => {
            let m = &*(data as *const retro_message_ext);
            // target 2 = só log
            if m.target != 2 {
                let secs = (m.duration as f32 / 1000.0).clamp(1.0, 8.0);
                r.messages.push(OsdMessage { text: cstr(m.msg), until: Instant::now() + std::time::Duration::from_secs_f32(secs) });
            }
            true
        }
        SHUTDOWN => {
            r.shutdown = true;
            true
        }
        SET_PERFORMANCE_LEVEL | SET_SUPPORT_ACHIEVEMENTS | SET_SERIALIZATION_QUIRKS | SET_SUBSYSTEM_INFO | SET_MEMORY_MAPS
        | SET_PROC_ADDRESS_CALLBACK | SET_FASTFORWARDING_OVERRIDE => true,
        SET_INPUT_DESCRIPTORS => {
            r.input_desc.clear();
            if !data.is_null() {
                let mut d = data as *const retro_input_descriptor;
                while !(*d).description.is_null() {
                    let e = &*d;
                    let action = joypad_action(&r.core_name, e.id);
                    if e.port == 0 && e.device == DEVICE_JOYPAD && e.index == 0 && action < 16 && !r.input_desc.iter().any(|(id, _)| *id == action) {
                        r.input_desc.push((action, cstr(e.description)));
                    }
                    d = d.add(1);
                }
            }
            true
        }
        SET_SUPPORT_NO_GAME => true,
        SET_KEYBOARD_CALLBACK => {
            if r.core_name == "virtualjaguar" {
                // O núcleo consulta o teclado virtual sem esperar um evento físico.
                return false;
            }
            let k = &*(data as *const retro_keyboard_callback);
            r.keyboard_cb = k.callback;
            true
        }
        SET_CONTROLLER_INFO => {
            let mut p = data as *const retro_controller_info;
            r.controller_types.clear();
            while !p.is_null() && !(*p).types.is_null() {
                let mut list = Vec::new();
                for i in 0..(*p).num_types as usize {
                    let d = &*(*p).types.add(i);
                    list.push((cstr(d.desc), d.id));
                }
                r.controller_types.push(list);
                p = p.add(1);
            }
            true
        }
        GET_INPUT_DEVICE_CAPABILITIES => {
            *(data as *mut u64) = (1 << DEVICE_JOYPAD) | (1 << DEVICE_ANALOG) | (1 << DEVICE_KEYBOARD) | (1 << DEVICE_MOUSE) | (1 << DEVICE_POINTER) | (1 << DEVICE_LIGHTGUN);
            true
        }
        GET_INPUT_MAX_USERS => {
            *(data as *mut c_uint) = crate::input::MAX_PORTS as c_uint;
            true
        }
        GET_INPUT_BITMASKS => true,
        GET_RUMBLE_INTERFACE => {
            (*(data as *mut retro_rumble_interface)).set_rumble_state = Some(cb_rumble);
            true
        }
        GET_LED_INTERFACE => {
            (*(data as *mut retro_led_interface)).set_led_state = Some(cb_led);
            true
        }
        GET_PERF_INTERFACE => {
            *(data as *mut retro_perf_callback) = std::ptr::read(std::ptr::addr_of!(PERF));
            true
        }
        GET_AUDIO_VIDEO_ENABLE => {
            if !data.is_null() {
                *(data as *mut c_int) = 1 | 2;
            }
            true
        }
        GET_FASTFORWARDING => {
            if !data.is_null() {
                *(data as *mut bool) = r.fast_forward;
            }
            true
        }
        GET_THROTTLE_STATE => {
            let t = &mut *(data as *mut retro_throttle_state);
            t.mode = if r.fast_forward { 2 } else { 5 }; // FAST_FORWARD / VSYNC
            t.rate = (r.fps() * f64::from(r.frames_per_update())) as f32;
            true
        }
        GET_TARGET_REFRESH_RATE => {
            *(data as *mut f32) = r.refresh_rate;
            true
        }
        GET_JIT_CAPABLE => {
            *(data as *mut bool) = true;
            true
        }
        // ---- opções ----
        GET_CORE_OPTIONS_VERSION => {
            *(data as *mut c_uint) = 2;
            true
        }
        SET_VARIABLES => {
            r.options.set_variables_v0(data as *const retro_variable);
            true
        }
        SET_CORE_OPTIONS => {
            r.options.set_options_v1(data as *const retro_core_option_definition, std::ptr::null());
            true
        }
        SET_CORE_OPTIONS_INTL => {
            let i = &*(data as *const retro_core_options_intl);
            r.options.set_options_v1(i.us, i.local);
            true
        }
        SET_CORE_OPTIONS_V2 => {
            r.options.set_options_v2(data as *const retro_core_options_v2, std::ptr::null());
            true
        }
        SET_CORE_OPTIONS_V2_INTL => {
            let i = &*(data as *const retro_core_options_v2_intl);
            r.options.set_options_v2(i.us, i.local);
            true
        }
        SET_CORE_OPTIONS_DISPLAY => {
            let d = &*(data as *const retro_core_option_display);
            if !d.key.is_null() {
                let key = cstr(d.key);
                r.options.set_visible(&key, d.visible && jaguar_keypad_option(r.core_name, &key).is_none());
            }
            true
        }
        SET_CORE_OPTIONS_UPDATE_DISPLAY_CALLBACK => {
            if !data.is_null() {
                let f = *(data as *const Option<unsafe extern "C" fn() -> bool>);
                r.options_display_cb = f;
            }
            true
        }
        GET_VARIABLE => {
            let v = &mut *(data as *mut retro_variable);
            if v.key.is_null() {
                return false;
            }
            let key = cstr(v.key);
            if let Some(value) = jaguar_keypad_option(r.core_name, &key) {
                v.value = value.as_ptr();
                return true;
            }
            match r.options.get(&key) {
                Some(p) => {
                    v.value = p;
                    true
                }
                None => {
                    v.value = std::ptr::null();
                    false
                }
            }
        }
        GET_VARIABLE_UPDATE => {
            *(data as *mut bool) = std::mem::take(&mut r.options.updated);
            true
        }
        SET_VARIABLE => {
            if data.is_null() {
                return true;
            }
            let v = &*(data as *const retro_variable);
            if !v.key.is_null() && !v.value.is_null() {
                r.options.set_from_core(&cstr(v.key), &cstr(v.value));
            }
            true
        }
        // ---- vídeo/tempo ----
        SET_SYSTEM_AV_INFO => {
            let av = *(data as *const retro_system_av_info);
            r.apply_av(av);
            true
        }
        SET_GEOMETRY => {
            let g = *(data as *const retro_game_geometry);
            r.av.geometry.base_width = g.base_width;
            r.av.geometry.base_height = g.base_height;
            r.av.geometry.aspect_ratio = g.aspect_ratio;
            if r.core_name == "zeebx" && g.base_width > 0 && g.base_height > 0 {
                r.video.integer_base = Some((g.base_width, g.base_height));
            }
            r.video.aspect = aspect_of(&r.av.geometry);
            r.geometry_changed = true;
            true
        }
        SET_FRAME_TIME_CALLBACK => {
            r.frame_time_cb = Some(*(data as *const retro_frame_time_callback));
            true
        }
        SET_AUDIO_CALLBACK => {
            r.audio_cb = Some(*(data as *const retro_audio_callback));
            true
        }
        GET_DISK_CONTROL_INTERFACE_VERSION => {
            *(data as *mut c_uint) = 1;
            true
        }
        SET_DISK_CONTROL_INTERFACE => {
            let d = &*(data as *const retro_disk_control_callback);
            r.disk = Some(retro_disk_control_ext_callback {
                set_eject_state: d.set_eject_state,
                get_eject_state: d.get_eject_state,
                get_image_index: d.get_image_index,
                set_image_index: d.set_image_index,
                get_num_images: d.get_num_images,
                replace_image_index: d.replace_image_index,
                add_image_index: d.add_image_index,
                set_initial_image: None,
                get_image_path: None,
                get_image_label: None,
            });
            true
        }
        SET_DISK_CONTROL_EXT_INTERFACE => {
            r.disk = Some(*(data as *const retro_disk_control_ext_callback));
            true
        }
        // ---- renderização por hardware ----
        GET_PREFERRED_HW_RENDER => {
            *(data as *mut c_uint) = HW_CONTEXT_OPENGL_CORE as c_uint;
            true
        }
        SET_HW_RENDER => {
            let cb = &mut *(data as *mut retro_hw_render_callback);
            match cb.context_type {
                HW_CONTEXT_OPENGL | HW_CONTEXT_OPENGL_CORE => {
                    cb.get_current_framebuffer = Some(cb_get_current_framebuffer);
                    cb.get_proc_address = Some(cb_get_proc_address);
                    log::info!("núcleo pediu OpenGL {} {}.{}", if cb.context_type == HW_CONTEXT_OPENGL_CORE { "core" } else { "compat" }, cb.version_major, cb.version_minor);
                    r.hw_cb = Some(*cb);
                    true
                }
                HW_CONTEXT_VULKAN => {
                    log::info!("núcleo pediu Vulkan");
                    cb.get_current_framebuffer = None;
                    cb.get_proc_address = None;
                    r.hw_cb = Some(*cb);
                    true
                }
                t => {
                    log::warn!("contexto HW não suportado: {t}");
                    false
                }
            }
        }
        SET_HW_SHARED_CONTEXT => {
            r.wants_shared = true;
            true
        }
        GET_HW_RENDER_INTERFACE => match r.vulkan.as_mut() {
            Some(vk) => {
                *(data as *mut *const c_void) = vk.interface_ptr();
                true
            }
            None => false,
        },
        SET_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE => {
            vulkan::set_negotiation(data);
            true
        }
        GET_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_SUPPORT => vulkan::negotiation_support(data),
        GET_VFS_INTERFACE | GET_GAME_INFO_EXT | SET_CONTENT_INFO_OVERRIDE | GET_SAVESTATE_CONTEXT | GET_DEVICE_POWER
        | GET_PLAYLIST_DIRECTORY | GET_FILE_BROWSER_START_DIRECTORY | GET_TARGET_SAMPLE_RATE | SET_MINIMUM_AUDIO_LATENCY
        | SET_AUDIO_BUFFER_STATUS_CALLBACK | GET_MICROPHONE_INTERFACE | GET_MIDI_INTERFACE | GET_CURRENT_SOFTWARE_FRAMEBUFFER => false,
        _ => {
            log::debug!("env não tratado: {cmd}");
            false
        }
    }
}

fn aspect_of(g: &retro_game_geometry) -> f32 {
    if g.aspect_ratio > 0.0 {
        g.aspect_ratio
    } else if g.base_height > 0 {
        g.base_width as f32 / g.base_height as f32
    } else {
        4.0 / 3.0
    }
}

fn hash64(d: &[u8]) -> u64 {
    // FNV-1a rápido o bastante para SRAM (até alguns KB/MB)
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in d {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Runtime {
    fn apply_av(&mut self, av: retro_system_av_info) {
        if self.core_name == "zeebx" && av.geometry.base_width > 0 && av.geometry.base_height > 0 {
            self.video.integer_base = Some((av.geometry.base_width, av.geometry.base_height));
        }
        let grow = av.geometry.max_width > self.av.geometry.max_width || av.geometry.max_height > self.av.geometry.max_height;
        self.av = av;
        self.video.aspect = aspect_of(&av.geometry);
        self.audio.set_input_rate(av.timing.sample_rate);
        self.geometry_changed = true;
        if grow {
            if let (Some(cb), true) = (self.hw_cb, self.video.hw.is_some()) {
                if cb.context_type != HW_CONTEXT_VULKAN {
                    unsafe {
                        self.video.setup_hw(av.geometry.max_width, av.geometry.max_height, cb.depth, cb.stencil, cb.bottom_left_origin);
                    }
                }
            }
        }
    }

    /// Carrega núcleo + jogo. Retorna a instância ativa.
    pub fn load(p: LoadParams, video: Video, audio: AudioOut) -> Result<Box<Runtime>> {
        unsafe {
            if !RT.is_null() {
                bail!("{}", crate::i18n::tr("já existe um jogo carregado"));
            }
            fliperama_set_log_sink(log_sink);
            let t0 = Instant::now();
            let lib = Library::new(&p.core_path).with_context(|| crate::i18n::text("carregando {}", &[&p.core_path.display()]))?;
            let fns = CoreFns {
                init: sym(&lib, "retro_init")?,
                deinit: sym(&lib, "retro_deinit")?,
                api_version: sym(&lib, "retro_api_version")?,
                get_system_info: sym(&lib, "retro_get_system_info")?,
                get_system_av_info: sym(&lib, "retro_get_system_av_info")?,
                set_environment: sym(&lib, "retro_set_environment")?,
                set_video_refresh: sym(&lib, "retro_set_video_refresh")?,
                set_audio_sample: sym(&lib, "retro_set_audio_sample")?,
                set_audio_sample_batch: sym(&lib, "retro_set_audio_sample_batch")?,
                set_input_poll: sym(&lib, "retro_set_input_poll")?,
                set_input_state: sym(&lib, "retro_set_input_state")?,
                set_controller_port_device: sym(&lib, "retro_set_controller_port_device")?,
                reset: sym(&lib, "retro_reset")?,
                run: sym(&lib, "retro_run")?,
                serialize_size: sym(&lib, "retro_serialize_size")?,
                serialize: sym(&lib, "retro_serialize")?,
                unserialize: sym(&lib, "retro_unserialize")?,
                load_game: sym(&lib, "retro_load_game")?,
                unload_game: sym(&lib, "retro_unload_game")?,
                get_memory_data: sym(&lib, "retro_get_memory_data")?,
                get_memory_size: sym(&lib, "retro_get_memory_size")?,
            };
            if (fns.api_version)() != RETRO_API_VERSION {
                bail!("{}", crate::i18n::tr("versão de API libretro incompatível"));
            }
            let lib_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let mut presets = options::presets_for(p.core_name);
            if p.core_name == "pcsx2" {
                if let Some(b) = pick_ps2_bios(&p.system_dir) {
                    presets.insert("pcsx2_bios".into(), b);
                }
            }
            let det = p.detection;
            // Pacotes do rombundler antigo: options.ini ao lado do config.ini
            // traz os ajustes daquele jogo — valem como padrão desta abertura.
            if let Some(dir) = bundle_dir(det) {
                if let Ok(txt) = std::fs::read_to_string(dir.join("options.ini")) {
                    let mut n = 0;
                    for line in txt.lines() {
                        let l = line.trim();
                        if l.starts_with('#') || l.is_empty() {
                            continue;
                        }
                        if let Some((k, v)) = l.split_once('=') {
                            presets.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
                            n += 1;
                        }
                    }
                    log::info!("{} ajustes do pacote antigo aplicados ({})", n, dir.display());
                }
            }
            let title = crate::paths::safe_name(&det.title());
            let sram_path = p.save_dir.join(format!("{title}.srm"));
            let shader_busy = lib.get::<unsafe extern "C" fn() -> bool>(b"fliperama_xbox360_shader_busy\0")
                .ok().map(|symbol| *symbol);
            let frontend_pause = lib.get::<unsafe extern "C" fn(bool)>(b"fliperama_xbox360_set_paused\0")
                .ok().map(|symbol| *symbol);
            let next_achievement = lib.get::<NextAchievement>(b"fliperama_xbox360_next_achievement\0")
                .ok().map(|symbol| *symbol);
            let mut boxed = Box::new(Runtime {
                fns,
                _lib: lib,
                frontend_pause,
                shader_busy,
                next_achievement,
                core_name: p.core_name,
                system: det.system,
                library_name: String::new(),
                library_version: String::new(),
                av: retro_system_av_info::default(),
                options: options::Options::load(p.options_file.clone(), presets),
                video,
                audio,
                pads: Default::default(),
                pixfmt: PixFmt::Rgb1555,
                hw_cb: None,
                vulkan: None,
                sys_dir: CString::new(p.system_dir.to_string_lossy().as_bytes())?,
                save_dir: CString::new(p.save_dir.to_string_lossy().as_bytes())?,
                lib_path: CString::new(p.core_path.to_string_lossy().as_bytes())?,
                username: CString::new("Jogador")?,
                content_path: CString::default(),
                content_data: Vec::new(),
                frame_time_cb: None,
                last_frame_time: None,
                fast_forward: false,
                audio_cb: None,
                disk: None,
                keyboard_cb: None,
                controller_types: Vec::new(),
                input_desc: Vec::new(),
                messages: Vec::new(),
                shutdown: false,
                frames: 0,
                video_frames: 0,
                last_video_run: None,
                first_frame: None,
                refresh_rate: p.refresh_rate,
                get_proc: p.get_proc_address,
                sram_path,
                sram_hash: 0,
                times: LoadTimes { lib_ms, ..Default::default() },
                geometry_changed: true,
                options_display_cb: None,
                wants_shared: false,
            });
            RT = &mut *boxed;
            let r = rt();
            // Ordem igual à do RetroArch: ambiente -> init -> demais callbacks
            // (alguns núcleos, como o Mesen, exigem isso).
            (r.fns.set_environment)(cb_environment);
            let t1 = Instant::now();
            (r.fns.init)();
            r.times.init_ms = t1.elapsed().as_secs_f64() * 1000.0;
            (r.fns.set_video_refresh)(cb_video_refresh);
            (r.fns.set_audio_sample)(cb_audio_sample);
            (r.fns.set_audio_sample_batch)(cb_audio_batch);
            (r.fns.set_input_poll)(cb_input_poll);
            (r.fns.set_input_state)(cb_input_state);

            let mut si: retro_system_info = std::mem::zeroed();
            (r.fns.get_system_info)(&mut si);
            r.library_name = cstr(si.library_name);
            r.library_version = cstr(si.library_version);
            log::info!(
                "núcleo {} {} need_fullpath={} exts='{}'",
                r.library_name,
                r.library_version,
                si.need_fullpath,
                cstr(si.valid_extensions)
            );

            // Conteúdo
            let t2 = Instant::now();
            let (path, data) = prepare_content(&det.content, si.need_fullpath)?;
            r.content_path = CString::new(path.to_string_lossy().as_bytes())?;
            r.content_data = data;
            r.times.content_ms = t2.elapsed().as_secs_f64() * 1000.0;
            let info = retro_game_info {
                path: r.content_path.as_ptr(),
                data: if r.content_data.is_empty() { std::ptr::null() } else { r.content_data.as_ptr() as *const c_void },
                size: r.content_data.len(),
                meta: std::ptr::null(),
            };
            let t3 = Instant::now();
            log::debug!("retro_load_game {} bytes", r.content_data.len());
            if !(r.fns.load_game)(&info) {
                let e = anyhow!(crate::i18n::text("o núcleo {} recusou o jogo {}", &[&r.library_name, &path.display()]));
                (r.fns.deinit)();
                RT = std::ptr::null_mut();
                return Err(e);
            }
            r.times.load_game_ms = t3.elapsed().as_secs_f64() * 1000.0;
            let mut av = retro_system_av_info::default();
            (r.fns.get_system_av_info)(&mut av);
            r.av = av;
            r.video.aspect = aspect_of(&av.geometry);
            r.audio.set_input_rate(av.timing.sample_rate);
            log::info!(
                "av: {}x{} (máx {}x{}) aspecto {:.3} {:.3} fps {} Hz",
                av.geometry.base_width,
                av.geometry.base_height,
                av.geometry.max_width,
                av.geometry.max_height,
                r.video.aspect,
                av.timing.fps,
                av.timing.sample_rate
            );
            // Contexto de hardware
            let t4 = Instant::now();
            if let Some(cb) = r.hw_cb {
                if cb.context_type == HW_CONTEXT_VULKAN {
                    let vk = vulkan::VulkanHw::create(av.geometry.max_width, av.geometry.max_height)
                        .context(crate::i18n::tr("inicializando Vulkan"))?;
                    r.vulkan = Some(vk);
                    if let Some(reset) = cb.context_reset {
                        reset();
                    }
                } else {
                    // O Dolphin mantém o estado OpenGL entre quadros, inclusive no modo core.
                    r.video.use_shared = (r.wants_shared || r.core_name == "dolphin") && r.video.shared.is_some();
                    if r.video.use_shared {
                        log::info!("usando contexto GL compartilhado para o núcleo");
                    }
                    r.video.setup_hw(av.geometry.max_width, av.geometry.max_height, cb.depth, cb.stencil, cb.bottom_left_origin);
                    r.video.before_core();
                    if let Some(reset) = cb.context_reset {
                        reset();
                    }
                    r.video.after_core();
                }
            }
            r.times.hw_ms = t4.elapsed().as_secs_f64() * 1000.0;
            for port in 0..2u32 {
                (r.fns.set_controller_port_device)(port, DEVICE_JOYPAD);
            }
            r.load_sram();
            Ok(boxed)
        }
    }

    /// Próxima conquista ainda não mostrada.
    pub fn next_achievement(&self) -> Option<Achievement> {
        let next = self.next_achievement?;
        let mut raw = Box::new(unsafe { std::mem::zeroed::<RawAchievement>() });
        if !unsafe { next(&mut *raw) } {
            return None;
        }
        let text = |bytes: &[u8]| {
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
        };
        Some(Achievement {
            gamerscore: raw.gamerscore,
            award: raw.award != 0,
            name: text(&raw.name),
            text: text(&raw.text),
            icon: raw.icon[..(raw.icon_bytes as usize).min(raw.icon.len())].to_vec(),
        })
    }

    pub fn shader_busy(&self) -> bool {
        self.shader_busy.is_some_and(|busy| unsafe { busy() })
    }

    pub fn set_frontend_paused(&self, paused: bool) {
        if let Some(callback) = self.frontend_pause {
            unsafe { callback(paused) };
        }
    }

    pub fn set_fast_forward(&mut self, enabled: bool) {
        if self.fast_forward != enabled {
            self.fast_forward = enabled;
            self.last_frame_time = None;
        }
    }

    pub fn frames_per_update(&self) -> u32 {
        if self.fast_forward { 2 } else { 1 }
    }

    pub fn run_frame(&mut self) {
        unsafe {
            if let Some(ft) = self.frame_time_cb {
                if let Some(cb) = ft.callback {
                    let now = Instant::now();
                    let usec = match self.last_frame_time {
                        Some(t) if !self.fast_forward => now.duration_since(t).as_micros() as i64,
                        _ => ft.reference,
                    };
                    self.last_frame_time = Some(now);
                    cb(usec);
                }
            }
            if let Some(ac) = self.audio_cb {
                if let Some(cb) = ac.callback {
                    cb();
                }
            }
            self.video.before_core();
            if let Some(vk) = self.vulkan.as_mut() {
                vk.begin_frame();
            }
            (self.fns.run)();
            self.video.after_core();
            self.frames += 1;
        }
    }

    pub fn reset(&mut self) {
        unsafe { (self.fns.reset)() }
    }

    pub fn fps(&self) -> f64 {
        if self.av.timing.fps > 1.0 {
            self.av.timing.fps
        } else {
            60.0
        }
    }

    // ---- SRAM ----
    fn sram(&self) -> Option<&'static mut [u8]> {
        unsafe {
            let d = (self.fns.get_memory_data)(MEMORY_SAVE_RAM);
            let n = (self.fns.get_memory_size)(MEMORY_SAVE_RAM);
            if d.is_null() || n == 0 {
                None
            } else {
                Some(std::slice::from_raw_parts_mut(d as *mut u8, n))
            }
        }
    }

    fn load_sram(&mut self) {
        let path = self.sram_path.clone();
        if let Some(mem) = self.sram() {
            if let Ok(data) = std::fs::read(&path) {
                let n = data.len().min(mem.len());
                mem[..n].copy_from_slice(&data[..n]);
                log::info!("save carregado: {}", path.display());
            }
            self.sram_hash = hash64(mem);
        }
    }

    /// Grava a SRAM se mudou. Barato: chamar a cada poucos segundos.
    pub fn save_sram(&mut self) {
        let path = self.sram_path.clone();
        if let Some(mem) = self.sram() {
            let h = hash64(mem);
            if h != self.sram_hash {
                if std::fs::write(&path, &*mem).is_ok() {
                    self.sram_hash = h;
                }
            }
        }
    }

    // ---- save states ----
    pub fn serialize(&mut self) -> Option<Vec<u8>> {
        unsafe {
            let n = (self.fns.serialize_size)();
            if n == 0 {
                return None;
            }
            let mut buf = vec![0u8; n];
            if (self.fns.serialize)(buf.as_mut_ptr() as *mut c_void, n) {
                Some(buf)
            } else {
                None
            }
        }
    }

    pub fn unserialize(&mut self, data: &[u8]) -> bool {
        unsafe { (self.fns.unserialize)(data.as_ptr() as *const c_void, data.len()) }
    }

    pub fn options_changed(&mut self) {
        self.options.updated = true;
        if let Some(cb) = self.options_display_cb {
            unsafe {
                cb();
            }
        }
    }

    unsafe fn reset_gl_debug(&self) {
        use glow::HasContext;
        type DebugCb = unsafe extern "system" fn(Option<unsafe extern "system" fn()>, *const c_void);
        let f = (self.get_proc)(c"glDebugMessageCallback");
        if !f.is_null() {
            let f: DebugCb = std::mem::transmute(f);
            f(None, std::ptr::null());
        }
        let f = (self.get_proc)(c"glDebugMessageCallbackARB");
        if !f.is_null() {
            let f: DebugCb = std::mem::transmute(f);
            f(None, std::ptr::null());
        }
        self.video.gl.disable(glow::DEBUG_OUTPUT);
        self.video.gl.disable(glow::DEBUG_OUTPUT_SYNCHRONOUS);
    }

    pub fn send_key(&self, down: bool, keycode: u32) {
        if let Some(cb) = self.keyboard_cb {
            unsafe { cb(down, keycode, 0, 0) }
        }
    }

    /// Discos (multi-disco): (índice atual, total)
    pub fn disk_info(&self) -> Option<(u32, u32)> {
        let d = self.disk?;
        unsafe { Some((d.get_image_index?(), d.get_num_images?())) }
    }

    pub fn disk_select(&mut self, idx: u32) -> bool {
        let Some(d) = self.disk else { return false };
        unsafe {
            let (Some(eject), Some(set)) = (d.set_eject_state, d.set_image_index) else { return false };
            eject(true);
            let ok = set(idx);
            eject(false);
            ok
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            self.save_sram();
            self.options.save();
            if let Some(cb) = self.hw_cb {
                if let Some(destroy) = cb.context_destroy {
                    self.video.before_core();
                    destroy();
                    self.video.after_core();
                }
            }
            (self.fns.unload_game)();
            (self.fns.deinit)();
            if let Some(vk) = self.vulkan.take() {
                drop(vk);
            }
            // Núcleos (ex.: PPSSPP) registram glDebugMessageCallback apontando
            // para dentro da DLL; ao descarregá-la o driver chamaria um endereço
            // inválido. Desliga o callback nos dois contextos antes do FreeLibrary.
            if self.hw_cb.is_some() {
                self.reset_gl_debug();
                if let Some(s) = &self.video.shared {
                    (s.to_core)();
                    self.reset_gl_debug();
                    (s.to_main)();
                }
            }
            if let Some(hw) = self.video.hw.take() {
                use glow::HasContext;
                // o FBO pertence ao contexto do núcleo quando compartilhado
                if self.video.use_shared {
                    if let Some(s) = &self.video.shared {
                        (s.to_core)();
                    }
                }
                self.video.gl.delete_framebuffer(hw.fbo);
                if let Some(d) = hw.depth {
                    self.video.gl.delete_renderbuffer(d);
                }
                if self.video.use_shared {
                    if let Some(s) = &self.video.shared {
                        (s.to_main)();
                    }
                }
                self.video.gl.delete_texture(hw.tex);
            }
            RT = std::ptr::null_mut();
        }
    }
}

/// Lê ou extrai o conteúdo conforme o núcleo quer (caminho ou memória).
fn prepare_content(c: &Content, need_fullpath: bool) -> Result<(PathBuf, Vec<u8>)> {
    match c {
        Content::File(p) => {
            if need_fullpath || p.is_dir() {
                Ok((p.clone(), Vec::new()))
            } else {
                let data = std::fs::read(p).with_context(|| crate::i18n::text("lendo {}", &[&p.display()]))?;
                Ok((p.clone(), data))
            }
        }
        Content::Archived { archive, entry } => {
            let data = crate::detect::read_archive_entry(archive, entry, usize::MAX)?;
            let fname = Path::new(entry).file_name().map(|f| f.to_os_string()).unwrap_or_else(|| "rom.bin".into());
            if need_fullpath {
                let dst = crate::paths::tmp_dir().join(&fname);
                std::fs::write(&dst, &data)?;
                Ok((dst, Vec::new()))
            } else {
                Ok((archive.parent().unwrap_or(Path::new(".")).join(&fname), data))
            }
        }
    }
}

/// Pasta-pacote do rombundler antigo que contém o jogo (tem config.ini), se houver.
fn bundle_dir(det: &Detection) -> Option<PathBuf> {
    let mut cur = det.source.parent();
    for _ in 0..3 {
        let d = cur?;
        if d.join("config.ini").is_file() && d.join("options.ini").is_file() {
            return Some(d.to_path_buf());
        }
        cur = d.parent();
    }
    None
}

/// Escolhe a BIOS do PS2 (prefere nomes canônicos SCPH, NTSC-U/J).
fn pick_ps2_bios(sysdir: &Path) -> Option<String> {
    let dir = sysdir.join("pcsx2").join("bios");
    let mut best: Option<(i32, String)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.to_ascii_lowercase().ends_with(".bin") || e.metadata().map(|m| m.len() < 1 << 20).unwrap_or(true) {
            continue;
        }
        let mut score = 0;
        let l = n.to_ascii_lowercase();
        if l.starts_with("scph") {
            score += 100;
        }
        if !n.contains(' ') {
            score += 10;
        }
        if l.contains("39001") || l.contains("70012") || l.contains("77001") || l.contains("30004r") {
            score += 5;
        }
        if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
            best = Some((score, n));
        }
    }
    best.map(|b| b.1)
}
