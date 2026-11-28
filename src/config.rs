//! Configuração local em `%APPDATA%\Fliperama\config.toml`.

use crate::gfx::{Filter, Scaling};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Pastas de ROMs por sistema (id -> lista de pastas).
    pub folders: BTreeMap<String, Vec<PathBuf>>,
    /// Pasta raiz no padrão Batocera (`...\roms`), detectada ou escolhida.
    pub roms_root: Vec<PathBuf>,
    pub filter: Filter,
    pub scaling: Scaling,
    /// Filtro por sistema (sobrepõe o global).
    pub filter_per_system: BTreeMap<String, Filter>,
    pub volume: f32,
    pub muted: bool,
    pub fullscreen: bool,
    pub vsync: bool,
    pub show_fps: bool,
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
    /// A pasta `roms` (padrão Batocera) já foi criada ao lado do Fliperama.exe.
    pub roms_created: bool,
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
            filter_per_system: BTreeMap::new(),
            volume: 0.8,
            muted: false,
            fullscreen: true,
            vsync: true,
            show_fps: false,
            language: crate::i18n::LanguageChoice::System,
            retro_ui: true,
            recents: Vec::new(),
            favorites: Vec::new(),
            last_browse: None,
            seed_version: 0,
            controls: BTreeMap::new(),
            stick_controls: BTreeMap::new(),
            roms_created: false,
            read_only: false,
        }
    }
}

impl Config {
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

    /// Primeira vez que abre: cria `roms\` ao lado do Fliperama.exe com uma
    /// subpasta por sistema, nos nomes do Batocera (roms\snes, roms\psx…).
    /// Só uma vez: se ela apagar alguma, não volta.
    pub fn create_roms_folders(&mut self) {
        if self.roms_created || self.read_only {
            return;
        }
        let root = crate::paths::exe_dir().join("roms");
        let mut ok = std::fs::create_dir_all(&root).is_ok();
        for info in crate::systems::SYSTEMS {
            let names: &[&str] = match info.id {
                "amiga" => &["amiga500", "amiga1200", "amigacd32"],
                "msx" => &["msx1"],
                "arcade" => &["fbneo"],
                "pcengine" => &["pcengine", "supergrafx"],
                _ => &info.folders[..1],
            };
            for n in names {
                ok &= std::fs::create_dir_all(root.join(n)).is_ok();
            }
        }
        if ok {
            log::info!("pasta de jogos criada: {}", root.display());
        } else {
            log::warn!("não foi possível criar todas as pastas em {}", root.display());
        }
        self.roms_created = true;
        self.save();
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
