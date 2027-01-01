//! Configuração local em `%APPDATA%\Fliperama\config.toml`.

use crate::gfx::{Filter, Framing, Scaling};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Pastas de ROMs por sistema (id -> lista de pastas).
    pub folders: BTreeMap<String, Vec<PathBuf>>,
    /// Pasta raiz no padrão Batocera (`...\roms`), detectada ou escolhida.
    pub roms_root: Vec<PathBuf>,
    pub filter: Filter,
    pub scaling: Scaling,
    pub capture_resolution: crate::capture::Resolution,
    pub game_framing: BTreeMap<PathBuf, Framing>,
    /// Folha editável com o ícone do Zeebo abaixo do PC.
    pub zeebo_icon_sheet: Option<PathBuf>,
    /// Filtro por sistema (sobrepõe o global).
    pub filter_per_system: BTreeMap<String, Filter>,
    pub volume: f32,
    pub muted: bool,
    pub fullscreen: bool,
    pub vsync: bool,
    pub show_fps: bool,
    pub show_shader_notice: bool,
    pub language: crate::i18n::LanguageChoice,
    /// Fundo retrô no menu (mosaico de consoles + linhas de varredura).
    pub retro_ui: bool,
    pub recents: Vec<Recent>,
    pub favorites: Vec<PathBuf>,
    /// Última pasta visitada no explorador.
    pub last_browse: Option<PathBuf>,
    /// Versão da configuração (3 = sem pastas adicionadas automaticamente).
    pub seed_version: u32,
    /// Botões por sistema: id do sistema -> 16 posições do controle, cada uma
    /// com o botão do console que aciona (255 = nenhum). Só o que mudou.
    pub controls: BTreeMap<String, Vec<u8>>,
    /// Oito direções dos analógicos, gravadas só quando recebem uma atribuição.
    pub stick_controls: BTreeMap<String, crate::input::StickRemap>,
    /// Os modos de teste (--shot/--bench) usam a configuração em modo somente leitura.
    #[serde(skip)]
    pub read_only: bool,
}

const SEED_VERSION: u32 = 3;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Recent {
    pub path: PathBuf,
    pub system: String,
    pub title: String,
    /// segundos desde UNIX_EPOCH
    pub when: u64,
    #[serde(default)]
    pub play_seconds: u64,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            folders: BTreeMap::new(),
            roms_root: Vec::new(),
            filter: Filter::Nitido,
            scaling: Scaling::Proporcao,
            capture_resolution: crate::capture::Resolution::Native,
            game_framing: BTreeMap::new(),
            zeebo_icon_sheet: None,
            filter_per_system: BTreeMap::new(),
            volume: 0.8,
            muted: false,
            fullscreen: true,
            vsync: true,
            show_fps: false,
            show_shader_notice: true,
            language: crate::i18n::LanguageChoice::System,
            retro_ui: true,
            recents: Vec::new(),
            favorites: Vec::new(),
            last_browse: None,
            seed_version: 0,
            controls: BTreeMap::new(),
            stick_controls: BTreeMap::new(),
            read_only: false,
        }
    }
}

impl Config {
    pub fn framing_for(&self, path: &Path) -> Framing {
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.game_framing.get(&key).copied().unwrap_or_default().bounded()
    }

    pub fn set_framing(&mut self, path: &Path, framing: Framing) {
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if framing == Framing::default() {
            self.game_framing.remove(&key);
        } else {
            self.game_framing.insert(key, framing.bounded());
        }
    }

    fn path() -> PathBuf {
        crate::paths::data_dir().join("config.toml")
    }

    pub fn load() -> Config {
        let mut c: Config = std::fs::read_to_string(Self::path()).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default();
        if c.seed_version < SEED_VERSION {
            // Descarta diretórios adicionados automaticamente por versões antigas.
            c.roms_root.clear();
            c.folders.clear();
        }
        c.seed_version = SEED_VERSION;
        c
    }

    pub fn save(&self) {
        if self.read_only {
            return;
        }
        if let Ok(s) = toml::to_string_pretty(self) {
            let tmp = Self::path().with_extension("tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, Self::path());
            }
        }
    }

    pub fn remap_for(&self, system_id: &str) -> crate::input::Remap {
        let mut r = crate::input::DEFAULT_REMAP;
        let legacy_id = crate::systems::System::from_id(system_id).map_or(system_id, |s| s.storage_id());
        if let Some(v) = self.controls.get(system_id).or_else(|| self.controls.get(legacy_id)) {
            for (i, x) in v.iter().take(r.len()).enumerate() {
                r[i] = *x;
            }
        }
        r
    }

    pub fn set_remap(&mut self, system_id: &str, r: &crate::input::Remap) {
        if *r == crate::input::DEFAULT_REMAP {
            self.controls.remove(system_id);
        } else {
            self.controls.insert(system_id.to_string(), r.to_vec());
        }
    }

    pub fn stick_remap_for(&self, system_id: &str) -> crate::input::StickRemap {
        let legacy_id = crate::systems::System::from_id(system_id).map_or(system_id, |s| s.storage_id());
        self.stick_controls.get(system_id).or_else(|| self.stick_controls.get(legacy_id))
            .copied().unwrap_or(crate::input::DEFAULT_STICK_REMAP)
    }

    pub fn set_stick_remap(&mut self, system_id: &str, map: &crate::input::StickRemap) {
        if *map == crate::input::DEFAULT_STICK_REMAP {
            self.stick_controls.remove(system_id);
        } else {
            self.stick_controls.insert(system_id.to_owned(), *map);
        }
    }

    pub fn filter_for(&self, system_id: &str) -> Filter {
        self.filter_per_system.get(system_id).copied().unwrap_or(self.filter)
    }

    pub fn add_recent(&mut self, path: PathBuf, system: &str, title: &str, seconds: u64) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut total = seconds;
        if let Some(pos) = self.recents.iter().position(|r| r.path == path) {
            total += self.recents[pos].play_seconds;
            self.recents.remove(pos);
        }
        self.recents.insert(0, Recent { path, system: system.to_string(), title: title.to_string(), when: now, play_seconds: total });
        self.recents.truncate(30);
    }

    pub fn is_favorite(&self, p: &PathBuf) -> bool {
        self.favorites.contains(p)
    }

    pub fn toggle_favorite(&mut self, p: PathBuf) {
        if let Some(i) = self.favorites.iter().position(|x| *x == p) {
            self.favorites.remove(i);
        } else {
            self.favorites.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_filter_is_loaded_as_sharp_without_resetting_settings() {
        let stored = r#"
filter = "FiltroAntigo"
show_fps = true

[filter_per_system]
nes = "OutroFiltroAntigo"
megadrive = "Suave"
"#;
        let config: Config = toml::from_str(stored).unwrap();
        assert!(config.show_fps);
        assert!(config.show_shader_notice);
        assert_eq!(config.capture_resolution, crate::capture::Resolution::Native);
        assert_eq!(config.filter, Filter::Nitido);
        assert_eq!(config.filter_for("nes"), Filter::Nitido);
        assert_eq!(config.filter_for("megadrive"), Filter::Suave);
        let saved = toml::to_string(&config).unwrap();
        assert!(!saved.contains("FiltroAntigo"));
    }

    #[test]
    fn screen_capture_resolution_survives_restart() {
        let mut config = Config::default();
        config.capture_resolution = crate::capture::Resolution::Screen;
        let reopened: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(reopened.capture_resolution, crate::capture::Resolution::Screen);
    }

    #[test]
    fn framing_is_restored_for_the_same_game_only() {
        let first = Path::new(r"roms\dreamcast\first.chd");
        let second = Path::new(r"roms\dreamcast\second.chd");
        let framing = Framing { zoom: 132, x: -5, y: 7 };
        let mut config = Config::default();
        config.set_framing(first, framing);
        let mut reopened: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(reopened.framing_for(first), framing);
        assert_eq!(reopened.framing_for(second), Framing::default());
        reopened.set_framing(first, Framing::default());
        assert!(reopened.game_framing.is_empty());
    }
}
