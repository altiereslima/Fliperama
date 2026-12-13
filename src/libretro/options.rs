//! Opções de núcleo (v0, v1, v2 e variantes _INTL), persistidas por núcleo.

use super::ffi::*;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct CoreOption {
    pub key: String,
    pub desc: String,
    pub info: String,
    pub category: String,
    pub values: Vec<(String, String)>, // (valor, rótulo)
    pub default: String,
    pub visible: bool,
}

#[derive(Default)]
pub struct Options {
    pub defs: Vec<CoreOption>,
    pub categories: HashMap<String, String>,
    /// Valores persistidos têm prioridade sobre os padrões.
    saved: HashMap<String, String>,
    /// Ajustes do Fliperama (ex.: pular BIOS) usados quando não há valor salvo.
    presets: HashMap<String, String>,
    /// Valor atual exposto ao núcleo (CString estável enquanto não mudar).
    current: HashMap<String, CString>,
    /// Último valor devolvido quando o núcleo consultou cada opção.
    queried: HashMap<String, String>,
    pub updated: bool,
    file: Option<PathBuf>,
    dirty: bool,
}

unsafe fn s(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

impl Options {
    pub fn load(file: PathBuf, presets: HashMap<String, String>) -> Options {
        let mut saved = HashMap::new();
        if let Ok(txt) = std::fs::read_to_string(&file) {
            for line in txt.lines() {
                let l = line.trim();
                if l.is_empty() || l.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = l.split_once('=') {
                    saved.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
                }
            }
        }
        Options {
            defs: Vec::new(),
            categories: HashMap::new(),
            saved,
            presets,
            current: HashMap::new(),
            queried: HashMap::new(),
            updated: false,
            file: Some(file),
            dirty: false,
        }
    }

    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let Some(f) = &self.file else { return };
        let mut keys: Vec<_> = self.saved.keys().cloned().collect();
        keys.sort();
        let mut out = String::from("# Opções do núcleo (salvas pelo Fliperama)\n");
        for k in keys {
            out.push_str(&format!("{} = \"{}\"\n", k, self.saved[&k]));
        }
        let _ = std::fs::write(f, out);
        self.dirty = false;
    }

    fn resolve(&self, key: &str) -> Option<String> {
        let def = self.defs.iter().find(|d| d.key == key);
        let valid = |v: &str| def.map(|d| d.values.is_empty() || d.values.iter().any(|(x, _)| x == v)).unwrap_or(true);
        if let Some(v) = self.saved.get(key) {
            if valid(v) {
                return Some(v.clone());
            }
        }
        if let Some(v) = self.presets.get(key) {
            if valid(v) {
                return Some(v.clone());
            }
        }
        def.map(|d| d.default.clone())
    }

    fn refresh_current(&mut self) {
        let keys: Vec<String> = self.defs.iter().map(|d| d.key.clone()).collect();
        for k in keys {
            if let Some(v) = self.resolve(&k) {
                let changed = self.current.get(&k).map(|c| c.to_bytes() != v.as_bytes()).unwrap_or(true);
                if changed {
                    self.current.insert(k, CString::new(v).unwrap_or_default());
                }
            }
        }
    }

    /// GET_VARIABLE: devolve ponteiro estável para o valor atual.
    pub fn get(&mut self, key: &str) -> Option<*const c_char> {
        if !self.current.contains_key(key) {
            let v = self.resolve(key)?;
            self.current.insert(key.to_string(), CString::new(v).ok()?);
        }
        let value = self.current.get(key)?;
        if let Ok(value) = value.to_str() {
            if self.queried.get(key).map(String::as_str) != Some(value) {
                self.queried.insert(key.to_owned(), value.to_owned());
            }
        }
        Some(value.as_ptr())
    }

    pub fn exposed_values(&self) -> BTreeMap<&str, String> {
        self.current.iter().map(|(key, value)| (key.as_str(), value.to_string_lossy().into_owned())).collect()
    }

    pub fn queried_values(&self) -> BTreeMap<&str, &str> {
        self.queried.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect()
    }

    pub fn value(&self, key: &str) -> Option<String> {
        self.current.get(key).map(|c| c.to_string_lossy().into_owned()).or_else(|| self.resolve(key))
    }

    /// Aplica e agenda a gravação de uma alteração do menu.
    pub fn set(&mut self, key: &str, value: &str) {
        self.saved.insert(key.to_string(), value.to_string());
        self.current.insert(key.to_string(), CString::new(value).unwrap_or_default());
        self.updated = true;
        self.dirty = true;
    }

    /// Alteração feita pelo núcleo (SET_VARIABLE).
    pub fn set_from_core(&mut self, key: &str, value: &str) {
        self.current.insert(key.to_string(), CString::new(value).unwrap_or_default());
        self.updated = true;
    }

    pub fn set_visible(&mut self, key: &str, visible: bool) {
        if let Some(d) = self.defs.iter_mut().find(|d| d.key == key) {
            d.visible = visible;
        }
    }

    // ---- registro das definições vindas do núcleo ----

    pub unsafe fn set_variables_v0(&mut self, mut vars: *const retro_variable) {
        self.defs.clear();
        while !vars.is_null() && !(*vars).key.is_null() {
            let key = s((*vars).key);
            let raw = s((*vars).value);
            let (desc, list) = raw.split_once(';').unwrap_or((raw.as_str(), ""));
            let values: Vec<(String, String)> =
                list.trim().split('|').filter(|v| !v.is_empty()).map(|v| (v.to_string(), v.to_string())).collect();
            let default = values.first().map(|v| v.0.clone()).unwrap_or_default();
            self.defs.push(CoreOption {
                key,
                desc: desc.trim().to_string(),
                info: String::new(),
                category: String::new(),
                values,
                default,
                visible: true,
            });
            vars = vars.add(1);
        }
        self.refresh_current();
    }

    unsafe fn values_of(vals: &[retro_core_option_value; NUM_CORE_OPTION_VALUES_MAX]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for v in vals.iter() {
            if v.value.is_null() {
                break;
            }
            let val = s(v.value);
            let label = if v.label.is_null() { val.clone() } else { s(v.label) };
            out.push((val, label));
        }
        out
    }

    pub unsafe fn set_options_v1(&mut self, mut d: *const retro_core_option_definition, local: *const retro_core_option_definition) {
        self.defs.clear();
        while !d.is_null() && !(*d).key.is_null() {
            let key = s((*d).key);
            let values = Self::values_of(&(*d).values);
            let mut default = s((*d).default_value);
            if default.is_empty() {
                default = values.first().map(|v| v.0.clone()).unwrap_or_default();
            }
            self.defs.push(CoreOption { key, desc: s((*d).desc), info: s((*d).info), category: String::new(), values, default, visible: true });
            d = d.add(1);
        }
        // Rótulos traduzidos (pt-BR) quando o núcleo fornece.
        let mut l = local;
        while !l.is_null() && !(*l).key.is_null() {
            let key = s((*l).key);
            if let Some(def) = self.defs.iter_mut().find(|x| x.key == key) {
                if !(*l).desc.is_null() {
                    def.desc = s((*l).desc);
                }
                if !(*l).info.is_null() {
                    def.info = s((*l).info);
                }
                for (val, lab) in Self::values_of(&(*l).values) {
                    if let Some(x) = def.values.iter_mut().find(|x| x.0 == val) {
                        x.1 = lab;
                    }
                }
            }
            l = l.add(1);
        }
        self.refresh_current();
    }

    pub unsafe fn set_options_v2(&mut self, us: *const retro_core_options_v2, local: *const retro_core_options_v2) {
        self.defs.clear();
        self.categories.clear();
        if us.is_null() {
            return;
        }
        let mut c = (*us).categories;
        while !c.is_null() && !(*c).key.is_null() {
            self.categories.insert(s((*c).key), s((*c).desc));
            c = c.add(1);
        }
        let mut d = (*us).definitions;
        while !d.is_null() && !(*d).key.is_null() {
            let key = s((*d).key);
            let values = Self::values_of(&(*d).values);
            let mut default = s((*d).default_value);
            if default.is_empty() {
                default = values.first().map(|v| v.0.clone()).unwrap_or_default();
            }
            let desc = if !(*d).desc_categorized.is_null() && !(*d).category_key.is_null() { s((*d).desc_categorized) } else { s((*d).desc) };
            self.defs.push(CoreOption { key, desc, info: s((*d).info), category: s((*d).category_key), values, default, visible: true });
            d = d.add(1);
        }
        if !local.is_null() {
            let mut c = (*local).categories;
            while !c.is_null() && !(*c).key.is_null() {
                if !(*c).desc.is_null() {
                    self.categories.insert(s((*c).key), s((*c).desc));
                }
                c = c.add(1);
            }
            let mut l = (*local).definitions;
            while !l.is_null() && !(*l).key.is_null() {
                let key = s((*l).key);
                if let Some(def) = self.defs.iter_mut().find(|x| x.key == key) {
                    let desc = if !(*l).desc_categorized.is_null() { (*l).desc_categorized } else { (*l).desc };
                    if !desc.is_null() {
                        def.desc = s(desc);
                    }
                    if !(*l).info.is_null() {
                        def.info = s((*l).info);
                    }
                    for (val, lab) in Self::values_of(&(*l).values) {
                        if let Some(x) = def.values.iter_mut().find(|x| x.0 == val) {
                            x.1 = lab;
                        }
                    }
                }
                l = l.add(1);
            }
        }
        self.refresh_current();
    }
}

impl Drop for Options {
    fn drop(&mut self) {
        self.save();
    }
}

/// Ajustes padrão do Fliperama por núcleo: priorizam abertura rápida
/// (pular animação de BIOS) e opções de imagem ajustáveis no menu.
pub fn presets_for(core: &str) -> HashMap<String, String> {
    let list: &[(&str, &str)] = match core {
        "mednafen_psx" => &[("beetle_psx_skip_bios", "enabled"), ("beetle_psx_cd_access_method", "precache")],
        "mednafen_saturn" => &[("beetle_saturn_cdimagecache", "enabled"), ("beetle_saturn_autortc", "enabled")],
        "pcsx2" => &[("pcsx2_fastboot", "enabled"), ("pcsx2_fastcdvd", "disabled")],
        "flycast" => &[("reicast_boot_to_bios", "disabled"), ("reicast_hle_bios", "disabled"), ("reicast_internal_resolution", "1280x960")],
        "mgba" => &[("mgba_skip_bios", "ON"), ("mgba_use_bios", "ON")],
        "gambatte" => &[("gambatte_gb_bootloader", "disabled"), ("gambatte_gb_colorization", "auto")],
        "genesis_plus_gx" => &[("genesis_plus_gx_bios", "disabled"), ("genesis_plus_gx_add_on", "auto")],
        "picodrive" => &[("picodrive_input1", "6 button pad"), ("picodrive_input2", "6 button pad"), ("picodrive_drc", "enabled")],
        "neocd" => &[("neocd_loadskip", "On"), ("neocd_cdspeedhack", "On")],
        "opera" => &[("opera_bios", "panafz10.bin"), ("opera_high_resolution", "disabled")],
        "puae" => &[("puae_use_whdload", "files"), ("puae_use_whdload_prefs", "both"), ("puae_kickstart", "auto"), ("puae_model", "auto")],
        "bluemsx" => &[("bluemsx_msxtype", "Auto")],
        "fbneo" => &[("fbneo-neogeo-mode", "UNIBIOS"), ("fbneo-diagnostic-input", "None")],
        "geolith" => &[("geolith_system_type", "mvs")],
        "ppsspp" => &[("ppsspp_internal_resolution", "1440x816"), ("ppsspp_fast_memory", "enabled")],
        "virtualjaguar" => &[("virtualjaguar_usefastblitter", "disabled")],
        "ares_n64" => &[],
        _ => &[],
    };
    list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}
