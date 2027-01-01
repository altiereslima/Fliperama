//! Xenia Edge owns the account files. The frontend edits its native configuration
//! and queues profile changes for the next boot, before a game opens its saves.
use crate::{
    i18n::{self, tr, Language},
    xbox_content::{storage, valid_profile, write_atomic},
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Value};

const TEMPLATE: &str = include_str!("../assets/xenia-edge.config.toml");
const FILE: &str = "xenia-edge.config.toml";
const REQUESTS: &str = "fliperama-requests.txt";

fn optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn locale() -> (i64, i64) {
    match i18n::current() {
        Language::Portuguese => (9, 13),
        Language::English => (1, 103),
        Language::Spanish => (5, 31),
    }
}
pub fn player(n: usize) -> String {
    format!("{} {}", tr("Jogador"), n + 1)
}

pub struct Config {
    root: PathBuf,
    defaults: DocumentMut,
    doc: DocumentMut,
    source: Option<String>,
    help: BTreeMap<String, String>,
    pub accounts: BTreeMap<String, String>,
    pub pending: BTreeMap<usize, String>,
    removed: Vec<String>,
}

fn parse(text: &str) -> Result<DocumentMut> {
    text.trim_start_matches('\u{feff}').parse().context(tr(
        "Configuração do Xenia inválida. O arquivo original foi preservado.",
    ))
}

fn section<'a>(doc: &'a DocumentMut, path: &str) -> Option<&'a toml_edit::Table> {
    path.split('.')
        .try_fold(doc.as_table(), |table, child| table.get(child)?.as_table())
}

fn merge(table: &mut toml_edit::Table, defaults: &toml_edit::Table) -> Result<()> {
    for (key, value) in defaults.iter() {
        if let Some(current) = table.get_mut(key) {
            if let Some(nested) = value.as_table() {
                merge(
                    current.as_table_mut().context(tr("Categoria inválida"))?,
                    nested,
                )?;
            } else {
                ensure!(current.is_value(), "{} {key}", tr("Valor inválido"));
            }
        } else {
            table[key] = value.clone();
        }
    }
    Ok(())
}

fn assign(doc: &mut DocumentMut, category: &str, key: &str, mut value: Value) {
    let mut table = doc.as_table_mut();
    for part in category.split('.') {
        table = table[part].as_table_mut().expect("validated section");
    }
    if let Some(old) = table.get(key).and_then(|v| v.as_value()) {
        *value.decor_mut() = old.decor().clone();
    }
    table[key] = toml_edit::Item::Value(value);
}

impl Config {
    pub fn open() -> Result<Self> {
        Self::read(storage(), &crate::paths::options_dir().join("xbox360.opt"))
    }

    fn read(root: PathBuf, legacy: &Path) -> Result<Self> {
        let defaults = parse(TEMPLATE)?;
        let source = optional(&root.join(FILE))?;
        let mut doc = match &source {
            Some(s) => parse(s)?,
            None => defaults.clone(),
        };
        merge(doc.as_table_mut(), defaults.as_table())?;
        let mut help = BTreeMap::<String, String>::new();
        let mut name = "";
        for line in TEMPLATE.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                name = "";
                continue;
            }
            if let Some((key, _)) = line.split_once(" = ") {
                if !line.starts_with('#') {
                    name = key;
                }
            }
            if let Some((_, text)) = line.split_once('#') {
                if !name.is_empty() {
                    let body = help.entry(name.into()).or_default();
                    body.push_str(text.trim());
                    body.push(' ');
                }
            }
        }
        let mut config = Self {
            root,
            defaults,
            doc,
            source,
            help,
            accounts: BTreeMap::new(),
            pending: BTreeMap::new(),
            removed: vec![],
        };
        if config.source.is_none() {
            // Only migrate deliberate frontend choices. Canary's engine defaults
            // and its list of backends do not describe Edge.
            if let Some(old) = optional(legacy)? {
                for line in old.lines() {
                    let Some((key, v)) = line.split_once('=') else {
                        continue;
                    };
                    let v = v.trim().trim_matches('"');
                    let Some(key) = key.trim().strip_prefix("xbox360_") else {
                        continue;
                    };
                    match key {
                        "resolution" if matches!(v, "1" | "2" | "3") => {
                            config.migrate("draw_resolution_scale_x", v);
                            config.migrate("draw_resolution_scale_y", v);
                        }
                        "controllers" if matches!(v, "2" | "3" | "4") => {
                            config.migrate("lr_players", v)
                        }
                        "license" => {
                            config.migrate("license_mask", if v == "enabled" { "1" } else { "0" })
                        }
                        "readback_resolve" if matches!(v, "full" | "none" | "fast") => {
                            config.migrate(key, if v == "none" { "false" } else { "true" });
                        }
                        "gpu" | "language" => {}
                        _ if v != "auto" => config.migrate(key, v),
                        _ => {}
                    }
                }
            }
            if let Some(previous) = optional(&config.root.join("xenia-canary.config.toml"))? {
                if let Ok(old) = parse(&previous) {
                    for i in 0..4 {
                        let key = format!("logged_profile_slot_{i}_xuid");
                        if let Some(id) = old
                            .get("Profiles")
                            .and_then(|v| v.get(&key))
                            .and_then(|v| v.as_str())
                            .filter(|id| valid_id(id))
                        {
                            assign(&mut config.doc, "Profiles", &key, id.into());
                        }
                    }
                }
            }
        }
        if let Some(roster) = optional(&config.root.join("fliperama-accounts.txt"))? {
            for line in roster.lines() {
                if let Some((id, name)) = line.split_once('\t').filter(|(id, _)| valid_id(id)) {
                    config
                        .accounts
                        .insert(id.to_ascii_uppercase(), name.to_owned());
                }
            }
        }
        if let Some(requests) = optional(&config.root.join(REQUESTS))? {
            for line in requests.lines() {
                let (slot, v) = line.split_once('\t').context("Xbox 360")?;
                if slot == "-" && valid_id(v) {
                    config.accounts.remove(v);
                    config.removed.push(v.into());
                } else {
                    let index = slot.parse::<usize>()?;
                    ensure!(index < 4 && valid_profile(v), "Xbox 360");
                    config.pending.insert(index, v.into());
                }
            }
        }
        Ok(config)
    }

    fn migrate(&mut self, key: &str, v: &str) {
        if let Some(cat) = self.category(key) {
            if let Ok(val) = self.convert(&cat, key, v) {
                assign(&mut self.doc, &cat, key, val);
            }
        }
    }
    pub fn prepare(&mut self) -> Result<()> {
        if self.follow() {
            let (lang, country) = locale();
            assign(&mut self.doc, "Console", "user_language", lang.into());
            assign(&mut self.doc, "Console", "user_country", country.into());
        }
        self.persist()
    }
    fn persist(&mut self) -> Result<()> {
        let path = self.root.join(FILE);
        let s = self.doc.to_string();
        if self.source.as_ref() == Some(&s) {
            return Ok(());
        }
        ensure!(
            optional(&path)? == self.source,
            "{}",
            tr("A configuração mudou. Feche e abra o menu novamente.")
        );
        parse(&s)?;
        write_atomic(&path, s.as_bytes())?;
        self.source = Some(s);
        Ok(())
    }
    pub fn category(&self, key: &str) -> Option<String> {
        self.groups()
            .into_iter()
            .find(|(_, keys)| keys.iter().any(|v| v == key))
            .map(|(category, _)| category)
    }
    pub fn groups(&self) -> Vec<(String, Vec<String>)> {
        fn collect(table: &toml_edit::Table, prefix: &str, out: &mut Vec<(String, Vec<String>)>) {
            let keys: Vec<_> = table
                .iter()
                .filter(|(_, v)| v.is_value())
                .map(|(k, _)| k.to_owned())
                .collect();
            if !prefix.is_empty() && !keys.is_empty() {
                out.push((prefix.into(), keys));
            }
            for (name, item) in table.iter() {
                if let Some(nested) = item.as_table() {
                    let full = if prefix.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{prefix}.{name}")
                    };
                    collect(nested, &full, out);
                }
            }
        }
        let mut groups = vec![];
        collect(self.doc.as_table(), "", &mut groups);
        groups
    }
    pub fn get(&self, cat: &str, key: &str) -> &Value {
        section(&self.doc, cat).unwrap()[key].as_value().unwrap()
    }
    pub fn help(&self, key: &str) -> &str {
        self.help.get(key).map(String::as_str).unwrap_or("")
    }
    pub fn default(&self, cat: &str, key: &str) -> Option<&Value> {
        section(&self.defaults, cat)?.get(key)?.as_value()
    }
    pub fn count(&self) -> usize {
        self.get("Fliperama", "lr_players")
            .as_integer()
            .unwrap_or(2)
            .clamp(1, 4) as usize
    }
    pub fn follow(&self) -> bool {
        self.get("Fliperama", "lr_follow_language")
            .as_bool()
            .unwrap_or(true)
    }
    pub fn slot(&self, i: usize) -> Option<&str> {
        let key = format!("logged_profile_slot_{i}_xuid");
        let id = self.get("Profiles", &key).as_str()?.to_ascii_uppercase();
        self.pending
            .get(&i)
            .or_else(|| self.accounts.get(&id))
            .map(String::as_str)
    }
    fn convert(&self, cat: &str, key: &str, text: &str) -> Result<Value> {
        let old = self.default(cat, key).unwrap_or_else(|| self.get(cat, key));
        let invalid = tr("Valor inválido");
        let options = choices(key);
        if !options.is_empty() {
            ensure!(
                options.iter().any(|(v, _)| *v == text) || text == raw(old),
                "{invalid}"
            );
        }
        let val = if old.is_bool() {
            Value::from(text.parse::<bool>().context(invalid)?)
        } else if old.is_str() {
            if key.ends_with("_xuid") {
                ensure!(text.is_empty() || valid_id(text), "{invalid}");
            }
            if key == "gpu" {
                ensure!(text == "vulkan", "Vulkan");
            }
            Value::from(text)
        } else if old.is_float() || native_type(key) == Some("float") {
            let number = text.replace(',', ".").parse::<f64>().context(invalid)?;
            ensure!(number.is_finite(), "{invalid}");
            Value::from(number)
        } else if old.is_integer() {
            let n = if let Some(hex) = text.strip_prefix("0x") {
                i64::from_str_radix(hex, 16)
            } else {
                text.parse::<i64>()
            }
            .context(invalid)?;
            let range = match key {
                "lr_players" => 1..=4,
                "user_language" => 1..=17,
                "user_country" => 1..=109,
                "draw_resolution_scale_x" | "draw_resolution_scale_y" => 1..=7,
                _ => i64::MIN..=i64::MAX,
            };
            ensure!(range.contains(&n), "{invalid}");
            match native_type(key) {
                Some("i32") => ensure!(i32::try_from(n).is_ok(), "{invalid}"),
                Some("u32") => ensure!(u32::try_from(n).is_ok(), "{invalid}"),
                Some("u64") => ensure!(n >= 0, "{invalid}"),
                _ => {}
            }
            Value::from(n)
        } else {
            let v = text.parse::<Value>().context(invalid)?;
            ensure!(old.type_name() == v.type_name(), "{invalid}");
            v
        };
        Ok(val)
    }
    pub fn change(&mut self, cat: &str, key: &str, text: &str) -> Result<()> {
        let val = self.convert(cat, key, text)?;
        let prior = self.doc.clone();
        assign(&mut self.doc, cat, key, val);
        if matches!(key, "user_language" | "user_country") {
            assign(
                &mut self.doc,
                "Fliperama",
                "lr_follow_language",
                false.into(),
            );
        }
        if let Err(e) = self.prepare() {
            self.doc = prior;
            return Err(e);
        }
        Ok(())
    }
    fn queue(&self) -> Result<()> {
        let mut text = String::new();
        for id in &self.removed {
            text.push_str(&format!("-\t{id}\n"));
        }
        for (slot, name) in &self.pending {
            text.push_str(&format!("{slot}\t{name}\n"));
        }
        write_atomic(&self.root.join(REQUESTS), text.as_bytes())
    }
    pub fn choose(&mut self, i: usize, name: &str, create: bool) -> Result<()> {
        ensure!(
            i < self.count() && valid_profile(name),
            "{}",
            tr("Use até 15 caracteres e comece com uma letra.")
        );
        if create {
            ensure!(
                !self
                    .accounts
                    .values()
                    .chain(self.pending.values())
                    .any(|n| n.eq_ignore_ascii_case(name)),
                "{}",
                tr("Este perfil já existe.")
            );
        }
        let prior = self.pending.clone();
        let previous = self.slot(i).map(str::to_owned);
        if let Some(other) = (0..self.count())
            .find(|&j| j != i && self.slot(j).is_some_and(|n| n.eq_ignore_ascii_case(name)))
        {
            if let Some(prev) = previous {
                self.pending.insert(other, prev);
            } else {
                self.pending.remove(&other);
            }
        }
        self.pending.insert(i, name.into());
        if let Err(e) = self.queue() {
            self.pending = prior;
            return Err(e);
        }
        Ok(())
    }
    pub fn remove(&mut self, name: &str) -> Result<()> {
        let prior = self.pending.clone();
        self.pending.retain(|_, n| !n.eq_ignore_ascii_case(name));
        let id = self
            .accounts
            .iter()
            .find(|(_, v)| v.eq_ignore_ascii_case(name))
            .map(|(id, _)| id.clone());
        if let Some(id) = &id {
            self.removed.push(id.clone());
        }
        if let Err(e) = self.queue() {
            self.pending = prior;
            if id.is_some() {
                self.removed.pop();
            }
            return Err(e);
        }
        if let Some(id) = id {
            self.accounts.remove(&id);
        }
        Ok(())
    }
}
fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn raw(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.clone().decorated("", "").to_string())
}
pub fn choices(key: &str) -> &'static [(&'static str, &'static str)] {
    type Options = BTreeMap<&'static str, Vec<(&'static str, &'static str)>>;
    static OPTIONS: std::sync::OnceLock<Options> = std::sync::OnceLock::new();
    OPTIONS
        .get_or_init(|| {
            let mut options = Options::new();
            for line in include_str!("../assets/xenia-edge.types").lines() {
                let mut fields = line.split('\t');
                if let (Some(key), Some(value), Some(label)) =
                    (fields.next(), fields.next(), fields.next())
                {
                    options.entry(key).or_default().push((value, label));
                }
            }
            options
        })
        .get(key)
        .map(Vec::as_slice)
        .unwrap_or_default()
}
fn native_type(key: &str) -> Option<&'static str> {
    include_str!("../assets/xenia-edge.types")
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(' ')?;
            (k == key).then_some(v)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "fliperama-edge-{}-{}",
                std::process::id(),
                std::thread::current().name().unwrap().replace(':', "-")
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn load(&self) -> Result<Config> {
            Config::read(self.0.clone(), &self.0.join("legacy.opt"))
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn native_options_roundtrip() {
        let dir = Sandbox::new();
        let mut cfg = dir.load().unwrap();
        let groups = cfg.groups();
        let mut checked = 0;
        for (cat, keys) in &groups {
            for key in keys {
                let val = raw(cfg.get(cat, key));
                cfg.convert(cat, key, &val)
                    .unwrap_or_else(|e| panic!("{cat}.{key} = {val}: {e}"));
                checked += 1;
            }
        }
        assert_eq!(
            checked,
            TEMPLATE
                .lines()
                .filter(|l| l.contains(" = ") && !l.trim_start().starts_with('#'))
                .count()
        );
        assert!(cfg.groups().iter().any(|(cat, _)| cat == "GPU.Debug"));
        for key in ["guest_display_refresh_cap", "apply_patches"] {
            assert_eq!(
                cfg.get(&cfg.category(key).unwrap(), key).as_bool(),
                Some(true)
            );
        }
        cfg.prepare().unwrap();
        assert_eq!(dir.load().unwrap().groups(), groups);
        assert!(cfg.change("Fliperama", "lr_players", "5").is_err());
        assert!(cfg
            .change("Profiles", "logged_profile_slot_0_xuid", "zzz")
            .is_err());
    }
    #[test]
    fn preserve_overrides_and_unknown_keys() {
        let dir = Sandbox::new();
        let path = dir.0.join(FILE);
        fs::write(&path, "[Extra]\nkey = 'abc' # custom\n").unwrap();
        let mut cfg = dir.load().unwrap();
        cfg.change("Console", "user_language", "5").unwrap();
        let mut cfg = dir.load().unwrap();
        assert!(!cfg.follow());
        assert_eq!(cfg.get("Console", "user_language").as_integer(), Some(5));
        cfg.change("Fliperama", "lr_follow_language", "true")
            .unwrap();
        assert_eq!(
            cfg.get("Console", "user_language").as_integer(),
            Some(locale().0)
        );
        assert_eq!(
            cfg.get("Console", "user_country").as_integer(),
            Some(locale().1)
        );
        assert!(fs::read_to_string(&path).unwrap().contains("# custom"));
        fs::write(&path, "[broken").unwrap();
        assert!(cfg.change("Fliperama", "lr_players", "4").is_err());
        assert_eq!(cfg.count(), 2);
        assert!(dir.load().is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "[broken");
    }
    #[test]
    fn migrate_swap_create_and_archive() {
        let dir = Sandbox::new();
        fs::write(dir.0.join("xenia-canary.config.toml"),"[Profiles]\nlogged_profile_slot_0_xuid='A000000000000001'\nlogged_profile_slot_1_xuid='A000000000000002'\n").unwrap();
        fs::write(
            dir.0.join("fliperama-accounts.txt"),
            "A000000000000001\tOne\nA000000000000002\tTwo\n",
        )
        .unwrap();
        fs::write(
            dir.0.join("legacy.opt"),
            "xbox360_controllers = \"1\"\nxbox360_resolution = \"2\"\n",
        )
        .unwrap();
        let mut c = dir.load().unwrap();
        c.prepare().unwrap();
        assert_eq!(c.count(), 2);
        assert_eq!(
            c.get(
                &c.category("draw_resolution_scale_y").unwrap(),
                "draw_resolution_scale_y"
            )
            .as_integer(),
            Some(2)
        );
        assert_eq!(c.slot(0), Some("One"));
        c.choose(0, "Two", false).unwrap();
        let mut c = dir.load().unwrap();
        assert_eq!(c.slot(1), Some("One"));
        assert!(c.choose(1, "two", true).is_err());
        c.choose(1, "Three", true).unwrap();
        c.remove("Two").unwrap();
        let c = dir.load().unwrap();
        assert_eq!(c.slot(1), Some("Three"));
        assert_eq!(c.removed, ["A000000000000002"]);
        assert_eq!(c.accounts.len(), 1);
    }
}
