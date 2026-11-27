//! Associações locais de formatos dedicados ao Fliperama.
use crate::{detect, paths, systems::System, ui::sprites};
use anyhow::{Context, Result};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::{self, FilterType};
use image::{ExtendedColorType, RgbaImage};
use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

/// Formatos com detecção dedicada. Exclui discos genéricos, arquivos comprimidos,
/// executáveis e extensões com outros usos conhecidos (.md, .rom, .adf, .smd, ...).
const EXTENSIONS: &[&str] = &[
    "32x", "a26", "adz", "dosz", "gb", "gba", "gbc", "gdi", "gg", "j64",
    "mx1", "mx2", "n64", "nes", "pce", "sfc", "smc", "sms", "v64", "xiso", "z64",
];

pub enum Mode {
    List,
    Register,
    Remove,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

fn checked(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

fn missing(code: u32) -> bool {
    matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
}

fn value(root: HKEY, path: &str, name: &str) -> io::Result<Option<String>> {
    let (path, name) = (wide(path), wide(name));
    let mut bytes = 0;
    let read = |out, size| unsafe {
        RegGetValueW(
            root, path.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            null_mut(), out, size,
        )
    };
    let status = read(null_mut(), &mut bytes);
    if missing(status) {
        return Ok(None);
    }
    checked(status)?;
    let mut buf = vec![0u16; bytes.div_ceil(2) as usize];
    let status = read(buf.as_mut_ptr().cast(), &mut bytes);
    if missing(status) {
        return Ok(None);
    }
    checked(status)?;
    let text = String::from_utf16_lossy(&buf);
    let text = text.trim_end_matches('\0');
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

fn set(path: &str, name: &str, text: Option<&str>) -> io::Result<()> {
    let (path, name) = (wide(path), wide(name));
    let mut key = null_mut();
    checked(unsafe {
        RegCreateKeyW(HKEY_CURRENT_USER, path.as_ptr(), &mut key)
    })?;
    let key = Key(key);
    let data = text.map(wide);
    let (ty, ptr, size) = match &data {
        Some(data) => (REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32),
        None => (REG_NONE, null(), 0),
    };
    checked(unsafe { RegSetValueExW(key.0, name.as_ptr(), 0, ty, ptr, size) })
}

fn clear(path: &str, name: &str) -> io::Result<()> {
    let (path, name) = (wide(path), wide(name));
    let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr()) };
    if missing(code) { Ok(()) } else { checked(code) }
}

fn user_choice(ext: &str) -> io::Result<Option<String>> {
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}\UserChoice");
    value(HKEY_CURRENT_USER, &key, "ProgId")
}

fn current_owner(ext: &str) -> io::Result<Option<String>> {
    let choice = user_choice(ext)?;
    if choice.is_some() {
        return Ok(choice);
    }
    value(HKEY_CLASSES_ROOT, &format!(".{ext}"), "")
}

fn icon(atlas: &RgbaImage, system: System, out: &Path) -> Result<()> {
    let (x, y, w, h) = sprites::icon_px(sprites::system_icon(system));
    let sprite = imageops::crop_imm(atlas, x as u32, y as u32, w as u32, h as u32).to_image();
    let images = [16u32, 24, 32, 48, 64, 128, 256].map(|edge| {
        let longest = sprite.width().max(sprite.height());
        let inner = edge * 7 / 8;
        let scaled = imageops::resize(
            &sprite, (sprite.width() * inner / longest).max(1),
            (sprite.height() * inner / longest).max(1), FilterType::Nearest,
        );
        let mut tile = RgbaImage::new(edge, edge);
        imageops::replace(
            &mut tile, &scaled, i64::from((edge - scaled.width()) / 2),
            i64::from((edge - scaled.height()) / 2),
        );
        tile
    });
    let frames = images.iter().map(|tile| {
        IcoFrame::as_png(tile.as_raw(), tile.width(), tile.height(), ExtendedColorType::Rgba8)
    }).collect::<std::result::Result<Vec<_>, _>>()?;
    let mut bytes = Vec::new();
    IcoEncoder::new(&mut bytes).encode_images(&frames)?;
    if std::fs::read(out).ok().as_deref() != Some(bytes.as_slice()) {
        std::fs::write(out, bytes).with_context(|| format!("gravar {}", out.display()))?;
    }
    Ok(())
}

fn register(ext: &str, system: System, prog: &str, command: &str, atlas: &RgbaImage) -> Result<bool> {
    let info = system.info();
    let dir = paths::cache_dir().join("icones-de-rom");
    std::fs::create_dir_all(&dir)?;
    let ico = dir.join(format!("{}.ico", info.id));
    icon(atlas, system, &ico)?;
    let path = format!(r"Software\Classes\{prog}");
    let extension = format!(r"Software\Classes\.{ext}");
    set(&path, "", Some(&format!("Jogo de {} ({ext})", info.name)))?;
    set(&format!(r"{path}\DefaultIcon"), "", Some(&format!("\"{}\",0", ico.display())))?;
    set(&format!(r"{path}\shell\open\command"), "", Some(command))?;
    set(&format!(r"{extension}\OpenWithProgids"), prog, None)?;
    if current_owner(ext)?.is_some_and(|other| !other.eq_ignore_ascii_case(prog)) {
        return Ok(false);
    }
    set(&extension, "", Some(prog))?;
    Ok(true)
}

fn remove(ext: &str, prog: &str) -> Result<bool> {
    if user_choice(ext)?.is_some_and(|choice| choice.eq_ignore_ascii_case(prog)) {
        return Ok(false);
    }
    let extension = format!(r"Software\Classes\.{ext}");
    if value(HKEY_CURRENT_USER, &extension, "")?.is_some_and(|owner| owner.eq_ignore_ascii_case(prog)) {
        clear(&extension, "")?;
    }
    clear(&format!(r"{extension}\OpenWithProgids"), prog)?;
    let path = wide(format!(r"Software\Classes\{prog}"));
    let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
    if !missing(code) {
        checked(code)?;
    }
    Ok(true)
}

pub fn run(mode: Mode, executable: Option<&Path>) -> Result<()> {
    let exe = match executable {
        Some(path) => std::path::absolute(path)?,
        None => std::env::current_exe()?,
    };
    anyhow::ensure!(exe.is_file(), "Executável não encontrado: {}", exe.display());
    let command = format!("\"{}\" --abrir-rom \"%1\"", exe.display());
    let atlas = if matches!(mode, Mode::Register) {
        Some(image::load_from_memory(include_bytes!("../assets/sprites.png"))?.into_rgba8())
    } else {
        None
    };
    let mut failed = Vec::new();
    for &ext in EXTENSIONS {
        let system = detect::by_unique_ext(ext).with_context(|| format!(".{ext} sem detecção dedicada"))?;
        let prog = format!("Fliperama.Rom.{ext}");
        let result = match mode {
            Mode::List => current_owner(ext).map(|owner| match owner {
                Some(owner) if owner.eq_ignore_ascii_case(&prog) => "Fliperama".to_owned(),
                Some(_) => "outro programa".to_owned(),
                None => "livre".to_owned(),
            }).map_err(anyhow::Error::from),
            Mode::Register => register(ext, system, &prog, &command, atlas.as_ref().unwrap())
                .map(|ok| if ok { "associada" } else { "disponível em Abrir com (padrão preservado)" }.to_owned()),
            Mode::Remove => remove(ext, &prog)
                .map(|ok| if ok { "removida" } else { "preservada (escolha do Windows)" }.to_owned()),
        };
        match result {
            Ok(status) => println!(".{ext}\t{}\t{status}", system.info().name),
            Err(err) => failed.push(format!(".{ext}: {err:#}")),
        }
    }
    if !matches!(mode, Mode::List) {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
    }
    anyhow::ensure!(failed.is_empty(), "{}", failed.join("\n"));
    Ok(())
}
