//! Busca de artes e metadados do catálogo Libretro.

use crate::systems::System;
use anyhow::{bail, Result};
use crossbeam_channel::{unbounded, Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const API: &str = "https://api.github.com/repos/libretro-thumbnails";
const ART: &str = "https://raw.githubusercontent.com/libretro-thumbnails";
const DB: &str = "https://raw.githubusercontent.com/libretro/libretro-database/master/metadat";
const CACHE_AGE: Duration = Duration::from_secs(7 * 86_400);
const PNG_LIMIT: usize = 4 * 1024 * 1024;
const INDEX_LIMIT: usize = 20 * 1024 * 1024;

#[derive(Clone)]
pub struct Target {
    pub system: System,
    pub path: PathBuf,
    pub name: String,
    pub missing: Selection,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Metadata {
    pub year: String,
    pub developer: String,
    pub genre: String,
    pub players: String,
}

pub const ARTWORKS: [(&str, &str, &str); 3] = [
    ("Named_Boxarts", "capa.png", "Capa"),
    ("Named_Snaps", "captura.png", "Captura de jogo"),
    ("Named_Titles", "titulo.png", "Tela de título"),
];

const FIELDS: [(&str, &str, &str); 4] = [
    ("releaseyear", "releaseyear", "Ano"),
    ("developer", "developer", "Desenvolvedora"),
    ("genre", "genre", "Gênero"),
    ("maxusers", "users", "Número de jogadores"),
];

pub const ITEM_COUNT: usize = ARTWORKS.len() + FIELDS.len();
pub type Selection = [bool; ITEM_COUNT];

pub fn label(index: usize) -> &'static str {
    ARTWORKS.iter().chain(&FIELDS).nth(index).unwrap().2
}

pub fn supports(system: System) -> bool {
    pack(system).is_some()
}

pub fn media_dir(root: &Path, system: System, path: &Path) -> PathBuf {
    let name: String = crate::paths::safe_name(&crate::paths::file_stem(path)).chars().take(65).collect();
    let digest = crc32fast::hash(path.to_string_lossy().as_bytes());
    root.join(system.info().id).join(format!("{name}-{digest:08x}"))
}

pub fn metadata(dir: &Path) -> Metadata {
    fs::read_to_string(dir.join("dados.toml"))
        .ok()
        .and_then(|data| toml::from_str(&data).ok())
        .unwrap_or_default()
}

#[derive(Clone, Copy, Default)]
pub struct Progress {
    pub checked: usize,
    pub total: usize,
    pub updated: usize,
    pub errors: usize,
    pub unchanged: usize,
    pub done: bool,
    pub cancelled: bool,
}

pub struct Job {
    pub progress: Progress,
    pub current: Option<String>,
    rx: Receiver<Update>,
    cancel: Arc<AtomicBool>,
}

enum Update {
    Checking(Option<String>),
    Progress(Progress),
}

impl Job {
    pub fn start(targets: Vec<Target>) -> std::io::Result<Self> {
        let mut paths = HashSet::new();
        let targets: Vec<_> = targets.into_iter()
            .filter(|item| paths.insert((item.system, item.path.clone())))
            .filter(|item| supports(item.system) && item.missing.contains(&true))
            .collect();
        let progress = Progress { total: targets.len(), ..Progress::default() };
        let (tx, rx) = unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::Builder::new().name("catalogo".into()).spawn(move || {
            run(targets, progress, tx, &flag);
        })?;
        Ok(Self { progress, current: None, rx, cancel })
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn poll(&mut self) {
        while let Ok(update) = self.rx.try_recv() {
            match update {
                Update::Checking(name) => self.current = name,
                Update::Progress(progress) => self.progress = progress,
            }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) { self.cancel(); }
}

fn run(mut targets: Vec<Target>, mut progress: Progress, tx: Sender<Update>, cancel: &AtomicBool) {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("Fliperama/1.0")
        .build()
        .new_agent();
    targets.sort_by_key(|t| t.system.info().id);
    let index_cache = crate::paths::cache_dir().join("catalogo");
    for group in targets.chunk_by(|a, b| a.system == b.system) {
        if cancel.load(Ordering::Relaxed) { break; }
        if tx.send(Update::Checking(None)).is_err() { return; }
        let pack = pack(group[0].system).unwrap();
        let mut needed = [false; ITEM_COUNT];
        for item in group {
            for (need, missing) in needed.iter_mut().zip(item.missing) {
                *need |= missing;
            }
        }
        let catalog = Catalog::load(&agent, pack, &index_cache, &needed, cancel);
        for item in group {
            if cancel.load(Ordering::Relaxed) { break; }
            if tx.send(Update::Checking(Some(item.name.clone()))).is_err() { return; }
            match download(&agent, &catalog, item, cancel) {
                Ok((changed, failed)) => {
                    progress.updated += usize::from(changed);
                    progress.errors += usize::from(failed);
                    progress.unchanged += usize::from(!changed && !failed && !cancel.load(Ordering::Relaxed));
                }
                Err(error) => {
                    progress.errors += 1;
                    log::warn!("catálogo: {}: {error:#}", item.path.display());
                }
            }
            progress.checked += 1;
            if tx.send(Update::Progress(progress)).is_err() { return; }
        }
    }
    progress.done = true;
    progress.cancelled = cancel.load(Ordering::Relaxed);
    let _ = tx.send(Update::Progress(progress));
}

fn pack(system: System) -> Option<&'static str> {
    use System::*;
    Some(match system {
        Nes => "Nintendo - Nintendo Entertainment System",
        Snes => "Nintendo - Super Nintendo Entertainment System",
        N64 => "Nintendo - Nintendo 64",
        GameBoy => "Nintendo - Game Boy",
        GameBoyColor => "Nintendo - Game Boy Color",
        GameBoyAdvance => "Nintendo - Game Boy Advance",
        MasterSystem => "Sega - Master System - Mark III",
        MegaDrive => "Sega - Mega Drive - Genesis",
        GameGear => "Sega - Game Gear",
        Saturn => "Sega - Saturn",
        Dreamcast => "Sega - Dreamcast",
        SegaCd => "Sega - Mega-CD - Sega CD",
        Sega32x => "Sega - 32X",
        Playstation => "Sony - PlayStation",
        Playstation2 => "Sony - PlayStation 2",
        Psp => "Sony - PlayStation Portable",
        NeoGeoPocket => "SNK - Neo Geo Pocket",
        NeoGeoPocketColor => "SNK - Neo Geo Pocket Color",
        PhilipsCdI => "Philips - CD-i",
        GameCube => "Nintendo - GameCube",
        Amiga => "Commodore - Amiga",
        Arcade | NeoGeo => "FBNeo - Arcade Games",
        NeoGeoCd => "SNK - Neo Geo CD",
        PcEngine => "NEC - PC Engine - TurboGrafx 16",
        PcEngineCd => "NEC - PC Engine CD - TurboGrafx-CD",
        Msx => "Microsoft - MSX",
        Msx2 => "Microsoft - MSX2",
        Panasonic3do => "The 3DO Company - 3DO",
        Atari2600 => "Atari - 2600",
        Jaguar => "Atari - Jaguar",
        Xbox => "Microsoft - Xbox",
        Xbox360 => "Microsoft - Xbox 360",
        Dos | Zeebo => return None,
    })
}

#[derive(Deserialize)]
struct Tree {
    tree: Vec<TreeEntry>,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
}

struct Catalog {
    repo: String,
    artwork: [HashMap<String, Vec<String>>; 3],
    data: [HashMap<String, Vec<(String, String)>>; 4],
    failed: Selection,
}

impl Catalog {
    fn load(agent: &ureq::Agent, pack: &str, dir: &Path, needed: &Selection, cancel: &AtomicBool) -> Self {
        let repo = pack.replace(' ', "_");
        let dir = dir.join(&repo);
        let mut artwork: [HashMap<String, Vec<String>>; 3] = std::array::from_fn(|_| HashMap::new());
        let mut data: [HashMap<String, Vec<(String, String)>>; 4] = std::array::from_fn(|_| HashMap::new());
        let mut failed = [false; ITEM_COUNT];
        if needed[..ARTWORKS.len()].contains(&true) {
            let tree = cached(agent, &format!("{API}/{repo}/git/trees/master?recursive=1"), &dir.join("art.json"), INDEX_LIMIT)
                .and_then(|bytes| bytes.map(|body| serde_json::from_slice::<Tree>(&body)).transpose().map_err(Into::into));
            match tree {
                Ok(Some(tree)) => {
                    for entry in tree.tree {
                        let Some((group, file)) = entry.path.split_once('/') else { continue; };
                        let Some(number) = ARTWORKS.iter().position(|art| art.0 == group) else { continue; };
                        if needed[number] && !file.contains('/') {
                            if let Some(name) = file.strip_suffix(".png") {
                                artwork[number].entry(title_key(name)).or_default().push(name.to_owned());
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    failed[..ARTWORKS.len()].fill(true);
                    log::warn!("catálogo: índice de {pack}: {error:#}");
                }
            }
        }
        for (i, (folder, field, _)) in FIELDS.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) { break; }
            if !needed[ARTWORKS.len() + i] { continue; }
            let url = format!("{DB}/{folder}/{}.dat", url_segment(pack));
            match cached(agent, &url, &dir.join(format!("{folder}.dat")), INDEX_LIMIT) {
                Ok(Some(bytes)) => data[i] = parse_dat(&String::from_utf8_lossy(&bytes), field),
                Ok(None) => {}
                Err(error) => {
                    failed[ARTWORKS.len() + i] = true;
                    log::warn!("catálogo: {pack}/{folder}: {error:#}");
                }
            }
        }
        Self { repo, artwork, data, failed }
    }
}

fn field<'a>(record: &'a str, name: &str) -> Option<&'a str> {
    record.lines().map(str::trim).find_map(|line| {
        let rest = line.strip_prefix(name)?;
        rest.starts_with(char::is_whitespace).then(|| rest.trim().trim_matches('"'))
    })
}

fn parse_dat(text: &str, key: &str) -> HashMap<String, Vec<(String, String)>> {
    let mut entries: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for record in text.split("\ngame (").skip(1) {
        if let (Some(name), Some(value)) = (field(record, "comment").or_else(|| field(record, "name")), field(record, key)) {
            if !name.is_empty() && !value.is_empty() {
                entries.entry(title_key(name)).or_default().push((name.to_owned(), value.to_owned()));
            }
        }
    }
    entries
}

fn title_key(mut name: &str) -> String {
    name = name.trim();
    loop {
        let opening = if name.ends_with(')') { '(' } else if name.ends_with(']') { '[' } else { break; };
        let Some(at) = name.rfind(opening) else { break; };
        if at == 0 { break; }
        name = name[..at].trim_end();
    }
    let mut name = name.to_lowercase();
    if let Some(stripped) = name.strip_suffix(", the").or_else(|| name.strip_prefix("the ")) {
        name = stripped.to_owned();
    }
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn rank(name: &str, stem: &str, title: &str) -> (u8, usize) {
    let quality = if name.eq_ignore_ascii_case(stem) { 0 }
        else if name.eq_ignore_ascii_case(title) { 1 }
        else if ["USA", "Europe", "Japan", "Brazil", "World"].iter().any(|r| stem.contains(r) && name.contains(r)) { 2 }
        else if name.contains("(World)") { 3 }
        else if name.contains("(USA)") { 4 }
        else { 5 };
    (quality, name.len())
}

fn choices<'a, T>(
    entries: &'a HashMap<String, Vec<T>>, stem: &str, title: &str, name: impl Fn(&T) -> &str,
) -> Vec<&'a T> {
    let key = title_key(stem);
    let other = title_key(title);
    let mut matching: Vec<_> = entries.get(&key).into_iter().flatten().collect();
    if other != key { matching.extend(entries.get(&other).into_iter().flatten()); }
    matching.sort_by_key(|item| rank(name(item), stem, title));
    matching
}

fn url_segment(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            result.push(byte as char);
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

fn get(agent: &ureq::Agent, url: &str, limit: usize) -> Result<Option<Vec<u8>>> {
    let response = match agent.get(url).call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    response.into_body().into_reader().take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit { bail!("resposta acima do limite"); }
    Ok(Some(bytes))
}

fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() { fs::create_dir_all(dir)?; }
    let tmp = path.with_extension("part");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

fn cached(agent: &ureq::Agent, url: &str, path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    let fresh = path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < CACHE_AGE);
    if fresh {
        if let Ok(bytes) = fs::read(path) { return Ok(Some(bytes)); }
    }
    match get(agent, url, limit) {
        Ok(Some(bytes)) => {
            let _ = write_file(path, &bytes);
            Ok(Some(bytes))
        }
        Ok(None) => Ok(fs::read(path).ok()),
        Err(error) => match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(_) => Err(error),
        },
    }
}

fn download(agent: &ureq::Agent, catalog: &Catalog, item: &Target, cancel: &AtomicBool) -> Result<(bool, bool)> {
    let dir = media_dir(&crate::paths::data_dir().join("catalogo"), item.system, &item.path);
    let stem = crate::paths::file_stem(&item.path);
    let mut changed = false;
    let mut failed = item.missing.iter().zip(catalog.failed).any(|(missing, failed)| *missing && failed);
    for (i, (category, file, _)) in ARTWORKS.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) { return Ok((changed, failed)); }
        let dst = dir.join(file);
        if !item.missing[i] || dst.is_file() { continue; }
        for name in choices(&catalog.artwork[i], &stem, &item.name, String::as_str).into_iter().take(3) {
            let url = format!("{ART}/{}/master/{category}/{}.png", catalog.repo, url_segment(name));
            let bytes = match get(agent, &url, PNG_LIMIT) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(error) => {
                    failed = true;
                    log::warn!("catálogo: {category}/{name}: {error:#}");
                    break;
                }
            };
            let reader = image::ImageReader::with_format(Cursor::new(&bytes), image::ImageFormat::Png);
            if !reader.into_dimensions().is_ok_and(|(w, h)| w > 0 && h > 0 && w <= 4096 && h <= 4096) { continue; }
            write_file(&dst, &bytes)?;
            changed = true;
            break;
        }
    }
    let mut meta = metadata(&dir);
    let mut updated = false;
    for (i, value) in [&mut meta.year, &mut meta.developer, &mut meta.genre, &mut meta.players].into_iter().enumerate() {
        if item.missing[ARTWORKS.len() + i] && value.is_empty() {
            if let Some(record) = choices(&catalog.data[i], &stem, &item.name, |e| e.0.as_str()).first() {
                *value = record.1.clone();
                updated = true;
            }
        }
    }
    if updated {
        write_file(&dir.join("dados.toml"), toml::to_string(&meta)?.as_bytes())?;
    }
    Ok((changed || updated, failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_names_and_prefers_the_rom_region() {
        let entries = HashMap::from([(
            "legendofzelda".into(),
            vec!["Legend of Zelda, The (USA)".into(), "Legend of Zelda, The (Europe)".into()],
        )]);
        let matching = choices(&entries, "Legend of Zelda, The (Europe) [!]", "The Legend of Zelda", String::as_str);
        assert_eq!(matching.first().unwrap().as_str(), "Legend of Zelda, The (Europe)");
    }
}
