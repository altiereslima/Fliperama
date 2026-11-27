//! Locais de arquivos do app.
//!
//! - Aplicativo: `Fliperama.exe`, com pacote integrado ou `core.bin` separado.
//! - Configuração e dados persistentes: `%APPDATA%\Fliperama`.
//! - Cache de extração do core.bin (núcleos e BIOS): `%LOCALAPPDATA%\Fliperama`.

use std::path::{Path, PathBuf};

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn env_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| exe_dir().join(fallback))
}

pub fn data_dir() -> PathBuf {
    let d = env_dir("APPDATA", "dados").join("Fliperama");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn cache_dir() -> PathBuf {
    let d = env_dir("LOCALAPPDATA", "cache").join("Fliperama");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn ensure(p: PathBuf) -> PathBuf {
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn saves_dir(system_id: &str) -> PathBuf {
    ensure(data_dir().join("saves").join(system_id))
}

pub fn states_dir(system_id: &str) -> PathBuf {
    ensure(data_dir().join("states").join(system_id))
}

pub fn options_dir() -> PathBuf {
    ensure(data_dir().join("opcoes"))
}

pub fn tmp_dir() -> PathBuf {
    ensure(cache_dir().join("tmp"))
}

/// Localiza o `core.bin`: ao lado do exe; em desenvolvimento, em `dist/`.
pub fn core_bin() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FLIPERAMA_CORE") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let dir = exe_dir();
    let candidates = [
        dir.join("core.bin"),
        dir.join("../core.bin"),
        dir.join("../dist/core.bin"),
        dir.join("../../dist/core.bin"),
        dir.join("../../../dist/core.bin"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

/// Nome de arquivo seguro para saves/states a partir do título.
pub fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Captura da tela ao sair do jogo (usada em "Continuar jogando").
pub fn thumb_path(system_id: &str, title: &str) -> PathBuf {
    ensure(data_dir().join("capturas").join(system_id)).join(format!("{}.png", safe_name(title)))
}

pub fn file_stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}
